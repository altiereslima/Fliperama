//! Identificação instantânea do sistema de uma ROM/imagem.
//!
//! Princípio: ler só o mínimo (cabeçalho do cartucho ou setores 0/16 do disco
//! + diretório raiz ISO9660). Nunca varre a imagem inteira. A pasta onde o
//! arquivo está (padrão Batocera) é usada como pista quando o conteúdo não é
//! conclusivo (ex.: MSX vs MSX2, CHD sem assinatura).

use crate::systems::{system_from_folders, System};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum Content {
    /// Arquivo direto (passado ao núcleo como caminho ou dados em memória).
    File(PathBuf),
    /// Entrada dentro de um ZIP/7z que precisa ser extraída para o núcleo.
    Archived { archive: PathBuf, entry: String },
}

#[derive(Debug, Clone)]
pub struct Detection {
    pub system: System,
    pub core: &'static str,
    pub content: Content,
    /// Caminho que o usuário abriu (para saves, histórico, título).
    pub source: PathBuf,
    pub reason: String,
}

impl Detection {
    pub fn title(&self) -> String {
        clean_title(&self.source)
    }
}

pub fn clean_title(p: &Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    stem.trim().to_string()
}

/// Extensões que nunca são jogos (mídia, texto, patches, saves, configs).
pub const NOT_GAMES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "mp4", "mkv", "avi", "mp3", "ogg", "wav", "flac", "pdf", "txt", "nfo", "xml", "json",
    "html", "htm", "css", "js", "h", "c", "cpp", "inl", "py", "ini", "cfg", "log", "srm", "sav", "state", "dll", "so", "dylib", "db",
    "dat", "ips", "bps", "ups", "ppf", "xdelta", "aspect", "chm", "qss", "bml", "sym", "cdl", "ttf", "otf", "spritefont", "lnk", "url",
    "bak", "tmp", "mcr", "mcd", "bkr", "bcr", "nvm", "mec", "rar", "bso", "readme", "markdown",
];

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Entrada principal
// ---------------------------------------------------------------------------

pub fn detect(path: &Path) -> Result<Detection> {
    let path = path.to_path_buf();
    if !path.exists() {
        bail!("{}", crate::i18n::text("arquivo não encontrado: {}", &[&path.display()]));
    }
    if path.is_dir() {
        return detect_dir(&path);
    }
    let hint = system_from_folders(&path);
    let ext = ext_of(&path);
    if NOT_GAMES.contains(&ext.as_str()) {
        bail!("{}", crate::i18n::text("{} não é um jogo", &[&path.display()]));
    }
    let (sys, reason, content) = match ext.as_str() {
        "zip" | "7z" => detect_archive(&path, hint)?,
        "m3u" => {
            let first = m3u_first(&path)?;
            let d = detect(&first)?;
            let content = if d.system == System::Xbox360 { d.content } else { Content::File(path.clone()) };
            (d.system, format!("m3u -> {}", d.reason), content)
        }
        "cue" => {
            let (s, r) = detect_cue(&path, hint)?;
            (s, r, Content::File(path.clone()))
        }
        "chd" => {
            let (s, r) = detect_chd(&path, hint)?;
            (s, r, Content::File(path.clone()))
        }
        "gdi" | "cdi" => (System::Dreamcast, format!(".{ext} = Dreamcast"), Content::File(path.clone())),
        "pbp" => {
            let (s, r) = detect_pbp(&path)?;
            (s, r, Content::File(path.clone()))
        }
        "cso" | "zso" => {
            // CSO de PSP ou PS2: tamanho decide (UMD <= 1.8 GB), pasta desempata.
            let s = match hint {
                Some(System::Playstation2) => System::Playstation2,
                Some(System::Psp) => System::Psp,
                _ => System::Psp,
            };
            (s, format!(".{ext} compactado"), Content::File(path.clone()))
        }
        "rvz" | "wia" => {
            let (head, _) = read_head(&path, 0x78)?;
            if !(head.starts_with(b"RVZ\x01") || head.starts_with(b"WIA\x01"))
                || !head.get(0x58..).is_some_and(is_gamecube_header)
            {
                bail!("{}", crate::i18n::tr("imagem compactada de GameCube não reconhecida"));
            }
            (System::GameCube, format!("cabeçalho .{ext} de GameCube"), Content::File(path.clone()))
        }
        "iso" | "gcm" | "xiso" | "img" | "bin" | "mdf" | "ccd" => {
            let (s, r) = detect_image(&path, &ext, hint)?;
            (s, r, Content::File(path.clone()))
        }
        _ => {
            let (s, r) = detect_plain(&path, &ext, hint)?;
            (s, r, Content::File(path.clone()))
        }
    };
    let sys = if sys == System::PcEngine && matches!(ext.as_str(), "cue" | "ccd" | "chd" | "iso" | "m3u" | "img") {
        System::PcEngineCd
    } else { sys };
    let core = core_for(sys, &path, &content);
    Ok(Detection { system: sys, core, content, source: path, reason })
}

/// Núcleo para o sistema detectado (com exceções por formato).
pub fn core_for(sys: System, path: &Path, content: &Content) -> &'static str {
    let inner_ext = match content {
        Content::Archived { entry, .. } => ext_of(Path::new(entry)),
        Content::File(p) => ext_of(p),
    };
    match sys {
        System::NeoGeo if inner_ext == "neo" || ext_of(path) == "neo" => "geolith",
        System::SegaCd if looks_32x_cd(path) => "picodrive",
        System::PhilipsCdI if matches!(content, Content::File(file) if ultra_cdi_soccer(file)) => "opencdi",
        _ => sys.info().core,
    }
}

