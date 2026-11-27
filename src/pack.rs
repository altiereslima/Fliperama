//! Formato do `core.bin`: pacote único com todos os núcleos libretro e BIOS.
//!
//! Layout:
//! ```text
//! [MAGIC 8][versão u32][qtd u32][offset_índice u64]   <- cabeçalho (24 bytes)
//! [blob 0][blob 1]...                                  <- dados (zstd ou crus)
//! [índice]                                             <- entradas
//! ```
//! Cada entrada do índice: `len_nome u16, nome utf8, método u8, crc u32,
//! tam_original u64, tam_comprimido u64, offset u64`.
//!
//! Em tempo de execução só o necessário é extraído (uma única vez) para
//! `%LOCALAPPDATA%\Fliperama\cache`, validado pelo CRC registrado no índice,
//! então a abertura de jogos depois da primeira vez não descomprime nada.

use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 8] = b"FLPCORE1";
pub const VERSION: u32 = 1;
const HEADER_LEN: u64 = 24;

pub const METHOD_STORE: u8 = 0;
pub const METHOD_ZSTD: u8 = 1;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub method: u8,
    pub crc: u32,
    pub raw_size: u64,
    pub comp_size: u64,
    pub offset: u64,
}

/// Marca no fim do Fliperama.exe quando o core.bin vai embutido nele:
/// `[início do pacote u64][tamanho do pacote u64][EMBED_MAGIC 8]`.
pub const EMBED_MAGIC: &[u8; 8] = b"FLPEMBD1";
pub const EMBED_TRAILER: u64 = 24;

pub struct Pack {
    path: PathBuf,
    /// Onde o pacote começa dentro do arquivo (0 = core.bin avulso).
    base: u64,
    entries: Vec<Entry>,
    by_name: HashMap<String, usize>,
}

impl Pack {
    pub fn open(path: &Path) -> Result<Pack> {
        Self::open_at(path, 0)
    }

    /// Pacote embutido no fim de um executável (ver `EMBED_MAGIC`).
    pub fn open_embedded(exe: &Path) -> Result<Option<Pack>> {
        let mut f = File::open(exe).with_context(|| format!("abrindo {}", exe.display()))?;
        let len = f.seek(SeekFrom::End(0))?;
        if len < EMBED_TRAILER + HEADER_LEN {
            return Ok(None);
        }
        f.seek(SeekFrom::Start(len - EMBED_TRAILER))?;
        let mut t = [0u8; EMBED_TRAILER as usize];
        f.read_exact(&mut t)?;
        if &t[16..24] != EMBED_MAGIC {
            return Ok(None);
        }
        let base = u64::from_le_bytes(t[0..8].try_into().unwrap());
        let size = u64::from_le_bytes(t[8..16].try_into().unwrap());
        if base.checked_add(size).and_then(|x| x.checked_add(EMBED_TRAILER)) != Some(len) {
            bail!("pacote embutido corrompido em {}", exe.display());
        }
        Self::open_at(exe, base).map(Some)
    }

