use std::path::PathBuf;

/// Erreurs du cœur de SpeakToMe.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("fichier : {0}")]
    Io(#[from] std::io::Error),

    #[error("réseau : {0}")]
    Http(String),

    #[error("réponse illisible : {0}")]
    Json(#[from] serde_json::Error),

    #[error("version illisible : {0}")]
    Version(#[from] semver::Error),

    #[error("somme de contrôle incorrecte pour {file} (attendu {expected}, obtenu {actual})")]
    Checksum {
        file: String,
        expected: String,
        actual: String,
    },

    #[error("aucun fichier de mise à jour pour cette plateforme")]
    NoAsset,

    #[error("somme de contrôle introuvable pour {0}")]
    NoChecksum(String),

    #[error("emplacement introuvable : {0}")]
    MissingPath(PathBuf),

    #[error("clé de l'autre ordinateur refusée")]
    BadKey,

    #[error("générateur aléatoire indisponible")]
    Random,
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Error::Http(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
