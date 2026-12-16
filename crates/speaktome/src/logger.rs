//! Journal de diagnostic : console + petit fichier tournant
//! (`speaktome.log`, 1 Mo au plus, l'ancien gardé en `.old`).
//!
//! Jamais écrit depuis les fonctions de rappel audio. Aucun son n'est
//! journalisé, seulement des événements et des compteurs.

use std::io::Write;
use std::sync::Mutex;

use log::{Level, LevelFilter, Metadata, Record};

const MAX_SIZE: u64 = 1024 * 1024;

struct Logger {
    file: Mutex<Option<std::fs::File>>,
}

impl log::Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        m.level() <= Level::Info
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        // Les bibliothèques ne parlent qu'en cas de problème.
        if r.level() > Level::Warn && !r.target().starts_with("speaktome") {
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
        let line = format!("{h:02}:{m:02}:{s:02} UTC {:5} {}\n", r.level(), r.args());
        eprint!("{line}");
        if let Ok(mut f) = self.file.lock()
            && let Some(file) = f.as_mut()
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// Installe le journal ; le fichier trop gros est mis de côté.
pub fn init() {
    let path = speaktome_core::paths::log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_SIZE) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    let logger = Box::leak(Box::new(Logger {
        file: Mutex::new(file),
    }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    // Un plantage s'écrit dans le journal : sous Windows, l'application n'a pas
    // de console, il serait sinon invisible.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        log::error!(
            "PLANTAGE (fil {thread}) : {info}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        default_hook(info);
    }));
    log::info!(
        "SpeakToMe {} démarre ({} {})",
        speaktome_core::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
}
