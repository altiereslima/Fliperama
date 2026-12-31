//! Biblioteca de jogos: varre as pastas configuradas (em segundo plano), lê o
//! `gamelist.xml` do Batocera/EmulationStation e carrega imagens sob demanda.

use crate::config::Config;
use crate::detect::NOT_GAMES;
use crate::systems::{System, SYSTEMS};
use crossbeam_channel::{unbounded, Receiver, Sender};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Game {
    pub path: PathBuf,
    pub name: String,
    pub desc: String,
    pub image: Option<PathBuf>,
    pub artwork: [Option<PathBuf>; 2],
    pub marquee: Option<PathBuf>,
    pub year: String,
    pub developer: String,
    pub genre: String,
    pub players: String,
}

pub struct SystemGames {
    pub sys: System,
    pub games: Vec<Game>,
}

enum Msg {
    System(System, Vec<Game>),
    Done,
}

pub struct Library {
    pub systems: HashMap<System, Vec<Game>>,
    pub scanning: bool,
    rx: Option<Receiver<Msg>>,
}

impl Library {
    pub fn new() -> Library {
        Library { systems: HashMap::new(), scanning: false, rx: None }
    }

    /// Mostra na hora a biblioteca do cache e varre as pastas em paralelo
    /// (segundo plano), atualizando os sistemas conforme terminam.
    pub fn rescan(&mut self, cfg: &Config) {
        let (tx, rx) = unbounded();
        let plan = scan_plan(cfg);
        self.rx = Some(rx);
        self.scanning = true;
        let use_cache = self.systems.is_empty();
        std::thread::Builder::new()
            .name("biblioteca".into())
            .spawn(move || {
                let t0 = std::time::Instant::now();
                if use_cache {
                    if let Some(cached) = load_cache() {
                        log::info!("biblioteca: cache com {} sistemas em {:.0} ms", cached.len(), t0.elapsed().as_secs_f64() * 1000.0);
                        for (s, g) in cached {
                            let _ = tx.send(Msg::System(s, g));
                        }
                    }
                }
                let queue = std::sync::Arc::new(parking_lot::Mutex::new(plan.into_iter().collect::<std::collections::VecDeque<_>>()));
                let workers: Vec<_> = (0..6)
                    .map(|_| {
                        let q = queue.clone();
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            let mut scans = Vec::new();
                            loop {
                                let Some((sys, dirs)) = q.lock().pop_front() else { break };
                                let (games, redirected) = scan_system(sys, &dirs);
                                let _ = tx.send(Msg::System(sys, games.clone()));
                                scans.push((sys, games, redirected));
                            }
                            scans
                        })
                    })
                    .collect();
                let mut results = Vec::new();
                let mut redirected = HashMap::<System, Vec<Game>>::new();
                for (sys, games, other) in workers.into_iter().filter_map(|worker| worker.join().ok()).flatten() {
                    results.push((sys, games));
                    for (destination, game) in other {
                        redirected.entry(destination).or_default().push(game);
                    }
                }
                for (sys, games) in &mut results {
                    if let Some(other) = redirected.remove(sys) {
                        let mut seen: HashSet<_> = games.iter().map(|game| game.path.clone()).collect();
                        games.extend(other.into_iter().filter(|game| seen.insert(game.path.clone())));
                        sort_games(games);
                        let _ = tx.send(Msg::System(*sys, games.clone()));
                    }
                }
                log::info!("biblioteca varrida em {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
                let _ = tx.send(Msg::Done);
                save_cache(&results);
            })
            .ok();
    }

    /// Recebe resultados da varredura (chamar a cada quadro).
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    Msg::System(s, g) => {
                        self.systems.insert(s, g);
                        changed = true;
                    }
                    Msg::Done => {
                        self.scanning = false;
                    }
                }
            }
        }
        changed
    }

    pub fn games(&self, s: System) -> &[Game] {
        self.systems.get(&s).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn count(&self, s: System) -> usize {
        self.games(s).len()
    }

    pub fn find(&self, p: &Path) -> Option<&Game> {
        self.systems.values().flat_map(|v| v.iter()).find(|g| g.path == p)
    }

    pub fn refresh_catalog_game(&mut self, system: System, path: &Path) {
        if let Some(game) = self.systems.get_mut(&system).and_then(|games| games.iter_mut().find(|game| game.path == path)) {
            apply_catalog(game, system, &crate::paths::data_dir().join("catalogo"));
        }
    }
}

