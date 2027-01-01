//! Núcleos e BIOS: extrai do `core.bin` sob demanda e, se faltar BIOS,
//! procura nas pastas próximas da ROM e no RetroBat.

use crate::pack::{ExtractCache, Pack};
use crate::paths;
use crate::systems::System;
use anyhow::{bail, Result};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

pub struct Assets {
    pack: Option<Pack>,
    cache: ExtractCache,
}

/// Arquivos do "system dir" que cada sistema precisa (prefixos no core.bin).
fn system_prefixes(sys: System) -> &'static [&'static str] {
    use System::*;
    match sys {
        Playstation => &["system/scph"],
        Saturn => &["system/sega_101.bin", "system/mpr-17933.bin", "system/saturn_bios.bin"],
        SegaCd | Sega32x | MegaDrive => &["system/bios_cd_", "system/32x_"],
        Dreamcast => &["system/dc/"],
        Playstation2 => &["system/pcsx2/"],
        Psp => &["system/ppsspp/"],
        PhilipsCdI => &["system/same_cdi/bios/", "system/cdi200.rom", "system/vmpega.rom"],
        GameCube => &["system/dolphin-emu/sys/"],
        Msx | Msx2 => &["system/machines/", "system/databases/"],
        NeoGeoCd => &["system/neocd/"],
        NeoGeo | Arcade => &["system/neogeo.zip", "system/fbneo/"],
        Panasonic3do => &["system/panafz", "system/goldstar.bin"],
        GameBoy | GameBoyColor => &["system/gb_bios.bin", "system/gbc_bios.bin"],
        GameBoyAdvance => &["system/gba_bios.bin"],
        Amiga => &["system/kick", "system/whdload."],
        Nes => &["system/disksys.rom"],
        PcEngine | PcEngineCd => &["system/syscard", "system/gexpress.pce"],
        _ => &[],
    }
}

/// BIOS essenciais (relativas ao system dir). Basta UMA de cada grupo existir.
fn required_bios(sys: System) -> &'static [&'static [&'static str]] {
    use System::*;
    match sys {
        Playstation => &[&["scph5501.bin", "scph5500.bin", "scph5502.bin", "scph1001.bin", "scph7001.bin", "scph101.bin"]],
        Saturn => &[&["sega_101.bin", "mpr-17933.bin"]],
        SegaCd => &[&["bios_CD_U.bin", "bios_CD_E.bin", "bios_CD_J.bin"]],
        Dreamcast => &[&["dc/dc_boot.bin"]],
        NeoGeoCd => &[
            &["neocd/neocd.bin", "neocd/neocd_z.rom", "neocd/top-sp1.bin", "neocd/front-sp1.bin", "neocd/uni-bioscd.rom",
              "neocd/neocd_f.rom", "neocd/neocd_t.rom", "neocd/neocd_sf.rom", "neocd/neocd_st.rom", "neocd/neocd_sz.rom"],
            &["neocd/000-lo.lo", "neocd/ng-lo.rom"],
        ],
        NeoGeo => &[&["fbneo/neogeo.zip", "neogeo.zip"]],
        PhilipsCdI => &[&["same_cdi/bios/cdimono1.zip"]],
        Panasonic3do => &[&["panafz10.bin", "panafz1.bin", "goldstar.bin"]],
        Amiga => &[&["kick34005.A500", "kick40068.A1200"]],
        _ => &[],
    }
}

impl Assets {
    pub fn open() -> Assets {
        // 1º: pacote embutido no próprio Fliperama.exe; 2º: core.bin avulso.
        let embedded = std::env::current_exe().ok().and_then(|exe| match Pack::open_embedded(&exe) {
            Ok(p) => p,
            Err(e) => {
                log::error!("{e:#}");
                None
            }
        });
        let pack = embedded.or_else(|| {
            paths::core_bin().and_then(|p| match Pack::open(&p) {
                Ok(p) => Some(p),
                Err(e) => {
                    log::error!("core.bin inválido: {e:#}");
                    None
                }
            })
        });
        let cache = ExtractCache::open(&paths::cache_dir());
        Assets { pack, cache }
    }

    pub fn has_pack(&self) -> bool {
        self.pack.is_some()
    }

    pub fn system_dir(&self) -> PathBuf {
        paths::ensure(self.cache.root().join("system"))
    }

    /// Caminho da DLL do núcleo (extraída do core.bin na primeira vez).
    pub fn core_path(&mut self, core: &str) -> Result<PathBuf> {
        let name = format!("cores/{core}_libretro.dll");
        if let Some(pack) = &self.pack {
            if let Some(p) = self.cache.ensure_name(pack, &name)? {
                self.cache.save();
                return Ok(p);
            }
        }
        let exe_dir = paths::exe_dir();
        for dir in [exe_dir.join("cores"), exe_dir.join("../../runtime/cores")] {
            let p = dir.join(format!("{core}_libretro.dll"));
            if p.exists() {
                return Ok(p);
            }
        }
        bail!("{}", crate::i18n::text("núcleo {} não encontrado no core.bin", &[&core]))
    }