fn ultra_cdi_soccer(path: &Path) -> bool {
    // SHA-1 do CHD europeu da lista de software do MAME. O título exige DVC.
    const DISC_SHA1: [u8; 20] = [
        0xc4, 0xab, 0xa1, 0xc2, 0xfe, 0x30, 0xc7, 0xaa, 0xb7, 0xe1,
        0xb8, 0x13, 0x06, 0x44, 0xdd, 0x71, 0xc7, 0xa0, 0x85, 0x05,
    ];
    if ext_of(path) != "chd" {
        return false;
    }
    let Ok((header, _)) = read_head(path, 104) else { return false };
    header.starts_with(b"MComprHD")
        && header.get(12..16) == Some(&[0, 0, 0, 5])
        && header.get(84..104) == Some(&DISC_SHA1)
}

fn looks_32x_cd(path: &Path) -> bool {
    path.to_string_lossy().to_ascii_lowercase().contains("32x")
}

fn detect_dir(path: &Path) -> Result<Detection> {
    let xex = path.join("default.xex");
    if xex.is_file() {
        let mut detection = detect(&xex)?;
        detection.source = path.to_path_buf();
        return Ok(detection);
    }
    // Pasta WHDLoad extraída (Amiga) ou pasta de jogo DOS.
    let mut has_slave = false;
    let mut has_exe = false;
    for e in std::fs::read_dir(path)?.flatten() {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        if n.ends_with(".slave") {
            has_slave = true;
        }
        if n.ends_with(".exe") || n.ends_with(".com") || n.ends_with(".bat") {
            has_exe = true;
        }
    }
    let sys = if has_slave {
        System::Amiga
    } else if has_exe {
        System::Dos
    } else {
        bail!("{}", crate::i18n::text("pasta sem jogo reconhecível: {}", &[&path.display()]))
    };
    let content = Content::File(path.to_path_buf());
    Ok(Detection { system: sys, core: core_for(sys, path, &content), content, source: path.to_path_buf(), reason: "pasta".into() })
}

// ---------------------------------------------------------------------------
// Leitura parcial
// ---------------------------------------------------------------------------

fn read_head(path: &Path, max: usize) -> Result<(Vec<u8>, u64)> {
    let mut f = File::open(path).with_context(|| crate::i18n::text("abrindo {}", &[&path.display()]))?;
    let size = f.metadata()?.len();
    let n = (size as usize).min(max);
    let mut buf = vec![0u8; n];
    f.read_exact(&mut buf)?;
    Ok((buf, size))
}

