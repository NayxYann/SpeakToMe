//! Désinstallation depuis les paramètres (« à propos »), en gardant les
//! réglages ou en supprimant tout.
//!
//! - Windows : on lance le désinstalleur de l'installeur (`unins000.exe`), qui
//!   retire le programme, les raccourcis, ses clés de registre et le démarrage
//!   avec le système. Pour tout supprimer, un fichier repère est d'abord posé
//!   dans le dossier des données : le désinstalleur le voit et supprime ce
//!   dossier à la fin (voir `packaging/windows/speaktome.iss`).
//! - Linux (AppImage) : un petit script attend que SpeakToMe soit fermé, puis
//!   supprime l'AppImage (et le dossier des données pour tout supprimer).
//!
//! Dans les deux cas, le démarrage avec le système est retiré.

use std::path::{Path, PathBuf};

/// Repère lu par le désinstalleur Windows : présent, il supprime aussi le
/// dossier des données. Même nom que dans `speaktome.iss`.
#[cfg_attr(not(windows), allow(dead_code))]
pub const PURGE_MARKER: &str = "desinstallation-complete";

/// Ce qui sera lancé (Windows : le désinstalleur) ou supprimé (Linux :
/// l'AppImage). `None` : SpeakToMe n'a pas été installé ainsi (compilé à la
/// main, paquet de distribution…), la désinstallation n'est pas proposée.
pub fn target() -> Option<PathBuf> {
    if cfg!(windows) {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_uninstaller(p))
            .collect();
        found.sort();
        found.into_iter().next()
    } else {
        std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| p.is_file())
    }
}

fn is_uninstaller(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|n| n.starts_with("unins") && n.ends_with(".exe"))
}

/// Le dossier des données ne peut être supprimé que s'il est bien le nôtre
/// (garde-fou avant un effacement récursif).
fn data_dir_is_ours(data: &Path) -> bool {
    data.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == speaktome_core::paths::app_dir_name())
        && data.components().count() >= 3
}

/// Prépare puis lance la désinstallation. L'appelant quitte SpeakToMe juste
/// après (le désinstalleur ou le script attendent sa fermeture).
pub fn start(full: bool) -> Result<(), String> {
    let target = target().ok_or("désinstallation indisponible")?;
    let data = speaktome_core::paths::data_dir();
    if full && !data_dir_is_ours(&data) {
        return Err(format!(
            "dossier des données inattendu : {}",
            data.display()
        ));
    }
    if let Err(e) = crate::system::set_autostart(false) {
        log::warn!("démarrage avec le système non retiré : {e}");
    }
    launch(&target, &data, full)
}

#[cfg(windows)]
fn launch(uninstaller: &Path, data: &Path, full: bool) -> Result<(), String> {
    if full {
        std::fs::write(data.join(PURGE_MARKER), b"1").map_err(|e| e.to_string())?;
    }
    // Confirmation déjà donnée dans SpeakToMe : pas de seconde question,
    // seulement la barre de progression. Le désinstalleur ferme SpeakToMe s'il
    // tourne encore (CloseApplications).
    std::process::Command::new(uninstaller)
        .arg("/SILENT")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn launch(appimage: &Path, data: &Path, full: bool) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    // Les chemins passent en arguments ($2, $3), jamais dans le texte du script.
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.3; done
rm -f -- "$2"
if [ "$4" = 1 ]; then rm -rf -- "$3"; fi"#;
    std::process::Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(appimage)
        .arg(data)
        .arg(if full { "1" } else { "0" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Son propre groupe : il survit à la fermeture de SpeakToMe.
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_le_desinstalleur() {
        assert!(is_uninstaller(Path::new("C:/SpeakToMe/unins000.exe")));
        assert!(is_uninstaller(Path::new("unins001.EXE")));
        assert!(!is_uninstaller(Path::new("launchme.exe")));
        assert!(!is_uninstaller(Path::new("unins000.dat")));
    }

    #[test]
    fn meme_repere_que_l_installeur() {
        let iss = include_str!("../../../packaging/windows/speaktome.iss");
        assert!(iss.contains(&format!("\\{PURGE_MARKER}'")));
        assert!(iss.contains("{userappdata}\\SpeakToMe'"));
    }

    #[test]
    fn ne_supprime_que_son_dossier() {
        let name = speaktome_core::paths::app_dir_name();
        assert!(data_dir_is_ours(
            &Path::new("/home/a/.local/share").join(name)
        ));
        assert!(!data_dir_is_ours(Path::new("/home/a/.local/share")));
        assert!(!data_dir_is_ours(&Path::new("/").join(name)));
    }
}