    /// Prepara o system dir para o sistema: extrai BIOS do pacote e, se ainda
    /// faltar alguma essencial, procura perto da ROM.
    pub fn prepare_system(&mut self, sys: System, rom: &Path) -> PathBuf {
        let sysdir = self.system_dir();
        if let Some(pack) = &self.pack {
            for pre in system_prefixes(sys) {
                if let Err(e) = self.cache.ensure_prefix(pack, pre) {
                    log::warn!("falha extraindo {pre}: {e:#}");
                }
            }
            self.cache.save();
        }
        let dirs = bios_dirs(rom);
        if sys == System::PcEngineCd {
            prepare_syscard3(&sysdir, &dirs);
        }
        if sys == System::NeoGeoCd
            && required_bios(sys).iter().any(|group| !group.iter().any(|f| sysdir.join(f).is_file()))
        {
            prepare_neocd_archive(&sysdir, &dirs);
        }
        for group in required_bios(sys) {
            if group.iter().any(|f| sysdir.join(f).is_file()) {
                continue;
            }
            if let Some((name, found)) = find_bios_near(&dirs, group) {
                let dst = sysdir.join(name);
                if let Some(p) = dst.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                match std::fs::copy(&found, &dst) {
                    Ok(_) => log::info!("BIOS {} copiada de {}", name, found.display()),
                    Err(e) => log::warn!("falha copiando BIOS {}: {e}", found.display()),
                }
            } else {
                log::warn!("BIOS ausente para {:?}: {:?}", sys, group);
            }
        }
        sysdir
    }
}

fn bios_dirs(rom: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let exe = paths::exe_dir();
    for d in rom.ancestors().skip(1).take(4).chain(std::iter::once(exe.as_path())) {
        dirs.push(d.to_path_buf());
        for sub in ["bios", "system", "neocd", "dc"] {
            dirs.push(d.join(sub));
        }
    }
    dirs
}

fn find_bios_near<'a>(dirs: &[PathBuf], group: &[&'a str]) -> Option<(&'a str, PathBuf)> {
    for d in dirs {
        for name in group {
            let file = Path::new(name).file_name().unwrap();
            for cand in [d.join(name), d.join(file)] {
                if cand.is_file() {
                    return Some((name, cand));
                }
            }
        }
    }
    None
}

fn prepare_syscard3(sysdir: &Path, dirs: &[PathBuf]) {
    const NAME: &str = "syscard3.pce";
    const CARD_SIZE: usize = 256 * 1024;
    const HEADER_SIZE: usize = 512;
    const CARD_CRC: u32 = 0x6d9a73ef;
    let dst = sysdir.join(NAME);
    let candidates = std::iter::once(dst.clone()).chain(dirs.iter().map(|d| d.join(NAME)));
    for source in candidates {
        let Ok(file) = File::open(&source) else { continue };
        let mut data = Vec::new();
        if file.take((CARD_SIZE + HEADER_SIZE + 1) as u64).read_to_end(&mut data).is_err() {
            continue;
        }
        let card = match data.len() {
            CARD_SIZE => &data[..],
            n if n == CARD_SIZE + HEADER_SIZE => &data[HEADER_SIZE..],
            _ => continue,
        };
        if crc32fast::hash(card) != CARD_CRC {
            continue;
        }
        if source != dst || data.len() != CARD_SIZE {
            match fs::write(&dst, card) {
                Ok(()) => log::info!("System Card 3 preparado de {}", source.display()),
                Err(e) => log::warn!("falha preparando System Card 3 de {}: {e}", source.display()),
            }
        }
        return;
    }
    log::warn!("System Card 3 de PC Engine CD ausente ou com checksum inesperado");
}

fn prepare_neocd_archive(sysdir: &Path, dirs: &[PathBuf]) {
    let target = sysdir.join("neocd");
    let candidates = std::iter::once(target.join("neocdz.zip")).chain(
        dirs.iter().flat_map(|d| [d.join("neocd/neocdz.zip"), d.join("neocdz.zip")]),
    );
    for source in candidates {
        let Ok(file) = File::open(&source) else { continue };
        let Ok(mut archive) = zip::ZipArchive::new(BufReader::new(file)) else { continue };
        let required = [("neocd.bin", 524_288, 0xdf9de490), ("000-lo.lo", 131_072, 0x5a86cff2)];
        let mut files = Vec::new();
        for (name, size, crc) in required {
            let Ok(entry) = archive.by_name(name) else { break };
            let mut data = Vec::new();
            if entry.size() != size
                || entry.take(size + 1).read_to_end(&mut data).is_err()
                || crc32fast::hash(&data) != crc
            {
                break;
            }
            files.push((name, data));
        }
        if files.len() != required.len() {
            continue;
        }
        let result = fs::create_dir_all(&target).and_then(|()| {
            files.into_iter().try_for_each(|(name, data)| {
                let dst = target.join(name);
                if dst.is_file() { Ok(()) } else { fs::write(dst, data) }
            })
        });
        match result {
            Ok(()) => log::info!("BIOS de Neo Geo CD extraída de {}", source.display()),
            Err(e) => log::warn!("falha preparando BIOS de Neo Geo CD de {}: {e}", source.display()),
        }
        return;
    }
}