// ---- cache da biblioteca (abre o menu já com todos os jogos) ----

fn cache_path() -> PathBuf {
    crate::paths::cache_dir().join("biblioteca.bin")
}

const CACHE_MAGIC: &[u8; 8] = b"FLPLIB3\0";

fn put(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn save_cache(list: &[(System, Vec<Game>)]) {
    let mut out = CACHE_MAGIC.to_vec();
    out.extend_from_slice(&(list.len() as u32).to_le_bytes());
    for (s, games) in list {
        put(&mut out, s.info().id);
        out.extend_from_slice(&(games.len() as u32).to_le_bytes());
        for g in games {
            put(&mut out, &g.path.to_string_lossy());
            put(&mut out, &g.name);
            put(&mut out, &g.desc);
            put(&mut out, &g.image.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
            for path in &g.artwork {
                put(&mut out, &path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
            }
            put(&mut out, &g.year);
            put(&mut out, &g.developer);
            put(&mut out, &g.genre);
            put(&mut out, &g.players);
        }
    }
    let tmp = cache_path().with_extension("tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, cache_path());
    }
}

fn load_cache() -> Option<Vec<(System, Vec<Game>)>> {
    let d = std::fs::read(cache_path()).ok()?;
    if d.len() < 12 || &d[..8] != CACHE_MAGIC {
        return None;
    }
    let mut p = 8usize;
    let u32_at = |p: &mut usize| -> Option<u32> {
        let v = u32::from_le_bytes(d.get(*p..*p + 4)?.try_into().ok()?);
        *p += 4;
        Some(v)
    };
    let str_at = |p: &mut usize| -> Option<String> {
        let n = u32::from_le_bytes(d.get(*p..*p + 4)?.try_into().ok()?) as usize;
        *p += 4;
        let s = String::from_utf8_lossy(d.get(*p..*p + n)?).into_owned();
        *p += n;
        Some(s)
    };
    let ns = u32_at(&mut p)?;
    let mut out = Vec::new();
    for _ in 0..ns {
        let id = str_at(&mut p)?;
        let n = u32_at(&mut p)?;
        let mut games = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let path = PathBuf::from(str_at(&mut p)?);
            let name = str_at(&mut p)?;
            let desc = str_at(&mut p)?;
            let img = str_at(&mut p)?;
            let snapshot = str_at(&mut p)?;
            let title_art = str_at(&mut p)?;
            let year = str_at(&mut p)?;
            let developer = str_at(&mut p)?;
            let genre = str_at(&mut p)?;
            let players = str_at(&mut p)?;
            let artwork = [snapshot, title_art].map(|image| (!image.is_empty()).then(|| PathBuf::from(image)));
            games.push(Game { path, name, desc, image: if img.is_empty() { None } else { Some(PathBuf::from(img)) }, artwork, marquee: None, year, developer, genre, players });
        }
        if let Some(s) = System::from_id(&id) {
            sort_games(&mut games);
            out.push((s, games));
        }
    }
    Some(out)
}

/// Pastas de cada sistema: as configuradas + as subpastas Batocera das raízes.
pub fn scan_plan(cfg: &Config) -> Vec<(System, Vec<PathBuf>)> {
    let mut out = Vec::new();
    // pasta "roms" ao lado do Fliperama.exe (padrão Batocera) vale sempre
    let mut roots = cfg.roms_root.clone();
    let local = crate::paths::exe_dir().join("roms");
    if local.is_dir() && !roots.contains(&local) {
        roots.push(local);
    }
    for info in SYSTEMS {
        let mut dirs: Vec<PathBuf> = cfg.folders.get(info.id).cloned().unwrap_or_default();
        if info.sys == System::PcEngineCd {
            for d in cfg.folders.get("pcengine").into_iter().flatten() {
                if !dirs.contains(d) {
                    dirs.push(d.clone());
                }
            }
        }
        for root in &roots {
            let legacy = (info.sys == System::PcEngineCd).then_some(&"pcengine");
            for f in info.folders.iter().chain(legacy) {
                let d = root.join(f);
                if d.is_dir() && !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
        }
        out.push((info.sys, dirs));
    }
    out
}

const SKIP_DIRS: &[&str] = &[
    "images", "videos", "video", "manuals", "media", "downloaded_images", "downloaded_videos", "snap", "snaps", "boxart", "marquees",
    "saves", "save", "system", "bios", "cheats", "config", "screenshots", "titles", "wheel", "thumbnails",
];

fn scan_system(sys: System, dirs: &[PathBuf]) -> (Vec<Game>, Vec<(System, Game)>) {
    let info = sys.info();
    let mut games: Vec<Game> = Vec::new();
    let mut redirected = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for d in dirs {
        let meta = read_gamelist(d);
        let mut files = Vec::new();
        let mut bundles = Vec::new();
        // DOS: só arquivos da raiz + pastas-pacote (dentro delas há .exe de tudo)
        let max_depth = if sys == System::Dos { 0 } else { 2 };
        collect(d, 0, max_depth, &mut files, &mut bundles);
        // Pastas-pacote do rombundler antigo: uma pasta = um jogo.
        for (folder, rom) in bundles {
            if !seen.insert(rom.clone()) {
                continue;
            }
            let name = folder.file_name().map(|n| n.to_string_lossy().replace('_', " ")).unwrap_or_default();
            games.push(Game { path: rom, name: pretty_case(&name), ..Default::default() });
        }
        // Esconde trilhas referenciadas por .cue/.gdi/.m3u e "(Track N)".
        let mut hidden: HashSet<PathBuf> = HashSet::new();
        for f in &files {
            let ext = ext(f);
            if matches!(ext.as_str(), "cue" | "gdi" | "m3u" | "ccd") {
                if let Ok(t) = std::fs::read(f) {
                    let t = String::from_utf8_lossy(&t);
                    let dir = f.parent().unwrap_or(Path::new("."));
                    for line in t.lines() {
                        let l = line.trim();
                        let name = if let (Some(a), Some(b)) = (l.find('"'), l.rfind('"')) {
                            if b > a { &l[a + 1..b] } else { continue }
                        } else if ext == "m3u" && !l.starts_with('#') && !l.is_empty() {
                            l
                        } else if ext == "gdi" {
                            l.split_whitespace().nth(4).unwrap_or("")
                        } else {
                            continue;
                        };
                        hidden.insert(dir.join(name));
                    }
                }
                if ext == "ccd" {
                    hidden.insert(f.with_extension("img"));
                    hidden.insert(f.with_extension("sub"));
                }
            }
        }
        for f in files {
            if hidden.contains(&f) || !seen.insert(f.clone()) {
                continue;
            }
            let e = ext(&f);
            if !info.exts.contains(&e.as_str()) || NOT_GAMES.contains(&e.as_str()) {
                continue;
            }
            if sys == System::Xbox360 && e.is_empty() && crate::detect::detect(&f).is_err() {
                continue;
            }
            let mut stem = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let lower = stem.to_ascii_lowercase();
            // trilhas de CD e saves do dosbox_pure (*.pure.zip) não são jogos
            if lower.contains("(track ") || lower.ends_with(".pure") {
                continue;
            }
            if lower.ends_with(".dos") {
                stem.truncate(stem.len() - 4);
            }
            // BIOS conhecidas nunca aparecem como jogo
            let lstem = stem.to_ascii_lowercase();
            if lstem.starts_with("bios") || lstem == "neogeo" || lstem == "neocd" || lstem.starts_with("[bios]") {
                continue;
            }
            let mut g = meta.get(&f).cloned().unwrap_or_default();
            if g.name.is_empty() {
                g.name = stem.clone();
            }
            g.name = pretty_case(&g.name);
            if g.image.is_none() {
                for cand in [format!("images/{stem}-thumb.png"), format!("images/{stem}-image.png"), format!("downloaded_images/{stem}.png"), format!("images/{stem}.png")] {
                    let p = d.join(&cand);
                    if p.exists() {
                        g.image = Some(p);
                        break;
                    }
                }
            }
            g.path = f;
            games.push(g);
        }
    }
    let media_root = crate::paths::data_dir().join("catalogo");
    let has_catalog = media_root.join(info.id).is_dir();
    games.retain_mut(|game| {
        // CHD é um contêiner usado por vários consoles. Use a mesma detecção da abertura.
        if game.path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("chd")) {
            if let Ok(disc) = crate::detect::detect(&game.path) {
                if disc.system != sys {
                    if media_root.join(disc.system.info().id).is_dir() {
                        apply_catalog(game, disc.system, &media_root);
                    }
                    redirected.push((disc.system, std::mem::take(game)));
                    return false;
                }
            }
        }
        if has_catalog {
            apply_catalog(game, sys, &media_root);
        }
        true
    });
    sort_games(&mut games);
    (games, redirected)
}

fn apply_catalog(game: &mut Game, system: System, media_root: &Path) {
    let dir = crate::scrape::media_dir(media_root, system, &game.path);
    let [cover, snapshot, title_art] = crate::scrape::ARTWORKS.map(|(_, file, _)| {
        let path = dir.join(file);
        path.is_file().then_some(path)
    });
    if game.image.as_ref().is_none_or(|file| !file.is_file()) {
        game.image = cover;
    }
    game.artwork = [snapshot, title_art];
    let metadata = crate::scrape::metadata(&dir);
    for (current, found) in [
        (&mut game.year, metadata.year), (&mut game.developer, metadata.developer),
        (&mut game.genre, metadata.genre), (&mut game.players, metadata.players),
    ] {
        if current.trim().is_empty() { *current = found; }
    }
}

fn alphabetical_title(title: &str) -> &str {
    let title = title.trim_start();
    if title.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("the ")) {
        title[4..].trim_start()
    } else {
        title
    }
}

pub(super) fn title_group(title: &str) -> Option<char> {
    alphabetical_title(title).chars().next()
        .filter(|initial| initial.is_alphabetic())
        .and_then(|initial| initial.to_lowercase().next())
}

fn sort_games(games: &mut [Game]) {
    games.sort_by_cached_key(|game| (title_group(&game.name), alphabetical_title(&game.name).to_lowercase()));
}

pub(super) fn jump_group(games: &[Game], selected: usize, forward: bool) -> usize {
    let Some(game) = games.get(selected) else { return selected };
    let current = title_group(&game.name);
    if forward {
        let next = games.partition_point(|game| title_group(&game.name) <= current);
        return if next < games.len() { next } else { selected };
    }
    let start = games.partition_point(|game| title_group(&game.name) < current);
    let Some(previous) = start.checked_sub(1) else { return selected };
    let group = title_group(&games[previous].name);
    games.partition_point(|game| title_group(&game.name) < group)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_jumps_follow_the_same_groups_as_sorting() {
        let mut games: Vec<Game> = [
            "Zoo", "The Bard's Tale", "Cabal", "8 Eyes", "A Ressha de Ikou",
            "Battle City", "'89 Dennou", "Zool",
        ].into_iter().map(|name| Game { name: name.to_owned(), ..Game::default() }).collect();
        sort_games(&mut games);

        let jump = |from: &str, forward: bool| {
            let index = games.iter().position(|game| game.name == from).unwrap();
            games[jump_group(&games, index, forward)].name.as_str()
        };
        assert_eq!(jump("'89 Dennou", true), "A Ressha de Ikou");
        assert_eq!(jump("A Ressha de Ikou", true), "The Bard's Tale");
        assert_eq!(jump("Battle City", true), "Cabal");
        assert_eq!(jump("Cabal", true), "Zoo");
        assert_eq!(jump("Cabal", false), "The Bard's Tale");
        assert_eq!(jump("A Ressha de Ikou", false), "'89 Dennou");
        assert_eq!(jump("8 Eyes", false), "8 Eyes");
        assert_eq!(jump("Zoo", true), "Zoo");
    }
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn collect(d: &Path, depth: u32, max: u32, out: &mut Vec<PathBuf>, bundles: &mut Vec<(PathBuf, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            if SKIP_DIRS.contains(&n.as_str()) || n.starts_with('.') {
                continue;
            }
            if let Some(rom) = bundle_rom(&p) {
                bundles.push((p, rom)); // não desce: a pasta inteira é um jogo
            } else if depth < max {
                collect(&p, depth + 1, max, out, bundles);
            }
        } else {
            out.push(p);
        }
    }
}

/// Pasta-pacote do rombundler antigo: `config.ini` com `rom = ./arquivo`.
pub fn bundle_rom(dir: &Path) -> Option<PathBuf> {
    let txt = std::fs::read_to_string(dir.join("config.ini")).ok()?;
    for line in txt.lines() {
        let l = line.trim();
        if let Some((k, v)) = l.split_once('=') {
            if k.trim().eq_ignore_ascii_case("rom") {
                let rel = v.trim().trim_matches('"').trim_start_matches("./").trim_start_matches(".\\").replace('/', "\\");
                if rel.is_empty() {
                    return None;
                }
                let p = dir.join(rel);
                return if p.exists() { Some(p) } else { None };
            }
        }
    }
    None
}

/// Lê o gamelist.xml (EmulationStation) da pasta, se existir.
fn read_gamelist(dir: &Path) -> HashMap<PathBuf, Game> {
    use quick_xml::events::Event;
    let mut map = HashMap::new();
    let Ok(xml) = std::fs::read(dir.join("gamelist.xml")) else { return map };
    let mut reader = quick_xml::Reader::from_reader(&xml[..]);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut cur: Option<Game> = None;
    let mut field = String::new();
    let mut text = String::new();
    let rel = |s: &str| dir.join(s.trim().trim_start_matches("./").replace('/', "\\"));
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let n = e.name().0.to_string();
                if n == "game" {
                    cur = Some(Game::default());
                } else {
                    field = n;
                    text.clear();
                }
            }
            Ok(Event::Text(t)) => text.push_str(&t),
            Ok(Event::CData(t)) => text.push_str(&t.into_inner()),
            Ok(Event::GeneralRef(r)) => {
                let name: &str = &r;
                let ch: Option<char> = match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ => name.strip_prefix('#').and_then(|num| {
                        let c = if let Some(h) = num.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { num.parse().ok() };
                        c.and_then(char::from_u32)
                    }),
                };
                if let Some(c) = ch {
                    text.push(c);
                }
            }
            Ok(Event::End(e)) => {
                let n = e.name().0;
                if n == "game" {
                    if let Some(g) = cur.take() {
                        if !g.path.as_os_str().is_empty() {
                            map.insert(g.path.clone(), g);
                        }
                    }
                } else if let Some(g) = cur.as_mut() {
                    let v = std::mem::take(&mut text);
                    match field.as_str() {
                        "path" => g.path = rel(&v),
                        "name" => g.name = v,
                        "desc" => g.desc = v,
                        "image" | "thumbnail" => {
                            let p = rel(&v);
                            if g.image.is_none() && p.exists() {
                                g.image = Some(p);
                            }
                        }
                        "marquee" => g.marquee = Some(rel(&v)),
                        "releasedate" => g.year = v.chars().take(4).collect(),
                        "developer" => g.developer = v,
                        "genre" => g.genre = v,
                        "players" => g.players = v,
                        _ => {}
                    }
                }
                field.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    map
}

