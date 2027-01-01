#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(windows)]
mod associations;
mod assets;
mod audio;
mod capture;
mod config;
mod crash;
mod detect;
mod gfx;
mod i18n;
mod input;
mod libretro;
mod logger;
mod pack;
mod paths;
mod pixel_aa;
mod scrape;
mod xbox_content;
mod edge;
mod systems;
mod ui;

use std::path::PathBuf;
use std::time::Instant;

fn attach_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(|s| s.as_str());
    match first {
        #[cfg(windows)]
        Some("--listar-associacoes-roms" | "--associar-roms" | "--desassociar-roms") => {
            attach_console();
            let mode = match first {
                Some("--associar-roms") => associations::Mode::Register,
                Some("--desassociar-roms") => associations::Mode::Remove,
                _ => associations::Mode::List,
            };
            if let Err(error) = associations::run(mode, args.get(1).map(std::path::Path::new)) {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
        Some("--abrir-rom") => {
            let Some(rom) = args.get(1) else { return };
            launch(app::Mode::Play(PathBuf::from(rom)));
        }
        Some("--detect") => {
            attach_console();
            for a in &args[1..] {
                let t = Instant::now();
                match detect::detect(&PathBuf::from(a)) {
                    Ok(d) => println!("{:<12} {:<16} {:>7.2}ms  {}  [{}]", d.system.info().id, d.core, t.elapsed().as_secs_f64() * 1000.0, a, d.reason),
                    Err(e) => println!("ERRO {:>7.2}ms  {}  {e:#}", t.elapsed().as_secs_f64() * 1000.0, a),
                }
            }
        }
        Some("--bench") => {
            attach_console();
            logger::init(false, args.iter().any(|a| a == "--verbose"));
            crash::install();
            let mut max = 12.0;
            let mut roms = Vec::new();
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--max" => max = it.next().and_then(|v| v.parse().ok()).unwrap_or(max),
                    "--verbose" => {}
                    "--list" => {
                        if let Some(f) = it.next() {
                            if let Ok(t) = std::fs::read_to_string(f) {
                                roms.extend(t.lines().filter(|l| !l.trim().is_empty()).map(|l| PathBuf::from(l.trim())));
                            }
                        }
                    }
                    _ => roms.push(PathBuf::from(a)),
                }
            }
            if let Err(e) = app::run(app::Mode::Bench(roms, app::BenchOpts { max_seconds: max })) {
                eprintln!("{e:#}");
            }
        }
        Some("--teste-pixel-aa") => {
            attach_console();
            logger::init(false, false);
            crash::install();
            let refs = args.get(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("tests/pixel_aa"));
            let out = args.get(2).map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("fliperama-pixel-aa"));
            if let Err(e) = app::run(app::Mode::PixelAaCheck(refs, out)) {
                eprintln!("{e:#}");
            }
            if !app::PIXEL_AA_CHECK_OK.load(std::sync::atomic::Ordering::SeqCst) {
                std::process::exit(1);
            }
        }
        Some("--shot") => {
            attach_console();
            logger::init(false, false);
            crash::install();
            let dir = args.get(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("capturas"));
            let script = args.get(2..).map(|s| s.to_vec()).unwrap_or_default();
            if let Err(e) = app::run(app::Mode::Shot(dir, script)) {
                eprintln!("{e:#}");
            }
        }
        _ => {
            // Arquivo arrastado sobre o .exe ou passado por linha de comando.
            let rom = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from);
            let mode = match rom {
                Some(p) => app::Mode::Play(p),
                None => app::Mode::Launcher,
            };
            launch(mode);
        }
    }
}

fn launch(mode: app::Mode) {
    logger::init(cfg!(debug_assertions), false);
    crash::install();
    if let Err(error) = app::run(mode) {
        log::error!("{error:#}");
    }
}
