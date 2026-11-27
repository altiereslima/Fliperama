//! Núcleos e BIOS: extrai do `core.bin` sob demanda e, se faltar BIOS,
//! procura nas pastas próximas da ROM.

use crate::pack::{ExtractCache, Pack};
use crate::paths;
use crate::systems::System;
use anyhow::{bail, Result};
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
        Msx | Msx2 => &["system/machines/", "system/databases/"],
        NeoGeoCd => &["system/neocd/"],
        NeoGeo | Arcade => &["system/neogeo.zip", "system/fbneo/"],
        Panasonic3do => &["system/panafz", "system/goldstar.bin"],
        GameBoy | GameBoyColor => &["system/gb_bios.bin", "system/gbc_bios.bin"],
        GameBoyAdvance => &["system/gba_bios.bin"],
        Amiga => &["system/kick", "system/whdload."],
        Nes => &["system/disksys.rom"],
        PcEngine => &["system/syscard", "system/gexpress.pce"],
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
        NeoGeoCd => &[&["neocd/neocd.bin", "neocd/neocd_z.rom", "neocd/top-sp1.bin", "neocd/uni-bioscd.rom"], &["neocd/000-lo.lo"]],
        NeoGeo => &[&["neogeo.zip"]],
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
        bail!("núcleo {core} não encontrado no core.bin")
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
        for group in required_bios(sys) {
            if group.iter().any(|f| sysdir.join(f).exists()) {
                continue;
            }
            if let Some((name, found)) = find_bios_near(rom, group) {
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

/// Procura um dos arquivos do grupo perto da ROM: pasta da ROM, pastas-pai
/// (até três níveis) e subpastas de BIOS de cada uma.
fn find_bios_near<'a>(rom: &Path, group: &[&'a str]) -> Option<(&'a str, PathBuf)> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut cur = rom.parent();
    for _ in 0..4 {
        let Some(d) = cur else { break };
        dirs.push(d.to_path_buf());
        for sub in ["bios", "BIOS", "system", "System", "Bios", "neocd", "dc"] {
            dirs.push(d.join(sub));
        }
        cur = d.parent();
    }
    for d in &dirs {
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
