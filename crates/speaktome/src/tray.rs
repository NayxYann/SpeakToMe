//! Icône dans la zone de notification (même menu sous Windows et Linux).
//!
//! - Linux : protocole StatusNotifierItem (KDE, XFCE, Cinnamon… ; GNOME avec
//!   l'extension AppIndicator). Sans hôte compatible, pas d'icône : la
//!   fenêtre ne se cache alors jamais.
//! - Windows : icône native.
//!
//! Clic : afficher ou cacher la fenêtre. Clic droit : appeler un ordinateur
//! présent, couper le micro, raccrocher, quitter.

/// Action demandée depuis l'icône.
#[derive(Clone, Debug, PartialEq)]
pub enum TrayEvent {
    Toggle,
    Show,
    /// Appeler l'adresse indiquée.
    Call(String),
    Mute,
    Hangup,
    Quit,
}

/// Contenu du menu : textes déjà traduits.
#[derive(Clone, Debug, Default)]
pub struct MenuSpec {
    pub show: String,
    /// Ligne d'état (« en appel avec Salon »), grisée.
    pub status: String,
    /// Ordinateurs à appeler : (adresse, libellé). Vide pendant un appel.
    pub peers: Vec<(String, String)>,
    pub mute: String,
    pub hangup: Option<String>,
    pub quit: String,
}

type Sender = std::sync::Arc<dyn Fn(TrayEvent) + Send + Sync>;

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use ksni::blocking::TrayMethods;
    use ksni::menu::{MenuItem, StandardItem};

    struct StmTray {
        spec: MenuSpec,
        send: Sender,
    }

    fn item(label: &str, f: impl Fn(&mut StmTray) + Send + 'static) -> MenuItem<StmTray> {
        StandardItem {
            // « _ » sert de raccourci clavier dans ce protocole.
            label: label.replace('_', "__"),
            activate: Box::new(f),
            ..Default::default()
        }
        .into()
    }

    impl ksni::Tray for StmTray {
        fn id(&self) -> String {
            "speaktome".into()
        }
        fn title(&self) -> String {
            "SpeakToMe".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            // RGBA → ARGB (ordre réseau).
            let icon = |rgba: &[u8], size: i32| {
                let (pixels, _) = rgba.as_chunks::<4>();
                let data = pixels
                    .iter()
                    .flat_map(|&[r, g, b, a]| [a, r, g, b])
                    .collect();
                ksni::Icon {
                    width: size,
                    height: size,
                    data,
                }
            };
            vec![
                icon(include_bytes!("../../../assets/icons/tray-32.rgba"), 32),
                icon(include_bytes!("../../../assets/icons/tray-64.rgba"), 64),
            ]
        }
        fn activate(&mut self, _x: i32, _y: i32) {
            (self.send)(TrayEvent::Toggle);
        }
        fn menu(&self) -> Vec<MenuItem<Self>> {
            let mut items = vec![item(&self.spec.show, |t| (t.send)(TrayEvent::Show))];
            items.push(MenuItem::Separator);
            items.push(
                StandardItem {
                    label: self.spec.status.replace('_', "__"),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
            for (address, label) in &self.spec.peers {
                let address = address.clone();
                items.push(item(label, move |t| {
                    (t.send)(TrayEvent::Call(address.clone()))
                }));
            }
            if let Some(h) = &self.spec.hangup {
                items.push(item(h, |t| (t.send)(TrayEvent::Hangup)));
            }
            items.push(item(&self.spec.mute, |t| (t.send)(TrayEvent::Mute)));
            items.push(MenuItem::Separator);
            items.push(item(&self.spec.quit, |t| (t.send)(TrayEvent::Quit)));
            items
        }
    }

    pub struct Handle(ksni::blocking::Handle<StmTray>);

    pub fn start(spec: MenuSpec, send: Sender) -> Option<Handle> {
        match (StmTray { spec, send }).spawn() {
            Ok(h) => Some(Handle(h)),
            Err(e) => {
                log::info!("zone de notification indisponible : {e}");
                None
            }
        }
    }

    impl Handle {
        pub fn set_menu(&self, spec: MenuSpec) {
            self.0.update(|t| t.spec = spec);
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Handle(TrayIcon);

    fn build_menu(spec: &MenuSpec) -> Menu {
        let menu = Menu::new();
        let _ = menu.append(&MenuItem::with_id("show", &spec.show, true, None));
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&MenuItem::new(spec.status.replace('&', "&&"), false, None));
        for (address, label) in &spec.peers {
            let _ = menu.append(&MenuItem::with_id(
                format!("call:{address}"),
                label.replace('&', "&&"),
                true,
                None,
            ));
        }
        if let Some(h) = &spec.hangup {
            let _ = menu.append(&MenuItem::with_id("hangup", h, true, None));
        }
        let _ = menu.append(&MenuItem::with_id("mute", &spec.mute, true, None));
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&MenuItem::with_id("quit", &spec.quit, true, None));
        menu
    }

    /// À appeler depuis le fil de l'interface, boucle d'événements démarrée.
    pub fn start(spec: MenuSpec, send: Sender) -> Option<Handle> {
        let rgba = include_bytes!("../../../assets/icons/tray-32.rgba").to_vec();
        let icon = tray_icon::Icon::from_rgba(rgba, 32, 32).ok()?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("SpeakToMe")
            .with_icon(icon)
            .with_menu(Box::new(build_menu(&spec)))
            .with_menu_on_left_click(false)
            .build();
        let tray = match tray {
            Ok(t) => t,
            Err(e) => {
                log::info!("zone de notification indisponible : {e}");
                return None;
            }
        };
        {
            let send = send.clone();
            TrayIconEvent::set_event_handler(Some(move |e| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = e
                {
                    send(TrayEvent::Toggle);
                }
            }));
        }
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let id = e.id().0.as_str();
            match id {
                "show" => send(TrayEvent::Show),
                "mute" => send(TrayEvent::Mute),
                "hangup" => send(TrayEvent::Hangup),
                "quit" => send(TrayEvent::Quit),
                _ => {
                    if let Some(a) = id.strip_prefix("call:") {
                        send(TrayEvent::Call(a.to_string()));
                    }
                }
            }
        })));
        Some(Handle(tray))
    }

    impl Handle {
        pub fn set_menu(&self, spec: MenuSpec) {
            self.0.set_menu(Some(Box::new(build_menu(&spec))));
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::*;
    pub struct Handle;
    pub fn start(_: MenuSpec, _: Sender) -> Option<Handle> {
        None
    }
    impl Handle {
        pub fn set_menu(&self, _: MenuSpec) {}
    }
}

pub use imp::Handle;

/// Crée l'icône ; `None` si le système n'a pas de zone de notification utilisable.
pub fn start(spec: MenuSpec, send: impl Fn(TrayEvent) + Send + Sync + 'static) -> Option<Handle> {
    imp::start(spec, std::sync::Arc::new(send))
}