/// "SUPER BASEBALL 2020 [EUA]" -> "Super Baseball 2020 [EUA]"; mantém caixa mista.
pub fn pretty_case(s: &str) -> String {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() || letters.iter().any(|c| c.is_lowercase()) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut in_bracket = false;
    for word in s.split(' ') {
        if !out.is_empty() {
            out.push(' ');
        }
        if word.starts_with('[') || word.starts_with('(') {
            in_bracket = true;
        }
        let roman = word.chars().all(|c| "IVXLCDM:".contains(c)) && word.len() <= 5;
        let has_digit = word.chars().any(|c| c.is_ascii_digit());
        let lw = word.to_lowercase();
        if has_digit && (lw.ends_with("st") || lw.ends_with("nd") || lw.ends_with("rd") || lw.ends_with("th")) && lw.chars().filter(|c| c.is_alphabetic()).count() == 2 {
            out.push_str(&lw); // 7TH -> 7th
        } else if in_bracket || roman || has_digit && word.len() <= 4 {
            out.push_str(word);
        } else {
            let mut cs = word.chars();
            if let Some(f) = cs.next() {
                out.extend(f.to_uppercase());
                out.push_str(&cs.as_str().to_lowercase());
            }
        }
        if word.ends_with(']') || word.ends_with(')') {
            in_bracket = false;
        }
    }
    out
}

