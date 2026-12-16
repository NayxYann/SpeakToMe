//! Liaison entre le système de mise à jour du cœur et le bandeau de l'interface.
//!
//! La vérification et le téléchargement se font dans un thread ; les retours
//! vers l'interface passent par `slint::invoke_from_event_loop`.

use std::sync::Mutex;

use slint::{ComponentHandle, Weak};
use speaktome_core::update::{self, Platform, UpdateInfo};
use speaktome_core::{VERSION, paths};

use crate::{AppWindow, UpdateView, tr};

/// Dernière mise à jour trouvée.
static FOUND: Mutex<Option<UpdateInfo>> = Mutex::new(None);

/// Branche les actions du bandeau.
pub fn install(ui: &AppWindow) {
    {
        let ui_weak = ui.as_weak();
        ui.on_dismiss_update(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_update(UpdateView::default());
            }
        });
    }
    ui.on_show_update_notes(move || {
        if let Some(info) = FOUND.lock().unwrap().as_ref() {
            let _ = open::that(&info.page_url);
        }
    });
    {
        let ui_weak = ui.as_weak();
        ui.on_install_update(move || {
            let Some(info) = FOUND.lock().unwrap().clone() else {
                return;
            };
            if info.asset.is_none() {
                // Pas d'installation automatique possible ici : on ouvre la page.
                let _ = open::that(&info.page_url);
                return;
            }
            start_install(ui_weak.clone(), info, Platform::detect());
        });
    }
}

/// Vérification automatique au démarrage (désactivable pour les tests).
pub fn check_at_startup(ui: &AppWindow, prerelease: Option<bool>) {
    if std::env::var_os("SPEAKTOME_NO_UPDATE_CHECK").is_some() {
        return;
    }
    check(ui, prerelease);
}

/// Interroge GitHub en arrière-plan ; le résultat va au bandeau et à la
/// ligne « version » des paramètres.
pub fn check(ui: &AppWindow, prerelease: Option<bool>) {
    // En développement, `SPEAKTOME_PRETEND_VERSION=0.0.1` simule une ancienne version
    // pour voir le bandeau. Ignoré dans les versions publiées.
    let current = if cfg!(debug_assertions) {
        std::env::var("SPEAKTOME_PRETEND_VERSION").unwrap_or_else(|_| VERSION.to_string())
    } else {
        VERSION.to_string()
    };
    crate::set_update_status(tr("recherche des mises à jour…"));
    let ui_weak = ui.as_weak();
    let platform = Platform::detect();
    std::thread::spawn(move || {
        let status = match update::check(&current, &platform, prerelease) {
            Ok(Some(info)) => {
                log::info!("mise à jour disponible : {}", info.version);
                let version = info.version.to_string();
                *FOUND.lock().unwrap() = Some(info);
                set_view(
                    &ui_weak,
                    UpdateView {
                        available: true,
                        version: version.clone().into(),
                        progress: -1.0,
                        ..Default::default()
                    },
                );
                format!("{} {version}", tr("disponible :"))
            }
            Ok(None) => {
                log::info!("SpeakToMe est à jour ({current})");
                tr("SpeakToMe est à jour.").to_string()
            }
            Err(e) => {
                log::warn!("vérification des mises à jour impossible : {e}");
                format!("{} ({e})", tr("vérification impossible"))
            }
        };
        let _ = slint::invoke_from_event_loop(move || crate::set_update_status(status));
    });
}

fn start_install(ui_weak: Weak<AppWindow>, info: UpdateInfo, platform: Platform) {
    let version = info.version.to_string();
    set_view(
        &ui_weak,
        UpdateView {
            available: true,
            version: version.clone().into(),
            progress: 0.0,
            status: slint::format!("{} {version}…", tr("téléchargement de SpeakToMe")),
            busy: true,
            ..Default::default()
        },
    );
    std::thread::spawn(move || {
        let progress_ui = ui_weak.clone();
        let v = version.clone();
        let mut last = 0.0f32;
        let result = update::download(&info, &paths::downloads_dir(), move |got, total| {
            let p = if total > 0 {
                got as f32 / total as f32
            } else {
                0.0
            };
            if p - last >= 0.01 || p >= 1.0 {
                last = p;
                set_view(
                    &progress_ui,
                    UpdateView {
                        available: true,
                        version: v.clone().into(),
                        progress: p,
                        status: slint::format!(
                            "{} {v}… {}%",
                            tr("téléchargement de SpeakToMe"),
                            (p * 100.0) as u32
                        ),
                        busy: true,
                        ..Default::default()
                    },
                );
            }
        })
        .and_then(|file| update::apply(&file, &platform));

        match result {
            Ok(()) => {
                log::info!("mise à jour {version} lancée, fermeture");
                let _ = slint::invoke_from_event_loop(|| {
                    let _ = slint::quit_event_loop();
                });
            }
            Err(e) => {
                log::error!("mise à jour impossible : {e}");
                set_view(
                    &ui_weak,
                    UpdateView {
                        available: true,
                        version: version.clone().into(),
                        progress: -1.0,
                        status: slint::format!("{} : {e}", tr("échec de la mise à jour")),
                        busy: false,
                        ..Default::default()
                    },
                );
            }
        }
    });
}

fn set_view(ui_weak: &Weak<AppWindow>, view: UpdateView) {
    let ui_weak = ui_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.set_update(view);
        }
    });
}
