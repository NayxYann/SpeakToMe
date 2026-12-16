//! Mises à jour depuis les Releases GitHub.
//!
//! 1. [`check`] lit les releases du dépôt et choisit la plus récente qui
//!    dépasse la version installée ([`select_update`]).
//! 2. [`download`] récupère le fichier de la plateforme et vérifie sa somme
//!    SHA-256 dans `SHA256SUMS.txt`.
//! 3. [`apply`] installe : installeur silencieux sous Windows, remplacement
//!    de l'AppImage sous Linux. L'appelant quitte ensuite l'application.
//!
//! Les noms de fichiers sont fixés par la CI (`.github/workflows/release.yml`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// Dépôt GitHub qui publie les versions.
pub const REPO: &str = "NayxYann/SpeakToMe";
/// Nom du fichier des sommes de contrôle joint à chaque release.
pub const SUMS_FILE: &str = "SHA256SUMS.txt";
/// Seule adresse d'où SpeakToMe accepte de télécharger une mise à jour.
pub const DOWNLOAD_PREFIX: &str = "https://github.com/NayxYann/SpeakToMe/releases/download/";

/// Vrai si l'adresse est un fichier de release de ce dépôt (garde-fou contre
/// une réponse de l'API qui pointerait ailleurs).
pub fn is_trusted_url(url: &str) -> bool {
    url.starts_with(DOWNLOAD_PREFIX) && !url.contains("..")
}

/// Comment SpeakToMe est installé sur cette machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Platform {
    /// Installé avec l'installeur Windows.
    Windows,
    /// Lancé depuis une AppImage (chemin du fichier AppImage).
    AppImage(PathBuf),
    /// Autre (compilé à la main, paquet de distribution…) : pas d'installation automatique.
    Other,
}

impl Platform {
    pub fn detect() -> Self {
        if cfg!(windows) {
            return Platform::Windows;
        }
        match std::env::var_os("APPIMAGE") {
            Some(p) if !p.is_empty() => Platform::AppImage(PathBuf::from(p)),
            _ => Platform::Other,
        }
    }