/// Texto todo em maiúsculas -> frases com caixa normal.
pub fn pretty_desc(s: &str) -> String {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).take(200).collect();
    if letters.is_empty() || letters.iter().filter(|c| c.is_lowercase()).count() > letters.len() / 10 {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut cap = true;
    for c in s.chars() {
        if cap && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            cap = false;
        } else {
            out.extend(c.to_lowercase());
        }
        if matches!(c, '.' | '!' | '?' | '\n') {
            cap = true;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Carregador de imagens (thread) + cache de texturas egui
// ---------------------------------------------------------------------------

pub struct Images {
    tx: Sender<PathBuf>,
    rx: Receiver<(PathBuf, Option<egui::ColorImage>)>,
    pub cache: HashMap<PathBuf, Option<egui::TextureHandle>>,
    pending: HashSet<PathBuf>,
    order: Vec<PathBuf>,
}

fn read_artwork(path: &Path) -> Option<egui::ColorImage> {
    let image = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let image = if image.width() > 640 || image.height() > 640 { image.thumbnail(640, 640) } else { image };
    let rgba = image.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

impl Images {
    pub fn new() -> Images {
        let (tx, rx_req) = unbounded::<PathBuf>();
        let (tx_res, rx) = unbounded();
        for i in 0..2 {
            let rx_req = rx_req.clone();
            let tx_res = tx_res.clone();
            std::thread::Builder::new()
                .name(format!("imagens-{i}"))
                .spawn(move || {
                    while let Ok(p) = rx_req.recv() {
                        let image = read_artwork(&p);
                        let _ = tx_res.send((p, image));
                    }
                })
                .ok();
        }
        Images { tx, rx, cache: HashMap::new(), pending: HashSet::new(), order: Vec::new() }
    }

    /// Recebe imagens prontas e cria texturas.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((p, img)) = self.rx.try_recv() {
            self.pending.remove(&p);
            let tex = img.map(|i| ctx.load_texture(p.to_string_lossy(), i, egui::TextureOptions::LINEAR));
            self.cache.insert(p.clone(), tex);
            self.order.push(p);
            if self.order.len() > 160 {
                let old = self.order.remove(0);
                self.cache.remove(&old);
            }
        }
    }

    pub fn get(&mut self, p: &Path) -> Option<egui::TextureHandle> {
        if let Some(t) = self.cache.get(p) {
            return t.clone();
        }
        if self.pending.insert(p.to_path_buf()) {
            let _ = self.tx.send(p.to_path_buf());
        }
        None
    }
}

#[cfg(test)]
mod artwork_tests {
    use super::*;

    #[test]
    fn reads_png_artwork_named_as_jpeg() {
        let path = std::env::temp_dir().join(format!("fliperama-artwork-{}.jpg", std::process::id()));
        let expected = image::RgbImage::from_pixel(2, 1, image::Rgb([23, 108, 194]));
        expected.save_with_format(&path, image::ImageFormat::Png).unwrap();
        let actual = read_artwork(&path);
        std::fs::remove_file(path).unwrap();
        let actual = actual.expect("a extensão diverge, mas os dados são PNG");
        assert_eq!(actual.size, [2, 1]);
        assert_eq!(actual.pixels[0], egui::Color32::from_rgb(23, 108, 194));
    }
}
