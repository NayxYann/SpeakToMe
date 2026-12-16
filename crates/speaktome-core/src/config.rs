//! Réglages de SpeakToMe, dans un fichier JSON (`paths::config_path`).
//!
//! Enregistrement immédiat à chaque changement, écriture atomique (fichier
//! temporaire puis renommage) : une coupure ne laisse jamais un fichier à
//! moitié écrit. Une valeur absente ou illisible prend sa valeur par défaut.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Result;

/// Ordinateur favori.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    pub name: String,
    pub address: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Nom visible sur le réseau (vide : nom de l'ordinateur).
    pub name: String,
    /// Micro et sortie choisis (identifiant du périphérique ; vide : par défaut).
    pub input: String,
    pub output: String,
    /// Volume de la voix reçue, 0 à 2 (200 %).
    pub volume: f32,
    pub allow_boost: bool,
    pub muted: bool,
    pub noise: bool,
    /// Intensité du débruitage, 0 à 1.
    pub noise_strength: f32,
    pub favorites: Vec<Favorite>,
    /// Se connecter au premier favori présent au démarrage.
    pub autoconnect: bool,
    /// 0 fenêtre, 1 réduite, 2 notification (démarrage avec le système).
    pub start_mode: u8,
    /// 0 quitter, 1 cacher dans la zone de notification.
    pub close_action: u8,
    /// "auto", "fr", "en".
    pub language: String,
    pub update_check: bool,
    /// None : selon la version installée (une préliminaire reçoit les préliminaires).
    pub update_prerelease: Option<bool>,
    /// Indice de la couleur d'accent.
    pub accent: u8,
    pub reduce_motion: bool,
    /// Taille de fenêtre retenue.
    pub window: Option<(f32, f32)>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: String::new(),
            input: String::new(),
            output: String::new(),
            volume: 1.0,
            allow_boost: false,
            muted: false,
            noise: true,
            noise_strength: 0.8,
            favorites: Vec::new(),
            autoconnect: false,
            start_mode: 0,
            close_action: 1,
            language: "auto".into(),
            update_check: true,
            update_prerelease: None,
            accent: 0,
            reduce_motion: false,
            window: None,
        }
    }
}

impl Config {
    /// Lit les réglages ; fichier absent ou illisible : valeurs par défaut.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Config>(&text) {
            Ok(c) => c.sanitized(),
            Err(e) => {
                log::warn!("réglages illisibles, valeurs par défaut : {e}");
                // On garde une copie du fichier abîmé pour le diagnostic.
                let _ = std::fs::copy(path, path.with_extension("json.illisible"));
                Self::default()
            }
        }
    }

    /// Ramène les valeurs dans leurs limites (fichier modifié à la main).
    pub fn sanitized(mut self) -> Self {
        let max = if self.allow_boost { 2.0 } else { 1.0 };
        if !self.volume.is_finite() {
            self.volume = 1.0;
        }
        self.volume = self.volume.clamp(0.0, max);
        if !self.noise_strength.is_finite() {
            self.noise_strength = 0.8;
        }
        self.noise_strength = self.noise_strength.clamp(0.0, 1.0);
        self.start_mode = self.start_mode.min(2);
        self.close_action = self.close_action.min(1);
        self.name = clean_name(&self.name);
        self.favorites.dedup_by(|a, b| a.address == b.address);
        self
    }

    /// Enregistre de façon atomique.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Code de langue choisi (`None` : celle du système).
    pub fn language_code(&self) -> Option<&str> {
        matches!(self.language.as_str(), "fr" | "en").then_some(self.language.as_str())
    }

    pub fn is_favorite(&self, address: &str) -> bool {
        self.favorites.iter().any(|f| f.address == address)
    }
}

/// Nom affichable : sans caractères de contrôle, 48 octets au plus.
pub fn clean_name(name: &str) -> String {
    let mut s: String = name.chars().filter(|c| !c.is_control()).collect();
    s = s.trim().to_string();
    while s.len() > crate::protocol::MAX_NAME {
        s.pop();
    }
    s
}

/// Nom de cet ordinateur, pour le nom par défaut.
pub fn host_name() -> String {
    let raw = if cfg!(windows) {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    } else {
        std::fs::read_to_string("/proc/sys/kernel/hostname")
            .or_else(|_| std::fs::read_to_string("/etc/hostname"))
            .unwrap_or_default()
    };
    let name = clean_name(&raw);
    if name.is_empty() {
        crate::APP_NAME.to_string()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_et_defauts() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sous/config.json");
        assert_eq!(Config::load(&p), Config::default());
        let mut c = Config {
            name: "Bureau".into(),
            volume: 0.5,
            ..Default::default()
        };
        c.favorites.push(Favorite {
            name: "Salon".into(),
            address: "192.168.1.2".into(),
        });
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p), c);
        assert!(c.is_favorite("192.168.1.2"));
    }

    #[test]
    fn valeurs_hors_limites_et_fichier_abime() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        std::fs::write(
            &p,
            r#"{"volume": 9, "noise_strength": -1, "name": "a\nb", "inconnu": 1}"#,
        )
        .unwrap();
        let c = Config::load(&p);
        assert_eq!(c.volume, 1.0);
        assert_eq!(c.noise_strength, 0.0);
        assert_eq!(c.name, "ab");
        assert!(c.noise, "valeur absente : défaut");
        std::fs::write(&p, "{pas du json").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        assert!(dir.path().join("config.json.illisible").exists());
    }

    #[test]
    fn nom_limite() {
        assert_eq!(clean_name(&"x".repeat(100)).len(), 48);
        assert!(!host_name().is_empty());
    }
}
