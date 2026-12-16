//! Emplacements des données de SpeakToMe.
//!
//! - Windows : `%APPDATA%\SpeakToMe`
//! - Linux : `~/.local/share/speaktome`

use std::path::PathBuf;

/// Nom du dossier de données, selon la convention de chaque système.
pub fn app_dir_name() -> &'static str {
    if cfg!(windows) {
        "SpeakToMe"
    } else {
        "speaktome"
    }
}

/// Dossier des données (réglages, journal, téléchargements).
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(app_dir_name())
}

/// Fichier des réglages.
pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// Journal de diagnostic (petit, tournant).
pub fn log_path() -> PathBuf {
    data_dir().join("speaktome.log")
}

/// Dossier des téléchargements temporaires (mises à jour).
pub fn downloads_dir() -> PathBuf {
    data_dir().join("downloads")
}