    pub fn open_at(path: &Path, base: u64) -> Result<Pack> {
        let mut f = File::open(path).with_context(|| format!("abrindo {}", path.display()))?;
        f.seek(SeekFrom::Start(base))?;
        let mut hdr = [0u8; HEADER_LEN as usize];
        f.read_exact(&mut hdr)?;
        if &hdr[0..8] != MAGIC {
            bail!("{} não é um core.bin válido", path.display());
        }
        let version = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
        if version != VERSION {
            bail!("versão do core.bin não suportada: {version}");
        }
        let count = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
        let index_off = u64::from_le_bytes(hdr[16..24].try_into().unwrap());
        f.seek(SeekFrom::Start(base + index_off))?;
        let mut idx = Vec::new();
        f.read_to_end(&mut idx)?;
        let mut p = 0usize;
        let mut entries = Vec::with_capacity(count);
        let mut take = |n: usize| -> Result<&[u8]> {
            if p + n > idx.len() {
                bail!("índice do core.bin truncado");
            }
            let s = &idx[p..p + n];
            p += n;
            Ok(s)
        };
        for _ in 0..count {
            let nlen = u16::from_le_bytes(take(2)?.try_into().unwrap()) as usize;
            let name = String::from_utf8(take(nlen)?.to_vec())?;
            let method = take(1)?[0];
            let crc = u32::from_le_bytes(take(4)?.try_into().unwrap());
            let raw_size = u64::from_le_bytes(take(8)?.try_into().unwrap());
            let comp_size = u64::from_le_bytes(take(8)?.try_into().unwrap());
            let offset = u64::from_le_bytes(take(8)?.try_into().unwrap());
            entries.push(Entry { name, method, crc, raw_size, comp_size, offset });
        }
        let by_name = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.to_ascii_lowercase(), i))
            .collect();
        Ok(Pack { path: path.to_path_buf(), base, entries, by_name })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(&name.replace('\\', "/").to_ascii_lowercase()).map(|&i| &self.entries[i])
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Entradas cujo nome começa com `prefix` (ex.: "system/pcsx2/").
    pub fn with_prefix<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a Entry> + 'a {
        let p = prefix.replace('\\', "/").to_ascii_lowercase();
        self.entries.iter().filter(move |e| e.name.to_ascii_lowercase().starts_with(&p))
    }

    /// Lê e descomprime uma entrada inteira para a memória.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>> {
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(self.base + e.offset))?;
        let mut comp = vec![0u8; e.comp_size as usize];
        f.read_exact(&mut comp)?;
        let data = match e.method {
            METHOD_STORE => comp,
            METHOD_ZSTD => {
                let mut out = Vec::with_capacity(e.raw_size as usize);
                let mut dec = zstd::stream::read::Decoder::with_buffer(&comp[..])?;
                dec.window_log_max(31)?;
                dec.read_to_end(&mut out)?;
                out
            }
            m => bail!("método de compressão desconhecido {m}"),
        };
        if data.len() as u64 != e.raw_size {
            bail!("tamanho inesperado ao extrair {}", e.name);
        }
        Ok(data)
    }
}

/// Cache de extração: mantém um manifesto `nome -> crc` para saber se o
/// arquivo extraído ainda corresponde ao conteúdo do `core.bin`.
pub struct ExtractCache {
    root: PathBuf,
    manifest: HashMap<String, (u32, u64)>,
    dirty: bool,
}