    /// Nom du fichier de release pour cette plateforme et cette version.
    pub fn asset_name(&self, version: &Version) -> Option<String> {
        match self {
            Platform::Windows => Some(format!("SpeakToMe-{version}-windows-setup.exe")),
            Platform::AppImage(_) => Some(format!("SpeakToMe-{version}-x86_64.AppImage")),
            Platform::Other => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// Une mise à jour disponible.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateInfo {
    pub version: Version,
    pub notes: String,
    pub page_url: String,
    /// Fichier à télécharger pour cette plateforme (absent : ouvrir la page).
    pub asset: Option<Asset>,
    pub sums_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.trim_start_matches('v')).ok()
}

/// Choisit la release la plus récente, strictement plus récente que `current`.
///
/// Les versions préliminaires (`-alpha`, `-beta`) ne sont proposées que si
/// `include_prerelease` est vrai ; les brouillons jamais.
pub fn select_update(
    current: &Version,
    releases: &[GhRelease],
    platform: &Platform,
    include_prerelease: bool,
) -> Option<UpdateInfo> {
    let best = releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| parse_tag(&r.tag_name).map(|v| (v, r)))
        .filter(|(v, r)| include_prerelease || (!r.prerelease && v.pre.is_empty()))
        .filter(|(v, _)| v > current)
        .max_by(|a, b| a.0.cmp(&b.0))?;
    let (version, release) = best;
    let asset = platform.asset_name(&version).and_then(|wanted| {
        release
            .assets
            .iter()
            .find(|a| a.name == wanted && is_trusted_url(&a.browser_download_url))
            .map(|a| Asset {
                name: a.name.clone(),
                url: a.browser_download_url.clone(),
                size: a.size,
            })
    });
    let sums_url = release
        .assets
        .iter()
        .find(|a| a.name == SUMS_FILE && is_trusted_url(&a.browser_download_url))
        .map(|a| a.browser_download_url.clone());
    Some(UpdateInfo {
        notes: release.body.clone().unwrap_or_default().trim().to_string(),
        page_url: release.html_url.clone(),
        version,
        asset,
        sums_url,
    })
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_resolve(Some(Duration::from_secs(15)))
        .user_agent(concat!("SpeakToMe/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Interroge GitHub. Renvoie `None` si SpeakToMe est à jour.
///
/// `prerelease` : proposer aussi les versions préliminaires ; `None` = seulement
/// si la version installée en est une.
pub fn check(
    current: &str,
    platform: &Platform,
    prerelease: Option<bool>,
) -> Result<Option<UpdateInfo>> {
    let current = Version::parse(current)?;
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=20");
    // Délai total borné : la vérification ne reste jamais bloquée (bouton ⟳).
    let checker: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(concat!("SpeakToMe/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut resp = checker
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()?;
    let releases: Vec<GhRelease> = resp
        .body_mut()
        .read_json()
        .map_err(|e| Error::Http(e.to_string()))?;
    // Une version préliminaire installée reçoit aussi les préliminaires suivantes.
    let include_pre = prerelease.unwrap_or(!current.pre.is_empty());
    Ok(select_update(&current, &releases, platform, include_pre))
}

/// Lit un fichier `SHA256SUMS.txt` (format de `sha256sum`).
pub fn parse_sums(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let name = parts.next()?.trim_start_matches('*');
            (hash.len() == 64).then(|| (name.to_string(), hash.to_ascii_lowercase()))
        })
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 d'un fichier, en hexadécimal.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(to_hex(&h.finalize()))
}

/// Télécharge le fichier de la mise à jour dans `dir` et vérifie sa somme.
/// `progress(reçus, total)` est appelé régulièrement.
pub fn download(
    info: &UpdateInfo,
    dir: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let asset = info.asset.as_ref().ok_or(Error::NoAsset)?;
    let sums_url = info
        .sums_url
        .as_ref()
        .ok_or_else(|| Error::NoChecksum(asset.name.clone()))?;
    if !is_trusted_url(&asset.url) || !is_trusted_url(sums_url) {
        return Err(Error::Http(format!(
            "adresse de téléchargement refusée : {}",
            asset.url
        )));
    }
    let agent = agent();

    let mut sums_resp = agent.get(sums_url).call()?;
    let sums_text = sums_resp
        .body_mut()
        .read_to_string()
        .map_err(|e| Error::Http(e.to_string()))?;
    let expected = parse_sums(&sums_text)
        .remove(&asset.name)
        .ok_or_else(|| Error::NoChecksum(asset.name.clone()))?;

    std::fs::create_dir_all(dir)?;
    let target = dir.join(&asset.name);
    let partial = dir.join(format!("{}.part", asset.name));
    {
        let resp = agent.get(&asset.url).call()?;
        let total = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(asset.size);
        // Garde-fou : une mise à jour ne dépasse jamais 500 Mo.
        let mut reader = resp
            .into_body()
            .into_with_config()
            .limit(500 * 1024 * 1024)
            .reader();
        let mut out = std::fs::File::create(&partial)?;
        let mut buf = [0u8; 64 * 1024];
        let mut got = 0u64;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            got += n as u64;
            progress(got, total);
        }
        out.flush()?;
    }
    let actual = sha256_file(&partial)?;
    if actual != expected {
        let _ = std::fs::remove_file(&partial);
        return Err(Error::Checksum {
            file: asset.name.clone(),
            expected,
            actual,
        });
    }
    std::fs::rename(&partial, &target)?;
    Ok(target)
}

/// Installe le fichier téléchargé. Après `Ok`, l'application doit se fermer :
/// l'installeur (Windows) ou la nouvelle AppImage (Linux) prend le relais.
pub fn apply(downloaded: &Path, platform: &Platform) -> Result<()> {
    match platform {
        Platform::Windows => {
            // L'installeur Inno Setup ferme SpeakToMe s'il le faut, installe,
            // puis relance l'application (entrée [Run] sans « skipifsilent »).
            Command::new(downloaded)
                .args([
                    "/SILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/CLOSEAPPLICATIONS",
                ])
                .spawn()?;
            Ok(())
        }
        Platform::AppImage(current) => {
            let dir = current
                .parent()
                .ok_or_else(|| Error::MissingPath(current.clone()))?;
            let staged = dir.join(".speaktome-update.AppImage");
            std::fs::copy(downloaded, &staged)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
            }
            // Remplacement atomique dans le même dossier.
            std::fs::rename(&staged, current)?;
            let _ = std::fs::remove_file(downloaded);
            Command::new(current).spawn()?;
            Ok(())
        }
        Platform::Other => Err(Error::NoAsset),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(tag: &str, pre: bool, assets: &[&str]) -> GhRelease {
        GhRelease {
            tag_name: tag.into(),
            name: None,
            body: Some(format!("notes {tag}")),
            prerelease: pre,
            draft: false,
            html_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
            assets: assets
                .iter()
                .map(|n| GhAsset {
                    name: n.to_string(),
                    browser_download_url: format!("{DOWNLOAD_PREFIX}{tag}/{n}"),
                    size: 10,
                })
                .collect(),
        }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn choisit_la_plus_recente_stable() {
        let releases = [
            rel(
                "v0.2.0",
                false,
                &["SpeakToMe-0.2.0-windows-setup.exe", SUMS_FILE],
            ),
            rel("v0.3.0-beta.1", true, &[]),
            rel("v0.1.5", false, &[]),
        ];
        let u = select_update(&v("0.1.0"), &releases, &Platform::Windows, false).unwrap();
        assert_eq!(u.version, v("0.2.0"));
        assert_eq!(u.asset.unwrap().name, "SpeakToMe-0.2.0-windows-setup.exe");
        assert_eq!(
            u.sums_url.unwrap(),
            format!("{DOWNLOAD_PREFIX}v0.2.0/SHA256SUMS.txt")
        );
        assert_eq!(u.notes, "notes v0.2.0");
    }

    #[test]
    fn preliminaires_seulement_si_demandees() {
        let releases = [
            rel("v0.1.0-alpha.2", true, &[]),
            rel("v0.1.0-alpha.1", true, &[]),
        ];
        assert!(select_update(&v("0.1.0-alpha.1"), &releases, &Platform::Other, false).is_none());
        let u = select_update(&v("0.1.0-alpha.1"), &releases, &Platform::Other, true).unwrap();
        assert_eq!(u.version, v("0.1.0-alpha.2"));
        assert!(u.asset.is_none());
    }

    #[test]
    fn a_jour_et_brouillons() {
        let mut draft = rel("v9.0.0", false, &[]);
        draft.draft = true;
        let releases = [
            draft,
            rel("v0.1.0", false, &[]),
            rel("pas-une-version", false, &[]),
        ];
        assert!(select_update(&v("0.1.0"), &releases, &Platform::Windows, true).is_none());
    }

    #[test]
    fn version_stable_apres_preliminaire() {
        let releases = [rel("v0.1.0", false, &[])];
        let u = select_update(&v("0.1.0-alpha.3"), &releases, &Platform::Other, true).unwrap();
        assert_eq!(u.version, v("0.1.0"));
    }

    #[test]
    fn adresses_de_confiance_seulement() {
        let mut r = rel(
            "v0.2.0",
            false,
            &["SpeakToMe-0.2.0-windows-setup.exe", SUMS_FILE],
        );
        r.assets[0].browser_download_url =
            "https://exemple.com/SpeakToMe-0.2.0-windows-setup.exe".into();
        let u = select_update(&v("0.1.0"), &[r], &Platform::Windows, false).unwrap();
        assert!(
            u.asset.is_none(),
            "un fichier hors du dépôt ne doit jamais être proposé"
        );
        assert!(!is_trusted_url(
            "https://github.com/NayxYann/SpeakToMe/releases/download/../../autre"
        ));
        assert!(is_trusted_url(
            "https://github.com/NayxYann/SpeakToMe/releases/download/v1.0.0/SHA256SUMS.txt"
        ));
    }

    #[test]
    fn asset_appimage() {
        let p = Platform::AppImage("/home/moi/SpeakToMe.AppImage".into());
        assert_eq!(
            p.asset_name(&v("1.2.3")).unwrap(),
            "SpeakToMe-1.2.3-x86_64.AppImage"
        );
    }

    #[test]
    fn lecture_des_sommes() {
        let text = format!(
            "{}  SpeakToMe-0.2.0-windows-setup.exe\n{} *SpeakToMe-0.2.0-x86_64.AppImage\nligne invalide\n",
            "a".repeat(64),
            "B".repeat(64)
        );
        let sums = parse_sums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(sums["SpeakToMe-0.2.0-x86_64.AppImage"], "b".repeat(64));
    }

    #[test]
    fn somme_d_un_fichier() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha256_file(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
