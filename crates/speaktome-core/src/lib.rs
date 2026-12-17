//! Cœur de SpeakToMe : tout ce qui ne dépend ni de l'interface ni des
//! périphériques audio. Tout ce qui peut être testé l'est ici.
//!
//! - [`protocol`] : format des paquets UDP (annonce, appel, voix chiffrée).
//! - [`crypto`] : échange de clés X25519, chiffrement ChaCha20-Poly1305, code
//!   de vérification, protection contre le rejeu.
//! - [`jitter`] : tampon de lecture (pertes, désordre, rattrapage du retard).
//! - [`dsp`] : choix du canal du micro (correction de l'écho stéréo),
//!   rééchantillonnage, débruitage RNNoise aligné, niveau.
//! - [`discovery`] : ordinateurs SpeakToMe vus sur le réseau local.
//! - [`autoconnect`] : connexion automatique aux favoris au démarrage.
//! - [`config`] : réglages (fichier JSON), favoris.
//! - [`update`] : mises à jour depuis les Releases GitHub.
//! - [`pacing`] : cadence d'envoi des trames (temps réel, sans rafale).
//! - [`paths`] : emplacements des données.

pub mod autoconnect;
pub mod config;
pub mod crypto;
pub mod discovery;
pub mod dsp;
pub mod error;
pub mod jitter;
pub mod pacing;
pub mod paths;
pub mod protocol;
pub mod update;

pub use error::{Error, Result};

/// Version de SpeakToMe, telle que déclarée dans le `Cargo.toml` du workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Nom de l'application.
pub const APP_NAME: &str = "SpeakToMe";

/// Port UDP des annonces sur le réseau local.
pub const DISCOVERY_PORT: u16 = 39481;
/// Port UDP des appels (signalisation et voix).
pub const VOICE_PORT: u16 = 39482;
/// Fréquence du transport et de RNNoise.
pub const SAMPLE_RATE: u32 = 48_000;
/// Échantillons par paquet : 10 ms à 48 kHz (taille de trame de RNNoise).
pub const FRAME: usize = 480;

/// Une trame de voix mono, 16 bits.
pub type Frame = [i16; FRAME];
