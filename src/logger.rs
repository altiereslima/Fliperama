//! Log simples em arquivo (%LOCALAPPDATA%\Fliperama\fliperama.log) + console opcional.

use std::io::Write;
use std::sync::Mutex;

struct Logger {
    file: Mutex<Option<std::fs::File>>,
    console: bool,
    level: log::LevelFilter,
}

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.level
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let line = format!("[{:<5}] {}: {}\n", r.level(), r.target(), r.args());
        if let Ok(mut f) = self.file.lock() {
            if let Some(f) = f.as_mut() {
                let _ = f.write_all(line.as_bytes());
            }
        }
        if self.console {
            eprint!("{line}");
        }
    }
    fn flush(&self) {
        if let Ok(mut f) = self.file.lock() {
            if let Some(f) = f.as_mut() {
                let _ = f.flush();
            }
        }
    }
}

pub fn init(console: bool, verbose: bool) {
    let path = crate::paths::cache_dir().join("fliperama.log");
    let file = std::fs::File::create(path).ok();
    let level = if verbose { log::LevelFilter::Trace } else { log::LevelFilter::Info };
    let logger = Box::leak(Box::new(Logger { file: Mutex::new(file), console, level }));
    let _ = log::set_logger(logger);
    log::set_max_level(level);
}
