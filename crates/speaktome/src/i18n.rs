//! Textes affichés depuis le code Rust (barre d'état, menu de notification).
//! Les textes des fichiers `.slint` passent par `@tr()` et `speaktome.po`.
//! Un test vérifie que chaque `tr("…")` du code a sa traduction anglaise.

use std::sync::atomic::{AtomicBool, Ordering};

/// (français, anglais)
const EN: &[(&str, &str)] = &[
    (
        "Adresse IPv4 du réseau local attendue (ex. 192.168.1.20).",
        "Local network IPv4 address expected (e.g. 192.168.1.20).",
    ),
    ("SpeakToMe est à jour.", "SpeakToMe is up to date."),
    ("afficher SpeakToMe", "show SpeakToMe"),
    ("audio impossible", "audio unavailable"),
    ("connecté, en attente de", "connected, waiting for"),
    ("connexion perdue avec", "connection lost with"),
    ("disponible :", "available:"),
    ("déconnecté", "disconnected"),
    ("en attente de", "waiting for"),
    ("en attente de son retour", "waiting for it to come back"),
    ("en conversation avec", "talking with"),
    ("mode démonstration", "demo mode"),
    ("non connecté", "not connected"),
    ("par défaut du système", "system default"),
    (
        "port UDP 39482 occupé : un autre programme l’utilise, connexion impossible",
        "UDP port 39482 busy: another program uses it, cannot connect",
    ),
    ("quitter SpeakToMe", "quit SpeakToMe"),
    ("recherche des mises à jour…", "checking for updates…"),
    ("rejoindre", "join"),
    ("réglage impossible", "setting failed"),
    ("se connecter à", "connect to"),
    ("se déconnecter", "disconnect"),
    (
        "s’est déconnecté · en attente de son retour",
        "disconnected · waiting for it to come back",
    ),
    ("téléchargement de SpeakToMe", "downloading SpeakToMe"),
    (
        "veut te parler : clique sur « rejoindre »",
        "wants to talk: click « join »",
    ),
    ("vérification impossible", "check failed"),
    ("échec de la mise à jour", "update failed"),
    (
        "prêt · en écoute sur le réseau local",
        "ready · listening on the local network",
    ),
    ("micro coupé", "microphone muted"),
    ("micro rétabli", "microphone on"),
    ("couper le micro", "mute the microphone"),
    ("rétablir le micro", "unmute the microphone"),
    (
        "mode démonstration : rien n’est désinstallé",
        "demo mode: nothing is uninstalled",
    ),
    ("désinstallation impossible", "uninstall failed"),
];

static ENGLISH: AtomicBool = AtomicBool::new(false);

fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// L'interface est-elle en français ?
pub fn is_french() -> bool {
    !english()
}

/// Langue du système : français ?
pub fn system_is_french() -> bool {
    sys_locale::get_locale()
        .unwrap_or_default()
        .to_lowercase()
        .starts_with("fr")
}

/// Choisit la langue (`None` : celle du système) pour le code Rust et l'interface.
/// À appeler une fois la fenêtre créée (traductions embarquées de Slint).
pub fn apply_language(code: Option<&str>) {
    let english = match code {
        Some(c) => c == "en",
        None => !system_is_french(),
    };
    ENGLISH.store(english, Ordering::Relaxed);
    // Le français est la langue d'origine des textes : chaîne vide.
    if let Err(e) = slint::select_bundled_translation(if english { "en" } else { "" }) {
        log::warn!("traduction indisponible : {e}");
    }
}

/// Traduit un texte du code Rust selon la langue choisie.
pub fn tr(text: &str) -> String {
    if english()
        && let Some((_, en)) = EN.iter().find(|(fr, _)| *fr == text)
    {
        return (*en).to_string();
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::EN;

    #[test]
    fn chaque_texte_du_code_est_traduit() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|n| n == "i18n.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // `tr("…")`, et les deux textes de `tr(if … { "…" } else { "…" })`.
            let mut rest = text.as_str();
            while let Some(i) = rest.find("tr(") {
                let before = rest[..i].chars().last();
                rest = &rest[i + 3..];
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '@') {
                    continue;
                }
                // Textes entre guillemets jusqu'à la parenthèse fermante de l'appel.
                let (mut depth, mut in_str, mut current) = (1, false, String::new());
                for c in rest.chars() {
                    match (in_str, c) {
                        (true, '"') => {
                            in_str = false;
                            if !EN.iter().any(|(fr, _)| *fr == current) {
                                missing.push(format!("{}: {current}", path.display()));
                            }
                            current.clear();
                        }
                        (true, c) => current.push(c),
                        (false, '"') => in_str = true,
                        (false, '(') => depth += 1,
                        (false, ')') => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        assert!(missing.is_empty(), "textes sans traduction : {missing:#?}");
    }
}