impl ExtractCache {
    pub fn open(root: &Path) -> ExtractCache {
        let _ = fs::create_dir_all(root);
        let mut manifest = HashMap::new();
        if let Ok(txt) = fs::read_to_string(root.join("manifest.txt")) {
            for line in txt.lines() {
                let mut it = line.splitn(3, '\t');
                if let (Some(c), Some(s), Some(n)) = (it.next(), it.next(), it.next()) {
                    if let (Ok(c), Ok(s)) = (u32::from_str_radix(c, 16), s.parse::<u64>()) {
                        manifest.insert(n.to_string(), (c, s));
                    }
                }
            }
        }
        ExtractCache { root: root.to_path_buf(), manifest, dirty: false }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path_of(&self, name: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in name.split('/') {
            p.push(part);
        }
        p
    }

    /// Garante que a entrada está extraída e atualizada. Retorna o caminho.
    pub fn ensure(&mut self, pack: &Pack, e: &Entry) -> Result<PathBuf> {
        let dst = self.path_of(&e.name);
        if let Some(&(crc, size)) = self.manifest.get(&e.name) {
            if crc == e.crc && size == e.raw_size {
                if let Ok(md) = fs::metadata(&dst) {
                    if md.len() == e.raw_size {
                        return Ok(dst);
                    }
                }
            }
        }
        let data = pack.read(e)?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        // Escreve em arquivo temporário e renomeia (não deixa DLL pela metade).
        let tmp = dst.with_extension("part");
        fs::write(&tmp, &data)?;
        if dst.exists() {
            // DLL pode estar carregada por outra instância: tenta remover, senão mantém.
            if fs::remove_file(&dst).is_err() {
                let _ = fs::remove_file(&tmp);
                return Ok(dst);
            }
        }
        fs::rename(&tmp, &dst)?;
        self.manifest.insert(e.name.clone(), (e.crc, e.raw_size));
        self.dirty = true;
        Ok(dst)
    }

    pub fn ensure_name(&mut self, pack: &Pack, name: &str) -> Result<Option<PathBuf>> {
        match pack.get(name) {
            Some(e) => {
                let e = e.clone();
                self.ensure(pack, &e).map(Some)
            }
            None => Ok(None),
        }
    }

    pub fn ensure_prefix(&mut self, pack: &Pack, prefix: &str) -> Result<usize> {
        let list: Vec<Entry> = pack.with_prefix(prefix).cloned().collect();
        for e in &list {
            self.ensure(pack, e)?;
        }
        Ok(list.len())
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let mut s = String::new();
        let mut names: Vec<_> = self.manifest.iter().collect();
        names.sort_by(|a, b| a.0.cmp(b.0));
        for (n, (c, sz)) in names {
            s.push_str(&format!("{c:08x}\t{sz}\t{n}\n"));
        }
        let _ = fs::write(self.root.join("manifest.txt"), s);
        self.dirty = false;
    }
}

impl Drop for ExtractCache {
    fn drop(&mut self) {
        self.save();
    }
}

// ---------------------------------------------------------------------------
// Escrita (usada pelo binário pack-core)
// ---------------------------------------------------------------------------

pub struct PackWriter {
    out: BufWriter<File>,
    pos: u64,
    entries: Vec<Entry>,
    level: i32,
}

impl PackWriter {
    pub fn create(path: &Path, level: i32) -> Result<PackWriter> {
        let f = File::create(path)?;
        let mut out = BufWriter::with_capacity(1 << 20, f);
        out.write_all(&[0u8; HEADER_LEN as usize])?;
        Ok(PackWriter { out, pos: HEADER_LEN, entries: Vec::new(), level })
    }

    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(u64, u64)> {
        let name = name.replace('\\', "/");
        if self.entries.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
            bail!("entrada duplicada: {name}");
        }
        let crc = crc32fast::hash(data);
        // Arquivos minúsculos ou já comprimidos ficam crus.
        let already = name.ends_with(".zip") || name.ends_with(".7z") || name.ends_with(".png") || name.ends_with(".zim");
        let (method, blob) = if data.len() < 512 || already {
            (METHOD_STORE, data.to_vec())
        } else {
            let mut enc = zstd::stream::Encoder::new(Vec::new(), self.level)?;
            enc.long_distance_matching(true)?;
            enc.window_log(27)?;
            enc.include_checksum(false)?;
            let _ = enc.multithread(8);
            enc.write_all(data)?;
            let c = enc.finish()?;
            if c.len() >= data.len() {
                (METHOD_STORE, data.to_vec())
            } else {
                (METHOD_ZSTD, c)
            }
        };
        self.out.write_all(&blob)?;
        let e = Entry {
            name,
            method,
            crc,
            raw_size: data.len() as u64,
            comp_size: blob.len() as u64,
            offset: self.pos,
        };
        self.pos += blob.len() as u64;
        let r = (e.raw_size, e.comp_size);
        self.entries.push(e);
        Ok(r)
    }

    pub fn finish(mut self) -> Result<u64> {
        let index_off = self.pos;
        for e in &self.entries {
            let nb = e.name.as_bytes();
            self.out.write_all(&(nb.len() as u16).to_le_bytes())?;
            self.out.write_all(nb)?;
            self.out.write_all(&[e.method])?;
            self.out.write_all(&e.crc.to_le_bytes())?;
            self.out.write_all(&e.raw_size.to_le_bytes())?;
            self.out.write_all(&e.comp_size.to_le_bytes())?;
            self.out.write_all(&e.offset.to_le_bytes())?;
        }
        self.out.flush()?;
        let mut f = self.out.into_inner().map_err(|e| anyhow::anyhow!("{e}"))?;
        let total = f.seek(SeekFrom::End(0))?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(MAGIC)?;
        f.write_all(&VERSION.to_le_bytes())?;
        f.write_all(&(self.entries.len() as u32).to_le_bytes())?;
        f.write_all(&index_off.to_le_bytes())?;
        f.flush()?;
        Ok(total)
    }
}

/// Lê um arquivo inteiro (helper do empacotador).
pub fn read_file(p: &Path) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    BufReader::new(File::open(p).with_context(|| format!("lendo {}", p.display()))?).read_to_end(&mut v)?;
    Ok(v)
}
