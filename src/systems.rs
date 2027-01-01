//! Catálogo de sistemas: nome, núcleo padrão, extensões, pastas (padrão Batocera)
//! e cores do tema de cada console.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum System {
    Nes,
    MasterSystem,
    MegaDrive,
    Snes,
    GameBoy,
    GameBoyColor,
    GameBoyAdvance,
    Sega32x,
    SegaCd,
    NeoGeo,
    NeoGeoCd,
    Jaguar,
    Panasonic3do,
    Playstation,
    Saturn,
    N64,
    Dreamcast,
    Playstation2,
    Psp,
    NeoGeoPocket,
    NeoGeoPocketColor,
    PhilipsCdI,
    GameCube,
    Amiga,
    Msx,
    Msx2,
    GameGear,
    Dos,
    Arcade,
    Xbox,
    Xbox360,
    PcEngine,
    PcEngineCd,
    Atari2600,
    Zeebo,
}

pub struct SystemInfo {
    pub sys: System,
    /// Identificador curto (usado em pastas de save e na config).
    pub id: &'static str,
    pub name: &'static str,
    pub maker: &'static str,
    pub year: u16,
    /// Núcleo padrão (nome do arquivo sem `_libretro.dll`).
    pub core: &'static str,
    /// Extensões aceitas na biblioteca (minúsculas, sem ponto).
    pub exts: &'static [&'static str],
    /// Nomes de pasta reconhecidos (Batocera/EmulationStation + nomes comuns).
    pub folders: &'static [&'static str],
    /// Cor principal (RGB) e secundária para o cartão do sistema.
    pub color: [u8; 3],
    pub color2: [u8; 3],
    /// Mostrado no menu inicial mesmo sem jogos?
    pub primary: bool,
}

use System::*;