fn read_at(f: &mut File, off: u64, len: usize) -> Result<Vec<u8>> {
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; len];
    let mut got = 0;
    while got < len {
        let n = f.read(&mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    buf.truncate(got);
    Ok(buf)
}

const HEAD: usize = 0x12000; // 72 KB: cobre cabeçalho SNES HiROM com header de copiadora

// ---------------------------------------------------------------------------
// Cartuchos
// ---------------------------------------------------------------------------

pub(crate) fn by_unique_ext(ext: &str) -> Option<System> {
    Some(match ext {
        "nes" | "fds" | "unf" | "unif" => System::Nes,
        "sfc" | "smc" | "fig" | "swc" | "bs" => System::Snes,
        "gb" => System::GameBoy,
        "gbc" => System::GameBoyColor,
        "gba" => System::GameBoyAdvance,
        "z64" | "n64" | "v64" => System::N64,
        "32x" => System::Sega32x,
        "md" | "gen" | "smd" => System::MegaDrive,
        "sms" | "sg" => System::MasterSystem,
        "gg" => System::GameGear,
        "j64" | "jag" | "abs" | "cof" => System::Jaguar,
        "neo" => System::NeoGeo,
        "ngp" => System::NeoGeoPocket,
        "ngc" | "ngpc" | "npc" => System::NeoGeoPocketColor,
        "adf" | "adz" | "dms" | "fdi" | "ipf" | "hdf" | "hdz" | "lha" | "lzh" | "slave" => System::Amiga,
        "mx1" | "cas" | "ri" => System::Msx,
        "mx2" => System::Msx2,
        "gdi" | "cdi" => System::Dreamcast,
        "elf" | "prx" => System::Psp,
        "xiso" => System::Xbox,
        "xex" | "zar" => System::Xbox360,
        "pce" | "sgx" => System::PcEngine,
        "a26" => System::Atari2600,
        "exe" | "com" | "bat" | "dosz" => System::Dos,
        _ => return None,
    })
}

/// Identifica um cartucho a partir dos primeiros bytes.
pub fn sniff_cart(d: &[u8], size: u64) -> Option<(System, &'static str)> {
    let at = |o: usize, s: &[u8]| d.len() >= o + s.len() && &d[o..o + s.len()] == s;
    if at(0, b"NES\x1a") {
        return Some((System::Nes, "iNES"));
    }
    if at(0, b"FDS\x1a") || at(1, b"*NINTENDO-HVC*") {
        return Some((System::Nes, "FDS"));
    }
    if d.len() >= 4 {
        let m = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
        if m == 0x8037_1240 || m == 0x3780_4012 || m == 0x4012_3780 {
            return Some((System::N64, "N64 magic"));
        }
    }
    if at(0, b"NEO\x01") {
        return Some((System::NeoGeo, ".neo"));
    }
    if at(4, &[0x24, 0xFF, 0xAE, 0x51]) && d.len() > 0xB2 && d[0xB2] == 0x96 {
        return Some((System::GameBoyAdvance, "logo GBA"));
    }
    if at(0x104, &[0xCE, 0xED, 0x66, 0x66]) {
        let cgb = d.get(0x143).copied().unwrap_or(0);
        return Some(if cgb == 0xC0 || cgb == 0x80 {
            (System::GameBoyColor, "logo GB + flag CGB")
        } else {
            (System::GameBoy, "logo GB")
        });
    }
    // Mega Drive em formato SMD (intercalado, header de 512 bytes)
    if size % 16384 == 512 && d.len() >= 512 + 16384 && d[8] == 0xAA && d[9] == 0xBB {
        let blk = &d[512..512 + 16384];
        let mut de = vec![0u8; 16384];
        for i in 0..8192 {
            de[i * 2 + 1] = blk[i];
            de[i * 2] = blk[8192 + i];
        }
        if let Some(r) = sniff_md(&de) {
            return Some(r);
        }
        return Some((System::MegaDrive, "SMD intercalado"));
    }
    if let Some(r) = sniff_md(d) {
        return Some(r);
    }
    for off in [0x7FF0usize, 0x3FF0, 0x1FF0] {
        if at(off, b"TMR SEGA") {
            let region = d.get(off + 0xF).map(|b| b >> 4).unwrap_or(4);
            return Some(if (5..=7).contains(&region) {
                (System::GameGear, "TMR SEGA (GG)")
            } else {
                (System::MasterSystem, "TMR SEGA")
            });
        }
    }
    if at(0x400, b"ATARI APPROVED DATA HEADER ATRI") {
        return Some((System::Jaguar, "header Jaguar"));
    }
    if sniff_snes(d, size) {
        return Some((System::Snes, "header SNES"));
    }
    if at(0, b"DOS") && (size == 901_120 || size == 1_802_240) {
        return Some((System::Amiga, "ADF"));
    }
    if at(0, b"RDSK") || (at(0, b"DOS") && size > 2_000_000) {
        return Some((System::Amiga, "HDF"));
    }
    if d.len() > 7 && &d[2..5] == b"-lh" {
        return Some((System::Amiga, "LHA"));
    }
    if at(0, b"AB") || at(0x4000, b"AB") {
        return Some((System::Msx, "cartucho MSX"));
    }
    None
}

fn sniff_md(d: &[u8]) -> Option<(System, &'static str)> {
    let at = |o: usize, s: &[u8]| d.len() >= o + s.len() && &d[o..o + s.len()] == s;
    if at(0x100, b"SEGA") || at(0x101, b"SEGA") {
        let head = &d[..d.len().min(2048)];
        let mars = head.windows(4).any(|w| w == b"MARS");
        let vec_3f0 = d.len() >= 8 && d[4..8] == [0, 0, 0x03, 0xF0];
        if mars || vec_3f0 {
            return Some((System::Sega32x, "SEGA + MARS (32X)"));
        }
        return Some((System::MegaDrive, "SEGA @0x100"));
    }
    None
}

fn sniff_snes(d: &[u8], size: u64) -> bool {
    let copier = if size % 1024 == 512 { 512 } else { 0 };
    for base in [0x7FC0usize, 0xFFC0, 0x40FFC0] {
        let o = base + copier;
        if d.len() < o + 0x20 {
            continue;
        }
        let comp = u16::from_le_bytes([d[o + 0x1C], d[o + 0x1D]]);
        let sum = u16::from_le_bytes([d[o + 0x1E], d[o + 0x1F]]);
        let map = d[o + 0x15];
        let title_ok = d[o..o + 21].iter().all(|&c| (0x20..0x7F).contains(&c) || c == 0);
        if comp ^ sum == 0xFFFF && title_ok && matches!(map & 0xEF, 0x20 | 0x21 | 0x22 | 0x23 | 0x25 | 0x2A | 0x30 | 0x31 | 0x32 | 0x35 | 0x3A) {
            return true;
        }
    }
    false
}

fn detect_plain(path: &Path, ext: &str, hint: Option<System>) -> Result<(System, String)> {
    if ext == "mod" && hint == Some(System::Zeebo) {
        return Ok((System::Zeebo, "módulo BREW na pasta do Zeebo".into()));
    }
    if let Some(s) = by_unique_ext(ext) {
        // Extensão única: confirma (barato) só para ajustar GB/GBC e MD/32X.
        if matches!(s, System::GameBoy | System::MegaDrive | System::Msx) {
            if let Ok((d, size)) = read_head(path, HEAD) {
                if let Some((s2, why)) = sniff_cart(&d, size) {
                    let ok = match (s, s2) {
                        (System::GameBoy, System::GameBoyColor) => true,
                        (System::MegaDrive, System::Sega32x) => true,
                        _ => false,
                    };
                    if ok {
                        return Ok((s2, format!(".{ext} + {why}")));
                    }
                }
            }
            if s == System::Msx {
                if let Some(System::Msx2) = hint {
                    return Ok((System::Msx2, format!(".{ext} + pasta msx2")));
                }
            }
            // ".md" também é Markdown: sem cabeçalho SEGA e com cara de texto = não é jogo.
            if ext == "md" {
                if let Ok((d, size)) = read_head(path, 4096) {
                    let texty = d.iter().all(|&b| b == b'\n' || b == b'\r' || b == b'\t' || (0x20..0x7F).contains(&b) || b >= 0x80);
                    if size < 65536 && texty {
                        bail!("{}", crate::i18n::text("{} parece texto (Markdown), não ROM", &[&path.display()]));
                    }
                }
            }
        }
        return Ok((s, format!("extensão .{ext}")));
    }
    let (d, size) = read_head(path, HEAD)?;
    if ext.is_empty() {
        if [b"LIVE", b"PIRS", b"CON "].iter().any(|magic| d.starts_with(*magic)) {
            // O tipo do conteúdo STFS vem após o cabeçalho. 000B0000 é um TU.
            if d.get(0x344..0x348) == Some(&[0x00, 0x0b, 0x00, 0x00]) {
                bail!("{}", crate::i18n::tr("atualização de Xbox 360 (TU)"));
            }
            return Ok((System::Xbox360, "pacote STFS".into()));
        }
        if hint == Some(System::Xbox360) {
            bail!("{}", crate::i18n::text("pacote de Xbox 360 não reconhecido: {}", &[&path.display()]));
        }
    }
    if let Some((s, why)) = sniff_cart(&d, size) {
        let s = refine_with_hint(s, hint);
        return Ok((s, why.to_string()));
    }
    if let Some(h) = hint.filter(|s| *s != System::Zeebo) {
        return Ok((h, format!("pasta ({})", h.info().id)));
    }
    if ext == "rom" {
        // .rom sem assinatura: Jaguar (cartucho cru) é o caso mais comum.
        return Ok((System::Jaguar, ".rom sem assinatura".into()));
    }
    bail!("{}", crate::i18n::text("não reconheci o sistema de {}", &[&path.display()]))
}

/// MSX vs MSX2 e GB vs GBC: a pasta desempata.
fn refine_with_hint(s: System, hint: Option<System>) -> System {
    match (s, hint) {
        (System::Msx, Some(System::Msx2)) => System::Msx2,
        (System::MegaDrive, Some(System::SegaCd)) => System::MegaDrive,
        _ => s,
    }
}

// ---------------------------------------------------------------------------
// Discos: leitor de setores (ISO, BIN cru, CHD)
// ---------------------------------------------------------------------------

trait SectorSource {
    /// Lê os 2048 bytes de dados do usuário do setor `lba`.
    fn user_sector(&mut self, lba: u32) -> Result<Vec<u8>>;
}

struct FileSectors {
    f: File,
    sector_size: u64,
    data_off: u64,
    start: u64,
}

impl FileSectors {
    fn open(path: &Path, start: u64) -> Result<FileSectors> {
        let mut f = File::open(path)?;
        let first = read_at(&mut f, start, 16)?;
        let sync = [0x00u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
        let (sector_size, data_off) = if first.len() >= 16 && first[..12] == sync {
            (2352, if first[15] == 2 { 24 } else { 16 })
        } else {
            (2048, 0)
        };
        Ok(FileSectors { f, sector_size, data_off, start })
    }
    fn with_mode(path: &Path, sector_size: u64, data_off: u64, start: u64) -> Result<FileSectors> {
        Ok(FileSectors { f: File::open(path)?, sector_size, data_off, start })
    }
}

impl SectorSource for FileSectors {
    fn user_sector(&mut self, lba: u32) -> Result<Vec<u8>> {
        let off = self.start + lba as u64 * self.sector_size + self.data_off;
        let v = read_at(&mut self.f, off, 2048)?;
        if v.len() < 2048 {
            bail!("setor {lba} fora da imagem");
        }
        Ok(v)
    }
}

struct ChdSectors {
    chd: chd::Chd<BufReader<File>>,
    hunk_size: u64,
    frame: u64,
    data_off: Option<u64>,
    comp: Vec<u8>,
    cache: HashMap<u32, Vec<u8>>,
}

impl ChdSectors {
    fn read_logical(&mut self, off: u64, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let mut pos = off;
        while out.len() < len {
            let h = (pos / self.hunk_size) as u32;
            let within = (pos % self.hunk_size) as usize;
            if !self.cache.contains_key(&h) {
                let mut buf = vec![0u8; self.hunk_size as usize];
                let mut hunk = self.chd.hunk(h).map_err(|e| anyhow!("chd hunk {h}: {e:?}"))?;
                hunk.read_hunk_in(&mut self.comp, &mut buf).map_err(|e| anyhow!("chd: {e:?}"))?;
                self.cache.insert(h, buf);
            }
            let buf = &self.cache[&h];
            let take = (buf.len() - within).min(len - out.len());
            out.extend_from_slice(&buf[within..within + take]);
            pos += take as u64;
        }
        Ok(out)
    }
}

impl SectorSource for ChdSectors {
    fn user_sector(&mut self, lba: u32) -> Result<Vec<u8>> {
        let base = lba as u64 * self.frame;
        let data_off = match self.data_off {
            Some(o) => o,
            None => {
                let first = self.read_logical(0, 16)?;
                let sync = [0x00u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
                let o = if self.frame >= 2352 && first[..12] == sync {
                    if first[15] == 2 { 24 } else { 16 }
                } else {
                    0
                };
                self.data_off = Some(o);
                o
            }
        };
        self.read_logical(base + data_off, 2048)
    }
}

/// Resultado da inspeção de um disco.
fn sniff_disc(src: &mut dyn SectorSource, hint: Option<System>) -> Option<(System, String)> {
    let s0 = src.user_sector(0).ok()?;
    let at = |d: &[u8], o: usize, s: &[u8]| d.len() >= o + s.len() && &d[o..o + s.len()] == s;
    if at(&s0, 0, b"SEGADISCSYSTEM") {
        let is32x = s0[..0x400.min(s0.len())].windows(4).any(|w| w == b"32X ") || s0.windows(4).any(|w| w == b"MARS");
        return Some((System::SegaCd, if is32x { "Sega CD 32X".into() } else { "SEGADISCSYSTEM".into() }));
    }
    if at(&s0, 0, b"SEGA SEGASATURN") {
        return Some((System::Saturn, "SEGA SEGASATURN".into()));
    }
    if at(&s0, 0, b"SEGA SEGAKATANA") {
        return Some((System::Dreamcast, "SEGA SEGAKATANA".into()));
    }
    if s0.len() > 7 && s0[0] == 0x01 && s0[1..6] == [0x5A; 5] && s0[6] == 0x01 {
        return Some((System::Panasonic3do, "Opera FS (3DO)".into()));
    }
    // PC Engine CD: "PC Engine CD-ROM SYSTEM" no 2º setor da trilha de dados
    if let Ok(s1) = src.user_sector(1) {
        if s1[..128.min(s1.len())].windows(23).any(|w| w == b"PC Engine CD-ROM SYSTEM") {
            return Some((System::PcEngineCd, "PC Engine CD-ROM SYSTEM".into()));
        }
    }
    let pvd = src.user_sector(16).ok()?;
    if at(&pvd, 1, b"CD-I ") && at(&pvd, 8, b"CD-RTOS") {
        return Some((System::PhilipsCdI, "CD-RTOS (Philips CD-i)".into()));
    }
    if !at(&pvd, 1, b"CD001") {
        return None;
    }
    let sys_id = String::from_utf8_lossy(&pvd[8..40]).trim().to_string();
    let vol_id = String::from_utf8_lossy(&pvd[40..72]).trim().to_string();
    let root_lba = u32::from_le_bytes(pvd[158..162].try_into().unwrap());
    let root_len = u32::from_le_bytes(pvd[166..170].try_into().unwrap());
    let vol_blocks = u32::from_le_bytes(pvd[80..84].try_into().unwrap());
    let mut names: Vec<(String, u32, u32)> = Vec::new();
    let sectors = ((root_len as usize + 2047) / 2048).clamp(1, 4);
    for i in 0..sectors {
        let Ok(dir) = src.user_sector(root_lba + i as u32) else { break };
        let mut p = 0usize;
        while p + 33 < dir.len() {
            let len = dir[p] as usize;
            if len == 0 {
                break;
            }
            if p + len > dir.len() {
                break;
            }
            let ext_lba = u32::from_le_bytes(dir[p + 2..p + 6].try_into().unwrap());
            let size = u32::from_le_bytes(dir[p + 10..p + 14].try_into().unwrap());
            let nlen = dir[p + 32] as usize;
            if p + 33 + nlen <= dir.len() {
                let n = String::from_utf8_lossy(&dir[p + 33..p + 33 + nlen]).to_ascii_uppercase();
                let n = n.split(';').next().unwrap_or("").to_string();
                names.push((n, ext_lba, size));
            }
            p += len;
        }
    }
    let find = |n: &str| names.iter().find(|(x, _, _)| x == n).cloned();
    if let Some((_, lba, _)) = find("SYSTEM.CNF") {
        if let Ok(cnf) = src.user_sector(lba) {
            let t = String::from_utf8_lossy(&cnf).to_ascii_uppercase();
            if t.contains("BOOT2") {
                return Some((System::Playstation2, "SYSTEM.CNF BOOT2".into()));
            }
            if t.contains("BOOT") {
                return Some((System::Playstation, "SYSTEM.CNF BOOT".into()));
            }
        }
    }
    if find("PSP_GAME").is_some() || find("UMD_DATA.BIN").is_some() || sys_id.contains("PSP GAME") {
        return Some((System::Psp, "PSP_GAME".into()));
    }
    if find("IPL.TXT").is_some() {
        return Some((System::NeoGeoCd, "IPL.TXT (Neo Geo CD)".into()));
    }
    if find("CD32.TM").is_some() || find("CDTV.TM").is_some() || sys_id.contains("CDTV") || sys_id.contains("AMIGA") {
        return Some((System::Amiga, "Amiga CD32/CDTV".into()));
    }
    if sys_id.contains("PLAYSTATION") {
        // DVD (> ~800 MB) = PS2
        if vol_blocks as u64 * 2048 > 900_000_000 {
            return Some((System::Playstation2, "PLAYSTATION (DVD)".into()));
        }
        return Some((System::Playstation, "PLAYSTATION".into()));
    }
    if let Some(h) = hint {
        return Some((h, format!("ISO9660 '{vol_id}' + pasta")));
    }
    None
}

/// As duas gerações usam XDVDFS. O executável na raiz separa XEX de XBE.
fn xbox_disc_system(path: &Path, hint: Option<System>) -> Option<System> {
    let mut f = File::open(path).ok()?;
    for base in [0u64, 0x0FD9_0000, 0x1830_0000, 0x0208_0000, 0x0204_0000, 0x0002_0600, 0x0000_FB20] {
        let header = read_at(&mut f, base + 0x10000, 28).ok()?;
        if header.len() < 28 || &header[..20] != b"MICROSOFT*XBOX*MEDIA" {
            continue;
        }
        let sector = u32::from_le_bytes(header[20..24].try_into().unwrap());
        let size = u32::from_le_bytes(header[24..28].try_into().unwrap()) as usize;
        if size > 0 && size <= 1024 * 1024 {
            let root = read_at(&mut f, base + u64::from(sector) * 2048, size).ok()?;
            let mut pending = vec![0usize];
            let mut seen = HashSet::new();
            while let Some(offset) = pending.pop() {
                if !seen.insert(offset) {
                    continue;
                }
                let Some(entry) = root.get(offset..offset + 14) else { continue };
                let len = usize::from(entry[13]);
                if let Some(name) = root.get(offset + 14..offset + 14 + len) {
                    if entry[12] & 0x10 == 0 {
                        if name.eq_ignore_ascii_case(b"default.xex") { return Some(System::Xbox360); }
                        if name.eq_ignore_ascii_case(b"default.xbe") { return Some(System::Xbox); }
                    }
                }
                for pos in [0, 2] {
                    let child = u16::from_le_bytes([entry[pos], entry[pos + 1]]);
                    if child != 0 {
                        pending.push(usize::from(child) * 4);
                    }
                }
            }
        }
        return Some(if hint == Some(System::Xbox360) { System::Xbox360 } else { System::Xbox });
    }
    None
}

fn is_gamecube_header(head: &[u8]) -> bool {
    head.get(0x1c..0x20) == Some(&[0xc2, 0x33, 0x9f, 0x3d])
}

fn detect_image(path: &Path, ext: &str, hint: Option<System>) -> Result<(System, String)> {
    if matches!(ext, "iso" | "xiso") {
        if let Some(system) = xbox_disc_system(path, hint) {
            return Ok((system, format!("XDVDFS ({})", system.info().name)));
        }
        if ext == "xiso" {
            return Ok((hint.filter(|s| *s == System::Xbox360).unwrap_or(System::Xbox), ".xiso".into()));
        }
    }
    // .ccd/.mdf: a imagem real é .img/.mdf ao lado
    let img = if ext == "ccd" { path.with_extension("img") } else { path.to_path_buf() };
    let (head, size) = read_head(&img, HEAD)?;
    if matches!(ext, "iso" | "gcm") {
        if is_gamecube_header(&head) {
            return Ok((System::GameCube, "cabeçalho de disco de GameCube".into()));
        }
        if ext == "gcm" || (hint == Some(System::GameCube) && head.get(0x18..0x1c) == Some(&[0x5d, 0x1c, 0x9e, 0xa3])) {
            bail!("{}", crate::i18n::tr("imagem de GameCube não reconhecida"));
        }
    }
    let sync = [0x00u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
    let is_disc = head.len() >= 12 && head[..12] == sync || size >= 2048 * 18 && ext != "bin";
    if is_disc || (head.len() >= 12 && head[..12] == sync) {
        let mut src = FileSectors::open(&img, 0)?;
        if let Some((s, r)) = sniff_disc(&mut src, hint) {
            return Ok((s, r));
        }
    }
    if ext == "bin" || ext == "img" {
        // Pode ser cartucho (Mega Drive, 32X, Jaguar...).
        if let Some((s, why)) = sniff_cart(&head, size) {
            return Ok((refine_with_hint(s, hint), why.to_string()));
        }
        // Trilha de CD sem sync no início? Tenta como ISO de 2048.
        if size >= 2048 * 18 {
            let mut src = FileSectors::open(&img, 0)?;
            if let Some((s, r)) = sniff_disc(&mut src, hint) {
                return Ok((s, r));
            }
        }
    }
    if let Some(h) = hint {
        return Ok((h, format!("pasta ({})", h.info().id)));
    }
    bail!("{}", crate::i18n::text("não reconheci a imagem {}", &[&path.display()]))
}

// ---------------------------------------------------------------------------
// CUE
// ---------------------------------------------------------------------------

struct CueTrack {
    file: PathBuf,
    mode: String,
}

fn parse_cue(path: &Path) -> Result<Vec<CueTrack>> {
    let txt = std::fs::read(path)?;
    let txt = String::from_utf8_lossy(&txt);
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut cur_file: Option<PathBuf> = None;
    let mut tracks = Vec::new();
    for line in txt.lines() {
        let l = line.trim();
        let up = l.to_ascii_uppercase();
        if up.starts_with("FILE") {
            let name = if let (Some(a), Some(b)) = (l.find('"'), l.rfind('"')) {
                if b > a { l[a + 1..b].to_string() } else { String::new() }
            } else {
                l.split_whitespace().nth(1).unwrap_or("").to_string()
            };
            let mut p = dir.join(&name);
            if !p.exists() {
                // nomes com caixa diferente
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for e in rd.flatten() {
                        if e.file_name().to_string_lossy().eq_ignore_ascii_case(&name) {
                            p = e.path();
                            break;
                        }
                    }
                }
            }
            cur_file = Some(p);
        } else if up.starts_with("TRACK") {
            if let Some(f) = &cur_file {
                let mode = up.split_whitespace().nth(2).unwrap_or("").to_string();
                tracks.push(CueTrack { file: f.clone(), mode });
            }
        }
    }
    Ok(tracks)
}

fn detect_cue(path: &Path, hint: Option<System>) -> Result<(System, String)> {
    let tracks = parse_cue(path)?;
    let data = tracks.iter().find(|t| t.mode != "AUDIO");
    if let Some(t) = data {
        let (ss, off) = match t.mode.as_str() {
            "MODE1/2048" | "MODE2/2048" => (2048, 0),
            "MODE1/2352" => (2352, 16),
            "MODE2/2352" => (2352, 24),
            "MODE2/2336" => (2336, 8),
            _ => (2352, 16),
        };
        if t.file.exists() {
            let mut src = FileSectors::with_mode(&t.file, ss, off, 0)?;
            if let Some((s, r)) = sniff_disc(&mut src, hint) {
                return Ok((s, format!("cue: {r}")));
            }
            // MODE1/2352 que na verdade é MODE2 (comum em PS1 mal rotulado)
            let mut src = FileSectors::open(&t.file, 0)?;
            if let Some((s, r)) = sniff_disc(&mut src, hint) {
                return Ok((s, format!("cue: {r}")));
            }
        }
    }
    // Cue só de áudio / dados irreconhecíveis: hack MSU (cartucho + CD).
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    if let Some(dir) = path.parent() {
        for e in std::fs::read_dir(dir)?.flatten() {
            let p = e.path();
            let ps = p.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if ps != stem {
                continue;
            }
            match ext_of(&p).as_str() {
                "32x" => return Ok((System::Sega32x, "cue + cartucho .32x (CD32X)".into())),
                "md" | "gen" | "bin" | "smd" => {
                    if let Ok((d, size)) = read_head(&p, HEAD) {
                        if let Some((s @ (System::MegaDrive | System::Sega32x), _)) = sniff_cart(&d, size) {
                            return Ok((s, "cue + cartucho (MSU)".into()));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(h) = hint {
        return Ok((h, format!("cue + pasta ({})", h.info().id)));
    }
    bail!("{}", crate::i18n::text("não reconheci o disco {}", &[&path.display()]))
}

// ---------------------------------------------------------------------------
// CHD
// ---------------------------------------------------------------------------

fn make_tag(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

fn detect_chd(path: &Path, hint: Option<System>) -> Result<(System, String)> {
    let f = BufReader::new(File::open(path)?);
    let mut chd = chd::Chd::open(f, None).map_err(|e| anyhow!(crate::i18n::text("CHD inválido: {}", &[&format_args!("{e:?}")])))?;
    let hunk_size = chd.header().hunk_size() as u64;
    let unit = chd.header().unit_bytes() as u64;
    let mut is_gd = false;
    let mut is_dvd = false;
    let mut is_cd = false;
    let mut first_track_mode = String::new();
    let metas: std::result::Result<Vec<chd::metadata::Metadata>, _> = chd.metadata_refs().try_into();
    if let Ok(metas) = metas {
        for m in metas {
            let tag = m.metatag;
            if tag == make_tag(b"CHGD") || tag == make_tag(b"CHGT") {
                is_gd = true;
            } else if tag == make_tag(b"DVD ") {
                is_dvd = true;
            } else if tag == make_tag(b"CHT2") || tag == make_tag(b"CHTR") || tag == make_tag(b"CHCD") {
                is_cd = true;
                if first_track_mode.is_empty() {
                    let t = String::from_utf8_lossy(&m.value).to_string();
                    if let Some(p) = t.find("TYPE:") {
                        first_track_mode = t[p + 5..].split_whitespace().next().unwrap_or("").to_string();
                    }
                }
            }
        }
    }
    if is_gd {
        return Ok((System::Dreamcast, "CHD GD-ROM".into()));
    }
    let frame = if is_dvd || unit == 2048 { 2048 } else { 2448 };
    let data_off = match first_track_mode.as_str() {
        "MODE1" | "MODE2_FORM1" => Some(0),
        "MODE1_RAW" => Some(16),
        "MODE2_RAW" => Some(24),
        "AUDIO" => None,
        _ => None,
    };
    let mut src = ChdSectors { chd, hunk_size, frame, data_off, comp: Vec::new(), cache: HashMap::new() };
    if let Some((s, r)) = sniff_disc(&mut src, hint) {
        return Ok((s, format!("CHD: {r}")));
    }
    let _ = is_cd;
    if let Some(h) = hint {
        return Ok((h, format!("CHD + pasta ({})", h.info().id)));
    }
    if is_dvd {
        return Ok((System::Playstation2, "CHD DVD".into()));
    }
    bail!("{}", crate::i18n::text("não reconheci o CHD {}", &[&path.display()]))
}

// ---------------------------------------------------------------------------
// PBP (EBOOT de PSP ou de PS1)
// ---------------------------------------------------------------------------

fn detect_pbp(path: &Path) -> Result<(System, String)> {
    let mut f = File::open(path)?;
    let h = read_at(&mut f, 0, 40)?;
    if h.len() < 40 || &h[0..4] != b"\0PBP" {
        bail!("{}", crate::i18n::tr("PBP inválido"));
    }
    let psar = u32::from_le_bytes(h[36..40].try_into().unwrap()) as u64;
    let magic = read_at(&mut f, psar, 12)?;
    if magic.starts_with(b"PSISOIMG") || magic.starts_with(b"PSTITLEIMG") {
        return Ok((System::Playstation, "EBOOT de PS1".into()));
    }
    Ok((System::Psp, "EBOOT de PSP".into()))
}

// ---------------------------------------------------------------------------
// M3U
// ---------------------------------------------------------------------------

pub fn m3u_first(path: &Path) -> Result<PathBuf> {
    let f = BufReader::new(File::open(path)?);
    let dir = path.parent().unwrap_or(Path::new("."));
    for line in f.lines() {
        let l = line?;
        let l = l.trim().trim_start_matches('\u{feff}');
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let p = Path::new(l);
        let resolved = if p.is_absolute() { p.to_path_buf() } else { dir.join(p) };
        if !p.is_absolute() && p.has_root() && !resolved.is_file() {
            let sibling = dir.join(l.trim_start_matches(['\\', '/']));
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
        return Ok(resolved);
    }
    bail!("{}", crate::i18n::text("m3u vazio: {}", &[&path.display()]))
}

// ---------------------------------------------------------------------------
// ZIP / 7z
// ---------------------------------------------------------------------------

pub fn list_archive(path: &Path) -> Result<Vec<(String, u64)>> {
    match ext_of(path).as_str() {
        "zip" => {
            let f = File::open(path)?;
            let mut z = zip::ZipArchive::new(BufReader::new(f))?;
            let mut v = Vec::with_capacity(z.len());
            for i in 0..z.len() {
                let e = z.by_index_raw(i)?;
                if !e.is_dir() {
                    let name = e.name().map(|n| n.to_string()).unwrap_or_default();
                    v.push((name, e.size()));
                }
            }
            Ok(v)
        }
        "7z" => {
            let mut f = File::open(path)?;
            let a = sevenz_rust2::Archive::read(&mut f, &sevenz_rust2::Password::empty())
                .map_err(|e| anyhow!("7z: {e}"))?;
            Ok(a.files.iter().filter(|e| !e.is_directory && e.has_stream).map(|e| (e.name.clone(), e.size)).collect())
        }
        _ => bail!("{}", crate::i18n::tr("não é arquivo compactado")),
    }
}

/// Lê (até `max` bytes) uma entrada do arquivo compactado.
pub fn read_archive_entry(path: &Path, entry: &str, max: usize) -> Result<Vec<u8>> {
    match ext_of(path).as_str() {
        "zip" => {
            let f = File::open(path)?;
            let mut z = zip::ZipArchive::new(BufReader::new(f))?;
            let mut e = z.by_name(entry)?;
            let mut buf = Vec::with_capacity((e.size() as usize).min(max));
            (&mut e).take(max as u64).read_to_end(&mut buf)?;
            Ok(buf)
        }
        "7z" => {
            let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
                .map_err(|e| anyhow!("7z: {e}"))?;
            let mut out = None;
            r.for_each_entries(|e, rd| {
                if e.name == entry {
                    let mut buf = Vec::new();
                    rd.take(max as u64).read_to_end(&mut buf)?;
                    out = Some(buf);
                    return Ok(false);
                }
                // precisa consumir para avançar em arquivos sólidos
                std::io::copy(rd, &mut std::io::sink())?;
                Ok(true)
            })
            .map_err(|e| anyhow!("7z: {e}"))?;
            out.ok_or_else(|| anyhow!(crate::i18n::text("entrada {} não encontrada", &[&entry])))
        }
        _ => bail!("{}", crate::i18n::tr("não é arquivo compactado")),
    }
}

fn is_neogeo_set(names: &[(String, u64)]) -> bool {
    let mut hits = 0;
    for (n, _) in names {
        let l = n.to_ascii_lowercase();
        let ext = Path::new(&l).extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        if matches!(ext.as_str(), "p1" | "p2" | "m1" | "s1" | "v1" | "v2" | "c1" | "c2")
            || l.contains("-p1.") || l.contains("-m1.") || l.contains("-s1.") || l.contains("-c1.") || l.contains("-v1.")
        {
            hits += 1;
        }
    }
    hits >= 2
}

fn detect_archive(path: &Path, hint: Option<System>) -> Result<(System, String, Content)> {
    let names = list_archive(path)?;
    let whole = Content::File(path.to_path_buf());
    if names.is_empty() {
        bail!("{}", crate::i18n::tr("arquivo compactado vazio"));
    }
    let lower: Vec<String> = names.iter().map(|(n, _)| n.replace('\\', "/").to_ascii_lowercase()).collect();
    if lower.iter().filter(|name| name.ends_with(".mod")).any(|name| {
        hint == Some(System::Zeebo) || name.strip_prefix("mod/")
            .and_then(|name| name.split_once('/'))
            .is_some_and(|(id, _)| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
                    && lower.contains(&format!("mif/{id}.mif"))
            })
    }) {
        return Ok((System::Zeebo, "pacote BREW do Zeebo".into(), whole));
    }
    if lower.iter().any(|n| n.ends_with(".slave")) {
        return Ok((System::Amiga, "WHDLoad (.slave)".into(), whole));
    }
    if is_neogeo_set(&names) {
        return Ok((System::NeoGeo, "romset Neo Geo".into(), whole));
    }
    // Entrada principal: maior arquivo com extensão de ROM conhecida.
    let rom_exts = [
        "nes", "fds", "unf", "sfc", "smc", "fig", "swc", "bs", "gb", "gbc", "gba", "z64", "n64", "v64", "32x", "md", "gen", "smd", "bin",
        "sms", "sg", "gg", "j64", "jag", "rom", "abs", "cof", "neo", "adf", "adz", "dms", "ipf", "hdf", "lha", "mx1", "mx2", "dsk", "cas",
        "iso", "cue", "chd", "pce", "sgx", "a26",
    ];
    let mut best: Option<(String, u64)> = None;
    for (n, sz) in &names {
        let e = ext_of(Path::new(n));
        if rom_exts.contains(&e.as_str()) && best.as_ref().map(|b| *sz > b.1).unwrap_or(true) {
            best = Some((n.clone(), *sz));
        }
    }
    let exe_like = lower.iter().any(|n| n.ends_with(".exe") || n.ends_with(".com") || n.ends_with(".bat"));
    if best.is_none() {
        if exe_like && (hint == Some(System::Dos) || hint.is_none()) {
            return Ok((System::Dos, "zip com .exe (DOS)".into(), whole));
        }
        // Só patches/textos/imagens dentro: não é jogo.
        if lower.iter().all(|n| NOT_GAMES.contains(&ext_of(Path::new(n)).as_str())) {
            bail!("{}", crate::i18n::text("{} não contém um jogo (só patches/textos)", &[&path.display()]));
        }
        // Sem extensão de console: romset de arcade (FBNeo) ou NAOMI (flycast).
        let sys = match hint {
            Some(System::NeoGeo) => System::NeoGeo,
            Some(System::Dreamcast) => System::Dreamcast,
            _ => System::Arcade,
        };
        return Ok((sys, "romset de arcade".into(), whole));
    }
    let (entry, size) = best.unwrap();
    let iext = ext_of(Path::new(&entry));
    let inner = Content::Archived { archive: path.to_path_buf(), entry: entry.clone() };
    if let Some(s) = by_unique_ext(&iext) {
        if matches!(s, System::GameBoy | System::MegaDrive) {
            if let Ok(d) = read_archive_entry(path, &entry, HEAD) {
                if let Some((s2 @ (System::GameBoyColor | System::Sega32x), why)) = sniff_cart(&d, size) {
                    return Ok((s2, format!("{iext} no zip + {why}"), inner));
                }
            }
        }
        let s = refine_with_hint(s, hint);
        let content = if s == System::Amiga { whole } else { inner };
        return Ok((s, format!(".{iext} dentro do arquivo"), content));
    }
    let d = read_archive_entry(path, &entry, HEAD)?;
    if let Some((s, why)) = sniff_cart(&d, size) {
        let s = refine_with_hint(s, hint);
        return Ok((s, format!("{why} (dentro do arquivo)"), inner));
    }
    if let Some(h) = hint {
        // Dreamcast + zip sem assinatura = romset NAOMI/Atomiswave (o flycast abre o zip).
        let content = if matches!(h, System::Arcade | System::NeoGeo | System::Amiga | System::Dos | System::Dreamcast) { whole } else { inner };
        return Ok((h, format!("arquivo + pasta ({})", h.info().id), content));
    }
    bail!("{}", crate::i18n::text("não reconheci o conteúdo de {}", &[&path.display()]))
}
