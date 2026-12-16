//! Intégration au système : démarrage avec la session et instance unique.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

/// Argument ajouté à la commande de démarrage automatique.
pub const AUTOSTART_ARG: &str = "--autostart";

/// Commande qui relance SpeakToMe : l'AppImage elle-même si on tourne depuis
/// une AppImage (le binaire extrait change à chaque lancement), sinon l'exécutable.
fn launch_target() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        return Some(PathBuf::from(appimage));
    }
    std::env::current_exe().ok()
}

// ---------------------------------------------------------------------------
// Démarrage avec le système
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod autostart_impl {
    use super::*;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "SpeakToMe";

    pub fn enabled() -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN, KEY_READ)
            .and_then(|k| k.get_value::<String, _>(NAME))
            .is_ok()
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_WRITE)?;
        if on {
            let exe =
                launch_target().ok_or_else(|| std::io::Error::other("exécutable introuvable"))?;
            key.set_value(NAME, &format!("\"{}\" {AUTOSTART_ARG}", exe.display()))
        } else {
            match key.delete_value(NAME) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        }
    }
}

#[cfg(not(windows))]
mod autostart_impl {
    use super::*;

    fn desktop_file() -> Option<PathBuf> {
        dirs_config().map(|d| d.join("autostart").join("speaktome.desktop"))
    }

    fn dirs_config() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }

    pub fn enabled() -> bool {
        desktop_file().is_some_and(|f| f.exists())
    }

    /// Échappe un chemin pour la clé Exec d'un fichier .desktop.
    fn quote(path: &std::path::Path) -> String {
        let s = path.to_string_lossy();
        let mut out = String::from("\"");
        for c in s.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let file = desktop_file().ok_or_else(|| std::io::Error::other("dossier introuvable"))?;
        if on {
            let exe =
                launch_target().ok_or_else(|| std::io::Error::other("exécutable introuvable"))?;
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=SpeakToMe\nComment=Intercom vocal sur le réseau local\nExec={} {AUTOSTART_ARG}\nIcon=speaktome\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
                quote(&exe)
            );
            std::fs::write(&file, content)
        } else {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        }
    }

    #[cfg(test)]
    #[test]
    fn guillemets() {
        assert_eq!(
            quote(std::path::Path::new("/a b/\"x\"$y")),
            "\"/a b/\\\"x\\\"\\$y\""
        );
    }
}

/// SpeakToMe démarre-t-il avec la session ?
pub fn autostart_enabled() -> bool {
    autostart_impl::enabled()
}

/// Active ou désactive le démarrage avec la session.
pub fn set_autostart(on: bool) -> std::io::Result<()> {
    autostart_impl::set(on)
}

// ---------------------------------------------------------------------------
// Instance unique
// ---------------------------------------------------------------------------

/// Fichier qui annonce l'instance en cours : « port jeton ».
fn instance_file() -> PathBuf {
    speaktome_core::paths::data_dir().join("instance")
}

/// Jeton aléatoire, pour qu'un autre programme ne puisse pas parler à SpeakToMe
/// au hasard d'un port local.
fn token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Si SpeakToMe tourne déjà, lui demande de se montrer et renvoie `true`.
pub fn signal_existing() -> bool {
    let Ok(text) = std::fs::read_to_string(instance_file()) else {
        return false;
    };
    let mut parts = text.split_whitespace();
    let (Some(port), Some(tok)) = (
        parts.next().and_then(|p| p.parse::<u16>().ok()),
        parts.next(),
    ) else {
        return false;
    };
    let addr = (Ipv4Addr::LOCALHOST, port).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if writeln!(stream, "{tok} show").is_err() {
        return false;
    }
    // L'instance répond « ok » si le jeton est le bon.
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Devient l'instance principale : écoute les demandes des lancements suivants.
/// `on_show` est appelé (depuis un autre fil) quand il faut montrer la fenêtre.
pub fn become_primary(on_show: impl Fn() + Send + 'static) {
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
        Ok(l) => l,
        Err(e) => {
            log::warn!("instance unique indisponible : {e}");
            return;
        }
    };
    let Ok(port) = listener.local_addr().map(|a| a.port()) else {
        return;
    };
    let tok = token();
    let file = instance_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = write_private(&file, &format!("{port} {tok}\n")) {
        log::warn!("instance unique indisponible : {e}");
        return;
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let mut parts = line.split_whitespace();
            if parts.next() == Some(tok.as_str()) && parts.next() == Some("show") {
                let _ = (&stream).write_all(b"ok\n");
                on_show();
            }
        }
    });
}

/// Écrit un fichier lisible par l'utilisateur seul (Unix) ; le dossier des
/// données est déjà propre à l'utilisateur sous Windows.
fn write_private(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(content.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, content)
    }
}

/// Retire le fichier d'instance en quittant.
pub fn release_instance() {
    let _ = std::fs::remove_file(instance_file());
}
