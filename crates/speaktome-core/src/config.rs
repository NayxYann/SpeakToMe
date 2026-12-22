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

/// Apparence choisie pour un ordinateur (clic droit → personnaliser).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub address: String,
    /// Nom affiché à la place du nom annoncé (vide : celui annoncé).
    pub name: String,
    /// Indice dans les icônes proposées (0 : écran).
    pub icon: u8,
    /// Couleur « #rrggbb » (vide : couleur neutre).
    pub color: String,
}

/// Nombre d'icônes proposées pour un ordinateur.
pub const MACHINE_ICONS: u8 = 12;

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
    /// Intensité du débruitage, 0 à 1 (« équilibré » par défaut).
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
    /// Indice de la couleur d'accent proposée ; `ACCENT_CUSTOM` : couleur libre.
    pub accent: u8,
    /// Couleur libre « #rrggbb » (quand `accent == ACCENT_CUSTOM`).
    pub accent_custom: Option<String>,
    /// Thème : 0 comme le système, 1 clair, 2 sombre.
    pub theme: u8,
    pub reduce_motion: bool,
    /// Barre de gauche réduite.
    pub sidebar_compact: bool,
    /// Noms, icônes et couleurs choisis pour les ordinateurs.
    pub looks: Vec<Look>,
    /// Taille de fenêtre retenue.
    pub window: Option<(f32, f32)>,
}

/// Débruitage « équilibré » (65 %), le préréglage du milieu.
pub const NOISE_DEFAULT: f32 = 0.65;
/// Ancienne valeur par défaut (jusqu'à 0.3.3) : jamais choisie par un
/// préréglage, elle est remplacée par « équilibré » au chargement.
const NOISE_OLD_DEFAULT: f32 = 0.8;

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
            noise_strength: NOISE_DEFAULT,
            favorites: Vec::new(),
            autoconnect: false,
            start_mode: 0,
            close_action: 1,
            language: "auto".into(),
            update_check: true,
            update_prerelease: None,
            accent: 0,
            accent_custom: None,
            theme: 0,
            reduce_motion: false,
            sidebar_compact: false,
            looks: Vec::new(),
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
            Ok(mut c) => {
                if c.noise_strength == NOISE_OLD_DEFAULT {
                    c.noise_strength = NOISE_DEFAULT;
                }
                c.sanitized()
            }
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
            self.noise_strength = NOISE_DEFAULT;
        }
        self.noise_strength = self.noise_strength.clamp(0.0, 1.0);
        self.start_mode = self.start_mode.min(2);
        self.close_action = self.close_action.min(1);
        self.theme = self.theme.min(2);
        self.accent_custom = self.accent_custom.take().filter(|h| parse_hex(h).is_some());
        if self.accent > ACCENT_CUSTOM
            || (self.accent == ACCENT_CUSTOM && self.accent_custom.is_none())
        {
            self.accent = 0;
        }
        self.name = clean_name(&self.name);
        self.favorites.dedup_by(|a, b| a.address == b.address);
        for l in &mut self.looks {
            l.name = clean_name(&l.name);
            if l.icon >= MACHINE_ICONS {
                l.icon = 0;
            }
            if parse_hex(&l.color).is_none() {
                l.color.clear();
            }
        }
        self.looks.retain(|l| !l.address.is_empty());
        self.looks.dedup_by(|a, b| a.address == b.address);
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

    pub fn look(&self, address: &str) -> Option<&Look> {
        self.looks.iter().find(|l| l.address == address)
    }

    /// Enregistre l'apparence d'un ordinateur ; une apparence par défaut
    /// (aucun choix) n'est pas gardée.
    pub fn set_look(&mut self, look: Look) {
        self.looks.retain(|l| l.address != look.address);
        if !look.name.is_empty() || look.icon != 0 || !look.color.is_empty() {
            self.looks.push(look);
        }
    }
}

/// Couleurs d'accent proposées (les mêmes que LaunchMe).
pub const ACCENTS: [&str; 6] = [
    "#a78bfa", "#60a5fa", "#4ade80", "#fbbf24", "#f472b6", "#f87171",
];
/// Indice d'accent qui désigne la couleur libre.
pub const ACCENT_CUSTOM: u8 = ACCENTS.len() as u8;

/// Lit « #rrggbb » : (rouge, vert, bleu).
pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

impl Config {
    /// Couleur d'accent affichée (proposée ou libre), en « #rrggbb ».
    pub fn accent_hex(&self) -> &str {
        ACCENTS
            .get(usize::from(self.accent))
            .copied()
            .or(self.accent_custom.as_deref())
            .unwrap_or(ACCENTS[0])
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
    fn debruitage_equilibre_par_defaut_et_ancien_80_remplace() {
        assert_eq!(Config::default().noise_strength, 0.65);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        std::fs::write(&p, r#"{"noise_strength":0.8}"#).unwrap();
        assert_eq!(Config::load(&p).noise_strength, 0.65);
        std::fs::write(&p, r#"{"noise_strength":0.9}"#).unwrap();
        assert_eq!(Config::load(&p).noise_strength, 0.9, "choix gardé");
    }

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
    fn couleur_libre_et_theme() {
        let c = Config {
            accent: ACCENT_CUSTOM,
            accent_custom: Some("#12AbEf".into()),
            theme: 9,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(c.accent_hex(), "#12AbEf");
        assert_eq!(c.theme, 2);
        assert_eq!(parse_hex("#12abef"), Some((0x12, 0xab, 0xef)));
        assert_eq!(parse_hex("12abeg"), None);
        // Couleur libre illisible : retour à la première couleur proposée.
        let bad = Config {
            accent: ACCENT_CUSTOM,
            accent_custom: Some("rouge".into()),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(bad.accent, 0);
        assert_eq!(bad.accent_hex(), ACCENTS[0]);
    }

    #[test]
    fn nom_limite() {
        assert_eq!(clean_name(&"x".repeat(100)).len(), 48);
        assert!(!host_name().is_empty());
    }
}