pub static SYSTEMS: &[SystemInfo] = &[
    SystemInfo { sys: Nes, id: "nes", name: "Nintendo (NES)", maker: "Nintendo", year: 1983, core: "mesen",
        exts: &["nes", "fds", "unf", "unif", "zip", "7z"], folders: &["nes", "famicom", "fds", "nintendo"],
        color: [214, 38, 49], color2: [70, 18, 28], primary: true },
    SystemInfo { sys: MasterSystem, id: "mastersystem", name: "Master System", maker: "Sega", year: 1985, core: "genesis_plus_gx",
        exts: &["sms", "sg", "zip", "7z"], folders: &["mastersystem", "sms", "master system", "sg-1000"],
        color: [32, 102, 214], color2: [16, 32, 78], primary: true },
    SystemInfo { sys: MegaDrive, id: "megadrive", name: "Mega Drive", maker: "Sega", year: 1988, core: "genesis_plus_gx",
        exts: &["md", "gen", "smd", "bin", "zip", "7z"], folders: &["megadrive", "genesis", "mega drive", "md"],
        color: [24, 24, 28], color2: [196, 30, 58], primary: true },
    SystemInfo { sys: Snes, id: "snes", name: "Super Nintendo", maker: "Nintendo", year: 1990, core: "bsnes",
        exts: &["sfc", "smc", "fig", "swc", "bs", "zip", "7z"], folders: &["snes", "sfc", "super nintendo", "superfamicom", "snesna"],
        color: [124, 92, 196], color2: [40, 28, 70], primary: true },
    SystemInfo { sys: GameBoy, id: "gb", name: "Game Boy", maker: "Nintendo", year: 1989, core: "gambatte",
        exts: &["gb", "zip", "7z"], folders: &["gb", "gameboy", "game boy"],
        color: [139, 172, 15], color2: [40, 56, 16], primary: true },
    SystemInfo { sys: GameBoyColor, id: "gbc", name: "Game Boy Color", maker: "Nintendo", year: 1998, core: "gambatte",
        exts: &["gbc", "gb", "zip", "7z"], folders: &["gbc", "gameboy color", "game boy color"],
        color: [236, 64, 122], color2: [76, 20, 50], primary: true },
    SystemInfo { sys: GameBoyAdvance, id: "gba", name: "Game Boy Advance", maker: "Nintendo", year: 2001, core: "mgba",
        exts: &["gba", "zip", "7z"], folders: &["gba", "gameboy advance", "game boy advance"],
        color: [76, 64, 196], color2: [26, 22, 70], primary: true },
    SystemInfo { sys: Sega32x, id: "sega32x", name: "32X", maker: "Sega", year: 1994, core: "picodrive",
        exts: &["32x", "bin", "cue", "zip", "7z"], folders: &["sega32x", "32x", "mega32x"],
        color: [230, 180, 30], color2: [80, 50, 10], primary: true },
    SystemInfo { sys: SegaCd, id: "segacd", name: "Mega CD", maker: "Sega", year: 1991, core: "genesis_plus_gx",
        exts: &["cue", "iso", "chd", "m3u"], folders: &["segacd", "megacd", "sega cd", "mega cd"],
        color: [40, 120, 200], color2: [14, 30, 60], primary: false },
    SystemInfo { sys: NeoGeo, id: "neogeo", name: "Neo Geo", maker: "SNK", year: 1990, core: "fbneo",
        exts: &["neo", "zip", "7z"], folders: &["neogeo", "neo geo", "snk - neo geo", "mvs", "aes"],
        color: [218, 165, 32], color2: [60, 40, 6], primary: true },
    SystemInfo { sys: NeoGeoCd, id: "neogeocd", name: "Neo Geo CD", maker: "SNK", year: 1994, core: "neocd",
        exts: &["cue", "chd", "iso", "m3u"], folders: &["neogeocd", "neo geo cd", "neogeo cd"],
        color: [200, 120, 30], color2: [60, 30, 8], primary: true },
    SystemInfo { sys: Jaguar, id: "jaguar", name: "Jaguar", maker: "Atari", year: 1993, core: "virtualjaguar",
        exts: &["j64", "jag", "rom", "abs", "cof", "bin", "zip", "7z"], folders: &["jaguar", "atarijaguar", "atari jaguar"],
        color: [200, 30, 40], color2: [40, 8, 12], primary: true },
    SystemInfo { sys: Panasonic3do, id: "3do", name: "3DO", maker: "Panasonic", year: 1993, core: "opera",
        exts: &["iso", "cue", "chd", "bin"], folders: &["3do", "jogos 3do", "panasonic 3do"],
        color: [190, 40, 40], color2: [50, 14, 14], primary: true },
    SystemInfo { sys: Playstation, id: "psx", name: "PlayStation", maker: "Sony", year: 1994, core: "mednafen_psx",
        exts: &["cue", "chd", "pbp", "m3u", "ccd", "iso", "img", "bin", "exe"], folders: &["psx", "ps1", "playstation", "psone"],
        color: [110, 120, 136], color2: [28, 30, 40], primary: true },
    SystemInfo { sys: Saturn, id: "saturn", name: "Saturn", maker: "Sega", year: 1994, core: "mednafen_saturn",
        exts: &["cue", "chd", "m3u", "ccd", "iso"], folders: &["saturn", "sega saturn"],
        color: [60, 70, 90], color2: [18, 20, 30], primary: true },
    SystemInfo { sys: N64, id: "n64", name: "Nintendo 64", maker: "Nintendo", year: 1996, core: "ares_n64",
        exts: &["z64", "n64", "v64", "zip", "7z"], folders: &["n64", "nintendo 64", "nintendo64"],
        color: [0, 140, 70], color2: [10, 40, 24], primary: true },
    SystemInfo { sys: Dreamcast, id: "dreamcast", name: "Dreamcast", maker: "Sega", year: 1998, core: "flycast",
        exts: &["chd", "gdi", "cdi", "cue", "m3u"], folders: &["dreamcast", "dc"],
        color: [240, 110, 30], color2: [70, 30, 8], primary: true },
    SystemInfo { sys: Playstation2, id: "ps2", name: "PlayStation 2", maker: "Sony", year: 2000, core: "pcsx2",
        exts: &["iso", "chd", "cso", "zso", "cue", "bin", "gz", "m3u"], folders: &["ps2", "playstation 2", "playstation2"],
        color: [30, 60, 160], color2: [10, 16, 50], primary: true },
    SystemInfo { sys: Psp, id: "psp", name: "PSP", maker: "Sony", year: 2004, core: "ppsspp",
        exts: &["iso", "cso", "pbp", "chd", "elf", "prx"], folders: &["psp"],
        color: [40, 40, 48], color2: [120, 120, 140], primary: true },
    SystemInfo { sys: NeoGeoPocket, id: "ngp", name: "Neo Geo Pocket", maker: "SNK", year: 1998, core: "mednafen_ngp",
        exts: &["ngp", "zip", "7z"], folders: &["ngp", "neo geo pocket"],
        color: [127, 124, 166], color2: [43, 40, 67], primary: true },
    SystemInfo { sys: NeoGeoPocketColor, id: "ngpc", name: "Neo Geo Pocket Color", maker: "SNK", year: 1999, core: "mednafen_ngp",
        exts: &["ngc", "ngpc", "npc", "zip", "7z"], folders: &["ngpc", "neo geo pocket color"],
        color: [37, 116, 215], color2: [14, 40, 91], primary: true },
    SystemInfo { sys: PhilipsCdI, id: "cdi", name: "Philips CD-i", maker: "Philips", year: 1991, core: "same_cdi",
        exts: &["chd", "iso", "cue"], folders: &["cdi", "cd-i", "philips cd-i"],
        color: [95, 105, 108], color2: [32, 40, 42], primary: true },
    SystemInfo { sys: GameCube, id: "gamecube", name: "GameCube", maker: "Nintendo", year: 2001, core: "dolphin",
        exts: &["iso", "gcm", "rvz", "gcz", "wia"], folders: &["gamecube", "game cube", "gc"],
        color: [99, 65, 181], color2: [34, 18, 73], primary: true },
    SystemInfo { sys: Amiga, id: "amiga", name: "Amiga", maker: "Commodore", year: 1985, core: "puae",
        exts: &["adf", "adz", "dms", "fdi", "ipf", "hdf", "hdz", "lha", "lzh", "slave", "info", "cue", "iso", "chd", "m3u", "zip", "7z"],
        folders: &["amiga", "amiga500", "amiga1200", "amiga600", "amigacd32", "amigacdtv", "cd32", "amiga_whd_games", "floppies", "cd-roms"],
        color: [230, 90, 40], color2: [60, 24, 12], primary: true },
    SystemInfo { sys: Msx, id: "msx", name: "MSX", maker: "ASCII", year: 1983, core: "bluemsx",
        exts: &["rom", "mx1", "mx2", "dsk", "cas", "ri", "zip", "7z"], folders: &["msx", "msx1"],
        color: [56, 120, 200], color2: [16, 32, 60], primary: true },
    SystemInfo { sys: Msx2, id: "msx2", name: "MSX2", maker: "ASCII", year: 1985, core: "bluemsx",
        exts: &["rom", "mx1", "mx2", "dsk", "cas", "ri", "zip", "7z"], folders: &["msx2", "msx2+", "msxturbor"],
        color: [80, 90, 210], color2: [20, 22, 66], primary: true },
    SystemInfo { sys: GameGear, id: "gamegear", name: "Game Gear", maker: "Sega", year: 1990, core: "genesis_plus_gx",
        exts: &["gg", "zip", "7z"], folders: &["gamegear", "game gear", "gg"],
        color: [50, 50, 60], color2: [20, 60, 120], primary: false },
    SystemInfo { sys: Dos, id: "dos", name: "MS-DOS", maker: "PC", year: 1981, core: "dosbox_pure",
        exts: &["zip", "dosz", "exe", "com", "bat", "conf"], folders: &["dos", "pc", "msdos"],
        color: [90, 90, 90], color2: [20, 20, 20], primary: false },
    SystemInfo { sys: Arcade, id: "arcade", name: "Arcade", maker: "Vários", year: 1978, core: "fbneo",
        exts: &["zip", "7z"], folders: &["arcade", "fbneo", "fba", "mame", "cps1", "cps2", "cps3"],
        color: [200, 40, 160], color2: [60, 10, 50], primary: false },
    SystemInfo { sys: PcEngine, id: "pcengine", name: "PC Engine", maker: "NEC", year: 1987, core: "mednafen_pce",
        exts: &["pce", "sgx", "zip", "7z"],
        folders: &["pcengine", "supergrafx", "tg16", "turbografx", "turbografx16", "turbografx-16", "pce"],
        color: [236, 96, 44], color2: [72, 26, 12], primary: false },
    SystemInfo { sys: PcEngineCd, id: "pcenginecd", name: "PC Engine CD", maker: "NEC", year: 1988, core: "mednafen_pce",
        exts: &["cue", "chd", "ccd", "iso", "m3u"], folders: &["pcenginecd", "pc engine cd", "tg-cd", "turbografxcd"],
        color: [236, 96, 44], color2: [72, 26, 12], primary: false },
    SystemInfo { sys: Atari2600, id: "atari2600", name: "Atari 2600", maker: "Atari", year: 1977, core: "stella",
        exts: &["a26", "bin", "zip", "7z"], folders: &["atari2600", "atari 2600", "a2600", "2600"],
        color: [176, 104, 52], color2: [52, 30, 16], primary: false },
    // Núcleo próprio (xbox_libretro, baseado no xbased): não precisa de BIOS nem HDD.
    SystemInfo { sys: Xbox, id: "xbox", name: "Xbox", maker: "Microsoft", year: 2001, core: "xbox",
        exts: &["iso", "xiso"], folders: &["xbox"],
        color: [16, 124, 16], color2: [6, 36, 8], primary: false },
    SystemInfo { sys: Xbox360, id: "xbox360", name: "Xbox 360", maker: "Microsoft", year: 2005, core: "xbox360",
        exts: &["iso", "xex", "zar", "m3u", ""], folders: &["xbox360", "xbox 360"],
        color: [108, 157, 36], color2: [37, 55, 14], primary: false },
    SystemInfo { sys: Zeebo, id: "zeebo", name: "Zeebo", maker: "TecToy", year: 2009, core: "zeebx",
        exts: &["zip", "7z", "mod"], folders: &["zeebo"],
        color: [25, 134, 177], color2: [10, 38, 66], primary: false },
];

impl System {
    pub fn info(self) -> &'static SystemInfo {
        SYSTEMS.iter().find(|s| s.sys == self).expect("sistema sem info")
    }
    pub fn from_id(id: &str) -> Option<System> {
        SYSTEMS.iter().find(|s| s.id.eq_ignore_ascii_case(id)).map(|s| s.sys)
    }
    pub fn storage_id(self) -> &'static str {
        if self == PcEngineCd { PcEngine.info().id } else { self.info().id }
    }
    pub fn all() -> impl Iterator<Item = System> {
        SYSTEMS.iter().map(|s| s.sys)
    }
}

/// Procura nas pastas do caminho um nome conhecido (do mais próximo ao mais distante).
pub fn system_from_folders(path: &std::path::Path) -> Option<System> {
    let mut cur = path.parent();
    let mut depth = 0;
    while let Some(dir) = cur {
        if depth > 6 {
            break;
        }
        if let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()) {
            for s in SYSTEMS {
                if s.folders.iter().any(|f| *f == name) {
                    return Some(s.sys);
                }
            }
            // Nomes alternativos usados para identificar diretórios de jogos.
            let loose: &[(&str, System)] = &[
                ("megadrive", MegaDrive), ("mega drive", MegaDrive), ("genesis", MegaDrive),
                ("32x", Sega32x), ("super nintendo", Snes), ("snes", Snes),
                ("playstation 2", Playstation2), ("ps2", Playstation2),
                ("playstation", Playstation), ("psx", Playstation),
                ("saturn", Saturn), ("dreamcast", Dreamcast), ("jaguar", Jaguar),
                ("neogeo cd", NeoGeoCd), ("neo geo cd", NeoGeoCd), ("neogeo", NeoGeo), ("neo geo", NeoGeo),
                ("3do", Panasonic3do), ("amiga", Amiga), ("n64", N64), ("nintendo 64", N64),
                ("msx2", Msx2), ("msx", Msx), ("gameboy advance", GameBoyAdvance),
                ("gameboy color", GameBoyColor), ("master system", MasterSystem), ("game gear", GameGear),
                ("psp", Psp),
                ("pc engine", PcEngine), ("pc-engine", PcEngine), ("turbografx", PcEngine), ("supergrafx", PcEngine),
                ("atari 2600", Atari2600), ("atari2600", Atari2600),
            ];
            for (k, s) in loose {
                if name.contains(k) {
                    return Some(*s);
                }
            }
        }
        cur = dir.parent();
        depth += 1;
    }
    None
}
