// SpeakToMe — intercom vocal entre deux ordinateurs du réseau local.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod i18n;
mod logger;
mod net;
mod system;
mod tray;
mod uninstall;
mod updater;

use std::cell::RefCell;
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use slint::{Color, ModelRc, SharedString, VecModel};
use speaktome_core::autoconnect::AutoConnect;
use speaktome_core::config::{self, Config, Favorite};
use speaktome_core::discovery::{Peer, parse_lan_address};
use speaktome_core::{VERSION, paths};

use engine::{Controls, DeviceInfo};
use net::{CallView, Command, Event, Invite, Notice, Phase, Service, Shared};

pub use i18n::tr;

slint::include_modules!();

fn hex_color(hex: &str) -> Option<Color> {
    config::parse_hex(hex).map(|(r, g, b)| Color::from_rgb_u8(r, g, b))
}

fn color_hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

/// État partagé côté interface.
pub struct App {
    config: Config,
    demo: bool,
    shared: Arc<Shared>,
    service: Option<Service>,
    peers: Vec<Peer>,
    invites: Vec<Invite>,
    call: CallView,
    inputs: Vec<DeviceInfo>,
    outputs: Vec<DeviceInfo>,
    autoconnect: AutoConnect,
    /// Résultat de la dernière recherche de mise à jour (paramètres).
    update_status: String,
    /// Vérification lancée à la main (bouton ⟳) : résultat dans la barre d'état.
    manual_update_check: bool,
}

impl App {
    fn send(&self, cmd: Command) {
        if let Some(s) = &self.service {
            s.send(cmd);
        }
    }

    /// Nom annoncé : celui choisi, sinon le nom de l'ordinateur.
    fn network_name(&self) -> String {
        if self.config.name.trim().is_empty() {
            config::host_name()
        } else {
            self.config.name.clone()
        }
    }

    /// Nom affiché : celui choisi (clic droit), sinon le nom connu.
    fn name_of(&self, address: &str) -> String {
        match self.config.look(address) {
            Some(l) if !l.name.is_empty() => l.name.clone(),
            _ => self.known_name(address),
        }
    }

    /// Nom connu pour une adresse : annonce, favori, sinon l'adresse.
    fn known_name(&self, address: &str) -> String {
        self.invites
            .iter()
            .find(|i| i.address.to_string() == address)
            .map(|i| i.name.clone())
            .or_else(|| {
                self.peers
                    .iter()
                    .find(|p| p.address.to_string() == address)
                    .map(|p| p.name.clone())
            })
            .or_else(|| {
                self.config
                    .favorites
                    .iter()
                    .find(|f| f.address == address)
                    .map(|f| f.name.clone())
            })
            .unwrap_or_else(|| address.to_string())
    }

    fn peer_view(&self, address: &str) -> PeerView {
        let peer = self.peers.iter().find(|p| p.address.to_string() == address);
        let look = self.config.look(address).cloned().unwrap_or_default();
        let tint = config::parse_hex(&look.color);
        PeerView {
            name: self.name_of(address).into(),
            custom_name: look.name.into(),
            known_name: self.known_name(address).into(),
            icon: i32::from(look.icon),
            has_tint: tint.is_some(),
            tint: tint.map_or(Color::from_rgb_u8(0, 0, 0), |(r, g, b)| {
                Color::from_rgb_u8(r, g, b)
            }),
            color_index: config::ACCENTS
                .iter()
                .position(|a| a.eq_ignore_ascii_case(&look.color))
                .map_or(-1, |i| i as i32),
            address: address.into(),
            present: peer.is_some(),
            busy: peer.is_some_and(|p| p.busy),
            favorite: self.config.is_favorite(address),
            invite: self
                .invites
                .iter()
                .any(|i| i.address.to_string() == address),
        }
    }
}

type Shared2 = (Rc<RefCell<App>>, slint::Weak<AppWindow>);

thread_local! {
    static APP: RefCell<Option<Shared2>> = const { RefCell::new(None) };
    /// Icône de la zone de notification (absente si le système n'en a pas).
    static TRAY: RefCell<Option<tray::Handle>> = const { RefCell::new(None) };
    /// Enregistrement des réglages regroupé (curseurs).
    static SAVE_TIMER: slint::Timer = slint::Timer::default();
}

/// Exécute `f` avec la fenêtre et l'état, depuis le fil de l'interface.
fn with_ui(f: impl FnOnce(&AppWindow, &Rc<RefCell<App>>)) {
    let shared = APP.with(|a| a.borrow().clone());
    if let Some((app, ui_weak)) = shared
        && let Some(ui) = ui_weak.upgrade()
    {
        f(&ui, &app);
    }
}

/// Texte de la ligne « version » des paramètres (appelé par `updater`, parfois
/// pendant qu'une autre partie du code lit l'état : on remet alors à plus tard
/// au lieu de planter).
pub fn set_update_status(text: String) {
    with_ui(|ui, app| {
        let Ok(mut a) = app.try_borrow_mut() else {
            slint::Timer::single_shot(Duration::from_millis(0), move || set_update_status(text));
            return;
        };
        // Vérification demandée avec ⟳ : le résultat va aussi dans la barre d'état.
        let searching = text == tr("recherche des mises à jour…");
        ui.set_update_checking(searching);
        if a.manual_update_check {
            ui.set_status_message(text.clone().into());
            if !searching {
                a.manual_update_check = false;
            }
        }
        a.update_status = text;
        drop(a);
        apply_settings(ui, &app.borrow());
    });
}

/// Enregistre les réglages un peu plus tard (plusieurs changements rapides
/// n'écrivent qu'une fois).
fn schedule_save() {
    SAVE_TIMER.with(|t| {
        t.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(400),
            || with_ui(|_, app| save_now(&app.borrow())),
        );
    });
}

fn save_now(app: &App) {
    if app.demo {
        return;
    }
    if let Err(e) = app.config.save(&paths::config_path()) {
        log::warn!("enregistrement des réglages impossible : {e}");
    }
}

fn main() {
    logger::init();
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().any(|a| a.starts_with("--demo"));
    let autostarted = args.iter().any(|a| a == system::AUTOSTART_ARG);

    // Instance unique : un second lancement montre la fenêtre déjà ouverte.
    if !demo && system::signal_existing() {
        log::info!("SpeakToMe est déjà ouvert : fenêtre affichée");
        return;
    }

    if !demo {
        engine::priority::keep_full_speed();
    }
    let config = if demo {
        Config::default()
    } else {
        Config::load(&paths::config_path())
    };
    let ui = AppWindow::new().expect("création de la fenêtre");
    // Les traductions embarquées ne sont disponibles qu'une fois la fenêtre créée.
    i18n::apply_language(config.language_code());
    ui.set_version(VERSION.into());

    let controls = Arc::new(Controls::default());
    controls.muted.store(config.muted, Ordering::Relaxed);
    Controls::set_f32(&controls.volume, config.volume);
    controls.noise.store(config.noise, Ordering::Relaxed);
    Controls::set_f32(&controls.strength, config.noise_strength);

    let autoconnect = AutoConnect::new(config.autoconnect && !demo);
    let mut app = App {
        shared: Arc::new(Shared::new(String::new(), controls.clone())),
        config,
        demo,
        service: None,
        peers: Vec::new(),
        invites: Vec::new(),
        call: CallView::default(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        autoconnect,
        update_status: String::new(),
        manual_update_check: false,
    };
    if let Ok(mut n) = app.shared.name.lock() {
        *n = app.network_name();
    }
    // Premier lancement : le nom sur le réseau est celui de l'ordinateur, écrit
    // dans le champ (avant, le champ restait vide et semblait sans nom).
    if app.config.name.trim().is_empty() && !demo {
        app.config.name = config::host_name();
        save_now(&app);
    }
    ui.set_my_name(app.config.name.clone().into());
    // Champ vidé : c'est le nom de l'ordinateur qui est annoncé, affiché en gris.
    ui.set_default_name(config::host_name().into());
    if let Some((w, h)) = app.config.window {
        ui.window()
            .set_size(slint::LogicalSize::new(w.max(820.0), h.max(600.0)));
    }
    if !demo {
        let (input, output) = (app.config.input.clone(), app.config.output.clone());
        app.service = Some(Service::start(app.shared.clone(), input, output, |ev| {
            let _ = slint::invoke_from_event_loop(move || on_event(ev));
        }));
    }
    let app = Rc::new(RefCell::new(app));
    APP.with(|a| *a.borrow_mut() = Some((app.clone(), ui.as_weak())));

    apply_settings(&ui, &app.borrow());
    apply_sound(&ui, &app.borrow());
    if demo {
        demo_fill(&ui, &app, &args);
    }
    refresh_lists(&ui, &app.borrow());
    ui.set_status_message(
        tr(if demo {
            "mode démonstration"
        } else {
            "prêt · en écoute sur le réseau local"
        })
        .into(),
    );
    if !demo {
        load_devices();
    }
    if !demo {
        system::become_primary(|| {
            let _ = slint::invoke_from_event_loop(|| with_ui(|ui, _| show_window(ui)));
        });
    }

    wire_callbacks(&ui, &app);
    start_timers(&ui);

    // ---- fermeture : quitter, ou se cacher dans la zone de notification ----
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.window().on_close_requested(move || {
            let ui = ui_weak.unwrap();
            remember_window_size(&ui, &mut app.borrow_mut());
            if app.borrow().config.close_action == 1 && tray_available() {
                if CENTERED.load(std::sync::atomic::Ordering::Relaxed) {
                    LAST_POS.with(|p| p.set(Some(ui.window().position())));
                }
                return slint::CloseRequestResponse::HideWindow;
            }
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        });
    }

    updater::install(&ui);
    let (update_check, prerelease) = {
        let a = app.borrow();
        (a.config.update_check && !demo, a.config.update_prerelease)
    };
    if update_check {
        updater::check_at_startup(&ui, prerelease);
    }

    // Démarrage avec le système : fenêtre normale, réduite ou cachée.
    let start_mode = if autostarted {
        app.borrow().config.start_mode
    } else {
        0
    };
    ui.set_sidebar_compact(app.borrow().config.sidebar_compact);
    {
        let app = app.clone();
        ui.on_sidebar_compact_changed(move |v| {
            let mut a = app.borrow_mut();
            a.config.sidebar_compact = v;
            save_now(&a);
        });
    }
    ui.show().expect("affichage de la fenêtre");
    center_window(&ui);
    {
        // L'état mémorisé s'affiche sans animation ; ensuite, ça glisse.
        let ui_weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(400), move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sidebar_animated(true);
            }
        });
    }
    if start_mode == 1 {
        ui.window().set_minimized(true);
    }
    // L'icône de notification se crée une fois la boucle d'événements lancée
    // (exigence de Windows) ; la fenêtre ne se cache qu'ensuite, si l'icône existe.
    {
        let ui_weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(0), move || {
            start_tray();
            if let Some(ui) = ui_weak.upgrade()
                && start_mode == 2
            {
                hide_to_tray(&ui);
            }
        });
    }

    slint::run_event_loop_until_quit().expect("boucle d'événements");

    // Sortie propre : déconnexion annoncée à l'autre, réglages enregistrés.
    let service = app.borrow_mut().service.take();
    drop(service);
    save_now(&app.borrow());
    if !demo {
        system::release_instance();
    }
    log::info!("SpeakToMe fermé");
    if RESTART.load(std::sync::atomic::Ordering::Relaxed) {
        relaunch(&args);
    }
}

/// Demandée par Maj + F5 : relance après la fermeture propre (ports libérés).
static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn relaunch(args: &[String]) {
    // Dans une AppImage, l'exécutable vit dans un montage qui disparaît.
    let exe = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let Some(exe) = exe else { return };
    let rest = args.iter().skip(1).filter(|a| *a != system::AUTOSTART_ARG);
    if let Err(e) = std::process::Command::new(exe).args(rest).spawn() {
        log::error!("relance impossible : {e}");
    }
}

// ---------------------------------------------------------------------------
// Événements du réseau
// ---------------------------------------------------------------------------

fn on_event(ev: Event) {
    with_ui(|ui, app| {
        match ev {
            Event::Peers(peers) => app.borrow_mut().peers = peers,
            Event::Invites(invites) => {
                let new: Vec<String> = {
                    let a = app.borrow();
                    invites
                        .iter()
                        .filter(|i| !a.invites.contains(i))
                        .map(|i| i.name.clone())
                        .collect()
                };
                app.borrow_mut().invites = invites;
                if let Some(name) = new.first() {
                    ui.set_status_message(
                        format!("{name} {}", tr("veut te parler : clique sur « rejoindre »"))
                            .into(),
                    );
                    // Rien de choisi : on montre l'invitation.
                    if ui.get_selected_address().is_empty() {
                        let a = app.borrow();
                        if let Some(i) = a.invites.first() {
                            ui.set_selected_address(i.address.to_string().into());
                        }
                    }
                }
            }
            Event::Call(view) => {
                let before = app.borrow().call.phase;
                if view.phase == Phase::Talking && before != Phase::Talking {
                    app.borrow_mut().autoconnect.disarm();
                    ui.set_status_message(
                        format!("{} {}", tr("en conversation avec"), view.name).into(),
                    );
                }
                if view.phase == Phase::Waiting && before == Phase::Idle {
                    ui.set_status_message(
                        format!("{} {}", tr("connecté, en attente de"), view.name).into(),
                    );
                }
                if view.phase == Phase::Idle && before != Phase::Idle {
                    ui.set_status_message(tr("déconnecté").into());
                }
                if view.phase != Phase::Idle {
                    ui.set_selected_address(view.address.clone().into());
                }
                app.borrow_mut().call = view;
            }
            Event::Latency(l) => {
                ui.set_latency(match l {
                    Some(tenths) => format_latency(tenths).into(),
                    None => "—".into(),
                });
                return;
            }
            Event::Notice(n) => {
                let text = match n {
                    Notice::Left(name) => format!(
                        "{name} {}",
                        tr("s’est déconnecté · en attente de son retour")
                    ),
                    Notice::Lost(name) => format!(
                        "{} {name} · {}",
                        tr("connexion perdue avec"),
                        tr("en attente de son retour")
                    ),
                    Notice::Audio(e) => format!("{} : {e}", tr("audio impossible")),
                    Notice::PortBusy => tr(
                        "port UDP 39482 occupé : un autre programme l’utilise, connexion impossible",
                    ),
                };
                ui.set_status_message(text.into());
            }
        }
        refresh_lists(ui, &app.borrow());
        update_tray_menu(&app.borrow());
    });
}

fn format_latency(tenths: u32) -> String {
    let s = format!("{}.{} ms", tenths / 10, tenths % 10);
    if i18n::is_french() {
        s.replace('.', ",")
    } else {
        s
    }
}

fn format_duration(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

// ---------------------------------------------------------------------------
// Affichage
// ---------------------------------------------------------------------------

fn refresh_lists(ui: &AppWindow, app: &App) {
    // Réseau : invitations d'abord (même non annoncées), puis les autres.
    let mut addresses: Vec<String> = app.invites.iter().map(|i| i.address.to_string()).collect();
    for p in &app.peers {
        let a = p.address.to_string();
        if !addresses.contains(&a) {
            addresses.push(a);
        }
    }
    let peers: Vec<PeerView> = addresses.iter().map(|a| app.peer_view(a)).collect();
    ui.set_peers(ModelRc::new(VecModel::from(peers)));
    let favorites: Vec<PeerView> = app
        .config
        .favorites
        .iter()
        .map(|f| app.peer_view(&f.address))
        .collect();
    ui.set_favorites(ModelRc::new(VecModel::from(favorites)));
    ui.set_network_count(app.peers.len() as i32);

    let selected = ui.get_selected_address().to_string();
    if !selected.is_empty() {
        ui.set_selected_peer(app.peer_view(&selected));
    }
    let c = &app.call;
    ui.set_phase(match c.phase {
        Phase::Idle => 0,
        Phase::Waiting => 1,
        Phase::Talking => 2,
    });
    ui.set_call_name(c.name.clone().into());
    ui.set_call_address(c.address.clone().into());
    ui.set_call_code(c.code.clone().into());
    ui.set_call_favorite(!c.address.is_empty() && app.config.is_favorite(&c.address));
}

fn apply_sound(ui: &AppWindow, app: &App) {
    let c = &app.config;
    ui.set_muted(c.muted);
    ui.set_volume(c.volume);
    ui.set_boost(c.allow_boost);
    ui.set_noise(c.noise);
    ui.set_strength(c.noise_strength);
    let names = |list: &[DeviceInfo]| -> ModelRc<SharedString> {
        let mut v: Vec<SharedString> = vec![tr("par défaut du système").into()];
        v.extend(list.iter().map(|d| SharedString::from(d.name.as_str())));
        ModelRc::new(VecModel::from(v))
    };
    let index = |list: &[DeviceInfo], id: &str| -> i32 {
        if id.is_empty() {
            return 0;
        }
        list.iter()
            .position(|d| d.id == id)
            .map_or(-1, |i| i as i32 + 1)
    };
    ui.set_inputs(names(&app.inputs));
    ui.set_outputs(names(&app.outputs));
    ui.set_input_index(index(&app.inputs, &c.input));
    ui.set_output_index(index(&app.outputs, &c.output));
}

fn apply_settings(ui: &AppWindow, app: &App) {
    let c = &app.config;
    let theme = ui.global::<Theme>();
    if let Some(color) = hex_color(c.accent_hex()) {
        theme.set_accent_base(color);
    }
    // Le thème effectif (système, clair ou sombre) est calculé par la fenêtre.
    ui.set_theme_mode(i32::from(c.theme));
    theme.set_dark(ui.get_effective_dark());
    theme.set_reduce_motion(c.reduce_motion);
    let pre = c.update_prerelease.unwrap_or(!semver_is_release(VERSION));
    ui.set_settings(SettingsView {
        autostart: if app.demo {
            false
        } else {
            system::autostart_enabled()
        },
        start_mode: i32::from(c.start_mode),
        close_action: i32::from(c.close_action),
        tray_available: tray_available(),
        language: match c.language.as_str() {
            "fr" => 1,
            "en" => 2,
            _ => 0,
        },
        update_check: c.update_check,
        update_prerelease: pre,
        update_status: app.update_status.clone().into(),
        autoconnect: c.autoconnect,
        boost: c.allow_boost,
        accent: i32::from(c.accent),
        theme: i32::from(c.theme),
        reduce_motion: c.reduce_motion,
        version: VERSION.into(),
        data_dir: paths::data_dir().display().to_string().into(),
        can_uninstall: !app.demo && uninstall::target().is_some(),
    });
}

fn semver_is_release(v: &str) -> bool {
    !v.contains('-')
}

/// Liste des micros et sorties, lue hors du fil de l'interface.
fn load_devices() {
    // Liste relue à chaque ouverture : une seule lecture à la fois.
    let mut busy = false;
    with_ui(|ui, _| {
        busy = ui.get_devices_loading();
        ui.set_devices_loading(true);
    });
    if busy {
        return;
    }
    std::thread::spawn(|| {
        let (inputs, outputs) = engine::list_devices();
        log::info!("{} micros, {} sorties", inputs.len(), outputs.len());
        let _ = slint::invoke_from_event_loop(move || {
            with_ui(|ui, app| {
                {
                    let mut a = app.borrow_mut();
                    a.inputs = inputs;
                    a.outputs = outputs;
                }
                ui.set_devices_loading(false);
                apply_sound(ui, &app.borrow());
            });
        });
    });
}

fn start_timers(ui: &AppWindow) {
    // Vumètres et durée de la conversation.
    let meters = slint::Timer::default();
    {
        let ui_weak = ui.as_weak();
        meters.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                with_ui(|_, app| {
                    let a = app.borrow();
                    let talking = a.call.phase == Phase::Talking;
                    let c = &a.shared.controls;
                    ui.set_mic_level(if talking {
                        Controls::f32(&c.mic_level)
                    } else {
                        0.0
                    });
                    ui.set_out_level(if talking {
                        Controls::f32(&c.out_level)
                    } else {
                        0.0
                    });
                    if let Some(start) = a.call.started {
                        ui.set_call_duration(format_duration(start.elapsed()).into());
                    }
                });
            },
        );
    }
    // Connexion automatique aux favoris, et journal des compteurs audio.
    let slow = slint::Timer::default();
    let mut last_log = Instant::now();
    slow.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            with_ui(|_, app| {
                let next = {
                    let mut a = app.borrow_mut();
                    if a.call.phase == Phase::Talking || !a.autoconnect.armed() {
                        None
                    } else {
                        let favorites: Vec<Ipv4Addr> = a
                            .config
                            .favorites
                            .iter()
                            .filter_map(|f| f.address.parse().ok())
                            .collect();
                        let invites: Vec<Ipv4Addr> = a.invites.iter().map(|i| i.address).collect();
                        let current = a.call.address.parse().ok();
                        // Un favori connecté à nous passe avant tout : on le rejoint.
                        let join = a.autoconnect.join(&favorites, &invites, current);
                        if join.is_some() {
                            join
                        } else if a.call.phase == Phase::Idle {
                            let peers = a.peers.clone();
                            a.autoconnect.next(
                                &favorites,
                                |ip| peers.iter().any(|p| p.address == ip && !p.busy),
                                Instant::now(),
                            )
                        } else {
                            None
                        }
                    }
                };
                if let Some(ip) = next {
                    let a = app.borrow();
                    log::info!("connexion automatique au favori {ip}");
                    a.send(Command::Connect {
                        address: ip,
                        name: a.name_of(&ip.to_string()),
                    });
                }
                if last_log.elapsed() >= Duration::from_secs(30) {
                    last_log = Instant::now();
                    if let Ok(m) = app.borrow().shared.metrics.lock()
                        && let Some(m) = m.as_ref()
                    {
                        log::info!("audio · {}", m.summary());
                    }
                }
            });
        },
    );
    // Les minuteries vivent aussi longtemps que la boucle d'événements.
    std::mem::forget(meters);
    std::mem::forget(slow);
}

// ---------------------------------------------------------------------------
// Actions de l'interface
// ---------------------------------------------------------------------------

fn connect(ui: &AppWindow, app: &Rc<RefCell<App>>, address: &str) {
    let Ok(ip) = address.parse::<Ipv4Addr>() else {
        return;
    };
    let mut a = app.borrow_mut();
    // Toute action manuelle désarme la connexion automatique (comme DuoVoice).
    a.autoconnect.disarm();
    if a.demo {
        drop(a);
        ui.set_status_message(tr("mode démonstration").into());
        return;
    }
    a.send(Command::Connect {
        address: ip,
        name: a.name_of(address),
    });
}

fn disconnect(app: &Rc<RefCell<App>>) {
    let mut a = app.borrow_mut();
    a.autoconnect.disarm();
    a.send(Command::Disconnect);
}

fn add_favorite(app: &mut App, address: &str) {
    if !app.config.is_favorite(address) {
        let name = app.name_of(address);
        app.config.favorites.push(Favorite {
            name,
            address: address.to_string(),
        });
    }
}

fn wire_callbacks(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_select_peer(move |address| {
            let ui = ui_weak.unwrap();
            ui.set_selected_address(address);
            refresh_lists(&ui, &app.borrow());
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_connect(move |address| connect(&ui_weak.unwrap(), &app, &address));
    }
    {
        let app = app.clone();
        ui.on_disconnect(move || disconnect(&app));
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        // Fenêtre « ajouter / personnaliser un ordinateur ». Ajouté : il va
        // dans les favoris. Couleur : indice de la palette, -1 aucune.
        ui.on_save_machine(move |address, name, icon, color, adding| {
            let ui = ui_weak.unwrap();
            let address = if adding {
                match parse_lan_address(&address) {
                    Some(ip) => ip.to_string(),
                    None => {
                        ui.set_address_error(
                            tr("Adresse IPv4 du réseau local attendue (ex. 192.168.1.20).").into(),
                        );
                        return;
                    }
                }
            } else {
                address.to_string()
            };
            {
                let mut a = app.borrow_mut();
                if adding {
                    add_favorite(&mut a, &address);
                }
                a.config.set_look(config::Look {
                    address: address.clone(),
                    name: config::clean_name(&name),
                    icon: u8::try_from(icon)
                        .unwrap_or(0)
                        .min(config::MACHINE_ICONS - 1),
                    color: usize::try_from(color)
                        .ok()
                        .and_then(|i| config::ACCENTS.get(i))
                        .map(|c| c.to_string())
                        .unwrap_or_default(),
                });
                // Le favori garde le nom affiché (liste du menu de notification).
                let shown = a.name_of(&address);
                if let Some(f) = a.config.favorites.iter_mut().find(|f| f.address == address) {
                    f.name = shown;
                }
            }
            ui.set_address_error("".into());
            ui.set_machine_dialog_open(false);
            if adding {
                ui.set_selected_address(address.into());
            }
            schedule_save();
            refresh_lists(&ui, &app.borrow());
            update_tray_menu(&app.borrow());
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        // Désinstaller (paramètres › à propos), après confirmation.
        ui.on_uninstall({
            let ui_weak = ui_weak.clone();
            let app = app.clone();
            move |full| {
                let ui = ui_weak.unwrap();
                if app.borrow().demo {
                    ui.set_status_message(tr("mode démonstration : rien n’est désinstallé").into());
                    return;
                }
                match uninstall::start(full) {
                    Ok(()) => {
                        log::info!("désinstallation lancée (tout supprimer : {full})");
                        let _ = slint::quit_event_loop();
                    }
                    Err(e) => {
                        log::warn!("désinstallation impossible : {e}");
                        ui.set_status_message(
                            format!("{} ({e})", tr("désinstallation impossible")).into(),
                        );
                    }
                }
            }
        });
        // Oublier : retiré des favoris, apparence effacée.
        ui.on_forget_machine(move |address| {
            let ui = ui_weak.unwrap();
            {
                let mut a = app.borrow_mut();
                a.config.favorites.retain(|f| f.address != address.as_str());
                a.config.looks.retain(|l| l.address != address.as_str());
            }
            schedule_save();
            refresh_lists(&ui, &app.borrow());
            update_tray_menu(&app.borrow());
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_toggle_favorite(move |address| {
            let ui = ui_weak.unwrap();
            {
                let mut a = app.borrow_mut();
                if a.config.is_favorite(&address) {
                    a.config.favorites.retain(|f| f.address != address.as_str());
                } else {
                    add_favorite(&mut a, &address);
                }
            }
            schedule_save();
            refresh_lists(&ui, &app.borrow());
            update_tray_menu(&app.borrow());
        });
    }
    {
        let app = app.clone();
        ui.on_name_edited(move |name| {
            let mut a = app.borrow_mut();
            a.config.name = config::clean_name(&name);
            let n = a.network_name();
            if let Ok(mut shared) = a.shared.name.lock() {
                *shared = n;
            }
            schedule_save();
        });
    }

    // ---- son ----
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_toggle_mute(move || {
            let ui = ui_weak.unwrap();
            let muted = {
                let mut a = app.borrow_mut();
                a.config.muted = !a.config.muted;
                a.shared
                    .controls
                    .muted
                    .store(a.config.muted, Ordering::Relaxed);
                a.config.muted
            };
            ui.set_muted(muted);
            ui.set_status_message(
                tr(if muted {
                    "micro coupé"
                } else {
                    "micro rétabli"
                })
                .into(),
            );
            schedule_save();
            update_tray_menu(&app.borrow());
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_volume_changed(move |v| {
            let mut a = app.borrow_mut();
            let max = if a.config.allow_boost { 2.0 } else { 1.0 };
            // Aimanté sur 100 %.
            let v = if (v - 1.0).abs() < 0.03 {
                1.0
            } else {
                v.clamp(0.0, max)
            };
            a.config.volume = v;
            Controls::set_f32(&a.shared.controls.volume, v);
            ui_weak.unwrap().set_volume(v);
            schedule_save();
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_noise_toggled(move |on| {
            let mut a = app.borrow_mut();
            a.config.noise = on;
            a.shared.controls.noise.store(on, Ordering::Relaxed);
            ui_weak.unwrap().set_noise(on);
            schedule_save();
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_strength_changed(move |v| {
            let mut a = app.borrow_mut();
            let v = v.clamp(0.0, 1.0);
            a.config.noise_strength = v;
            Controls::set_f32(&a.shared.controls.strength, v);
            ui_weak.unwrap().set_strength(v);
            schedule_save();
        });
    }
    for input in [true, false] {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        let cb = move |i: i32| {
            {
                let mut a = app.borrow_mut();
                let list = if input { &a.inputs } else { &a.outputs };
                let id = if i <= 0 {
                    String::new()
                } else {
                    list.get(i as usize - 1)
                        .map(|d| d.id.clone())
                        .unwrap_or_default()
                };
                if input {
                    a.config.input = id;
                } else {
                    a.config.output = id;
                }
                a.send(Command::SetDevices {
                    input: a.config.input.clone(),
                    output: a.config.output.clone(),
                });
            }
            apply_sound(&ui_weak.unwrap(), &app.borrow());
            schedule_save();
        };
        if input {
            ui.on_input_chosen(cb);
        } else {
            ui.on_output_chosen(cb);
        }
    }
    ui.on_refresh_devices(load_devices);
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_boost_toggled(move |on| {
            change_setting(&ui_weak.unwrap(), &app, "boost", i32::from(on))
        });
    }

    // ---- paramètres ----
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_open_settings(move || {
            let ui = ui_weak.unwrap();
            apply_settings(&ui, &app.borrow());
            ui.set_settings_open(true);
        });
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_setting_changed(move |key, value| {
            let ui = ui_weak.unwrap();
            change_setting(&ui, &app, &key, value);
        });
    }
    {
        // Couleur d'accent libre : appliquée et enregistrée à chaque changement.
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_accent_custom(move |c| {
            let ui = ui_weak.unwrap();
            {
                let mut a = app.borrow_mut();
                a.config.accent = config::ACCENT_CUSTOM;
                a.config.accent_custom = Some(color_hex(c));
            }
            schedule_save();
            apply_settings(&ui, &app.borrow());
        });
    }
    {
        let util = ui.global::<ColorUtil>();
        util.on_to_hex(|c| color_hex(c).into());
        util.on_parse(|s| hex_color(&s).unwrap_or(Color::from_argb_u8(0, 0, 0, 0)));
    }
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_check_updates(move || {
            let ui = ui_weak.unwrap();
            // Déjà en cours : on ne relance pas.
            if ui.get_update_checking() {
                return;
            }
            let pre = {
                let mut a = app.borrow_mut();
                a.manual_update_check = true;
                a.config.update_prerelease
            };
            updater::check(&ui, pre);
        });
    }
    ui.on_open_link(|url| {
        if url.starts_with("https://github.com/NayxYann/SpeakToMe") {
            let _ = open::that(url.as_str());
        }
    });
    ui.on_open_log(|| {
        let _ = open::that(paths::log_path());
    });
    ui.on_open_data_dir(|| {
        let _ = std::fs::create_dir_all(paths::data_dir());
        let _ = open::that(paths::data_dir());
    });
    {
        let (ui_weak, app) = (ui.as_weak(), app.clone());
        ui.on_restart_app({
            let (ui_weak, app) = (ui_weak.clone(), app.clone());
            move || {
                log::info!("relance demandée");
                if let Some(ui) = ui_weak.upgrade() {
                    remember_window_size(&ui, &mut app.borrow_mut());
                }
                RESTART.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = slint::quit_event_loop();
            }
        });
        ui.on_quit(move || {
            if let Some(ui) = ui_weak.upgrade() {
                remember_window_size(&ui, &mut app.borrow_mut());
            }
            let _ = slint::quit_event_loop();
        });
    }
}

fn change_setting(ui: &AppWindow, app: &Rc<RefCell<App>>, key: &str, value: i32) {
    let on = value != 0;
    let mut status = None;
    {
        let mut a = app.borrow_mut();
        let c = &mut a.config;
        match key {
            "autostart" => {
                if let Err(e) = system::set_autostart(on) {
                    log::warn!("démarrage avec le système : {e}");
                    status = Some(format!("{} ({e})", tr("réglage impossible")));
                }
            }
            "start.mode" => c.start_mode = value.clamp(0, 2) as u8,
            "close.action" => c.close_action = value.clamp(0, 1) as u8,
            "language" => {
                c.language = ["auto", "fr", "en"][value.clamp(0, 2) as usize].into();
                i18n::apply_language(c.language_code());
            }
            "update.check" => c.update_check = on,
            "update.prerelease" => c.update_prerelease = Some(on),
            "autoconnect" => {
                c.autoconnect = on;
                // Décocher annule ce qui reste à faire ; cocher sert au prochain lancement.
                if !on {
                    a.autoconnect.disarm();
                }
            }
            "boost" => {
                c.allow_boost = on;
                if !on && c.volume > 1.0 {
                    c.volume = 1.0;
                    Controls::set_f32(&a.shared.controls.volume, 1.0);
                }
            }
            "accent" => {
                c.accent = value.clamp(0, i32::from(config::ACCENT_CUSTOM) - 1) as u8;
                c.accent_custom = None;
            }
            "theme" => c.theme = value.clamp(0, 2) as u8,
            "reduce-motion" => c.reduce_motion = on,
            _ => log::warn!("réglage inconnu : {key}"),
        }
    }
    save_now(&app.borrow());
    apply_settings(ui, &app.borrow());
    apply_sound(ui, &app.borrow());
    refresh_lists(ui, &app.borrow());
    update_tray_menu(&app.borrow());
    if let Some(s) = status {
        ui.set_status_message(s.into());
    }
}

// ---------------------------------------------------------------------------
// Fenêtre et zone de notification
// ---------------------------------------------------------------------------

fn remember_window_size(ui: &AppWindow, app: &mut App) {
    if !ui.window().is_visible() || ui.window().is_minimized() {
        return;
    }
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    app.config.window = Some((size.width.round(), size.height.round()));
    save_now(app);
}

/// Vrai une fois la fenêtre centrée (comme LaunchMe).
static CENTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Place la fenêtre au milieu de l'écran où elle s'ouvre. La fenêtre système
/// n'existe qu'une fois la boucle lancée : on réessaie toutes les 20 ms (au
/// plus 1 s), puis encore deux fois quand sa taille est réelle.
fn center_window(ui: &AppWindow) {
    use slint::winit_030::{WinitWindowAccessor, winit};
    fn center(w: &winit::window::Window) {
        let Some(monitor) = w
            .current_monitor()
            .or_else(|| w.primary_monitor())
            .or_else(|| w.available_monitors().next())
        else {
            return;
        };
        let (m_pos, m_size, size) = (monitor.position(), monitor.size(), w.outer_size());
        let x = m_pos.x + (m_size.width.saturating_sub(size.width) / 2) as i32;
        let y = m_pos.y + (m_size.height.saturating_sub(size.height) / 2) as i32;
        w.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        CENTERED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let ui_weak = ui.as_weak();
    let tries = Rc::new(std::cell::Cell::new(0u32));
    let timer = Rc::new(slint::Timer::default());
    let timer_ref = Rc::downgrade(&timer);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(20),
        move || {
            tries.set(tries.get() + 1);
            let done = ui_weak
                .upgrade()
                .filter(|ui| ui.window().is_visible())
                .and_then(|ui| ui.window().with_winit_window(center))
                .is_some();
            if ((done && tries.get() >= 3) || tries.get() >= 50)
                && let Some(t) = timer_ref.upgrade()
            {
                t.stop();
            }
        },
    );
    // Le minuteur vit jusqu'à la fin du centrage.
    std::mem::forget(timer);
}

thread_local! {
    /// Position de la fenêtre au moment où elle a été cachée.
    static LAST_POS: std::cell::Cell<Option<slint::PhysicalPosition>> = const { std::cell::Cell::new(None) };
}

/// Cache la fenêtre en retenant sa position : au retour (zone de
/// notification), elle reprend sa place au lieu de s'ouvrir en décalé.
fn hide_window(ui: &AppWindow) {
    if ui.window().is_visible() && CENTERED.load(std::sync::atomic::Ordering::Relaxed) {
        LAST_POS.with(|p| p.set(Some(ui.window().position())));
    }
    let _ = ui.hide();
}

/// Montre la fenêtre et la passe au premier plan : à sa dernière place, ou au
/// centre la première fois (démarrage caché dans la zone de notification).
pub fn show_window(ui: &AppWindow) {
    let _ = ui.show();
    if let Some(pos) = LAST_POS.with(|p| p.take()) {
        ui.window().set_position(pos);
    } else if !CENTERED.load(std::sync::atomic::Ordering::Relaxed) {
        center_window(ui);
    }
    ui.window().set_minimized(false);
    use slint::winit_030::WinitWindowAccessor;
    let _ = ui.window().with_winit_window(|w| w.focus_window());
}

/// Cache la fenêtre dans la zone de notification (réduit si elle n'existe pas).
pub fn hide_to_tray(ui: &AppWindow) {
    if tray_available() {
        hide_window(ui);
    } else {
        ui.window().set_minimized(true);
    }
}

fn tray_available() -> bool {
    TRAY.with(|t| t.borrow().is_some())
}

fn tray_menu(app: &App) -> tray::MenuSpec {
    let c = &app.call;
    let status = match c.phase {
        Phase::Idle => tr("non connecté"),
        Phase::Waiting => format!("{} {}", tr("en attente de"), c.name),
        Phase::Talking => format!("{} {}", tr("en conversation avec"), c.name),
    };
    let mut peers = Vec::new();
    if c.phase == Phase::Idle {
        for i in &app.invites {
            peers.push((
                i.address.to_string(),
                format!("{} {}", tr("rejoindre"), i.name),
            ));
        }
        let mut candidates: Vec<String> = app
            .config
            .favorites
            .iter()
            .map(|f| f.address.clone())
            .collect();
        candidates.extend(app.peers.iter().map(|p| p.address.to_string()));
        for a in candidates {
            if peers.len() >= 8 || peers.iter().any(|(x, _)| *x == a) {
                continue;
            }
            peers.push((
                a.clone(),
                format!("{} {}", tr("se connecter à"), app.name_of(&a)),
            ));
        }
    }
    tray::MenuSpec {
        show: tr("afficher SpeakToMe"),
        status,
        peers,
        mute: tr(if app.config.muted {
            "rétablir le micro"
        } else {
            "couper le micro"
        }),
        hangup: (c.phase != Phase::Idle).then(|| tr("se déconnecter")),
        quit: tr("quitter SpeakToMe"),
    }
}

fn start_tray() {
    with_ui(|_, app| {
        let spec = tray_menu(&app.borrow());
        let handle = tray::start(spec, |event| {
            let _ = slint::invoke_from_event_loop(move || on_tray_event(event));
        });
        TRAY.with(|t| *t.borrow_mut() = handle);
    });
}

fn update_tray_menu(app: &App) {
    let spec = tray_menu(app);
    TRAY.with(|t| {
        if let Some(h) = t.borrow().as_ref() {
            h.set_menu(spec);
        }
    });
}

fn on_tray_event(event: tray::TrayEvent) {
    with_ui(|ui, app| match event {
        tray::TrayEvent::Toggle => {
            if ui.window().is_visible() && !ui.window().is_minimized() {
                remember_window_size(ui, &mut app.borrow_mut());
                hide_window(ui);
            } else {
                show_window(ui);
            }
        }
        tray::TrayEvent::Show => show_window(ui),
        tray::TrayEvent::Call(address) => connect(ui, app, &address),
        tray::TrayEvent::Mute => ui.invoke_toggle_mute(),
        tray::TrayEvent::Hangup => disconnect(app),
        tray::TrayEvent::Quit => {
            remember_window_size(ui, &mut app.borrow_mut());
            let _ = slint::quit_event_loop();
        }
    });
}

// ---------------------------------------------------------------------------
// Démonstration (captures, vérification de l'interface sans réseau)
// ---------------------------------------------------------------------------

fn demo_fill(ui: &AppWindow, app: &Rc<RefCell<App>>, args: &[String]) {
    let mut a = app.borrow_mut();
    let peer = |id, name: &str, last, busy| Peer {
        id,
        name: name.into(),
        address: Ipv4Addr::new(192, 168, 1, last),
        busy,
    };
    a.peers = vec![
        peer(1, "Bureau", 20, false),
        peer(2, "Salon-PC", 31, false),
        peer(3, "Portable de Léa", 44, true),
    ];
    a.invites = vec![Invite {
        name: "Salon-PC".into(),
        address: Ipv4Addr::new(192, 168, 1, 31),
    }];
    a.config.name = "Atelier".into();
    a.config.favorites = vec![
        Favorite {
            name: "Bureau".into(),
            address: "192.168.1.20".into(),
        },
        Favorite {
            name: "Grenier".into(),
            address: "192.168.1.77".into(),
        },
    ];
    a.config.looks = vec![
        config::Look {
            address: "192.168.1.44".into(),
            icon: 1,
            color: config::ACCENTS[4].into(),
            ..Default::default()
        },
        config::Look {
            address: "192.168.1.20".into(),
            icon: 4,
            color: config::ACCENTS[2].into(),
            ..Default::default()
        },
    ];
    a.inputs = vec![
        DeviceInfo {
            id: "demo:mic".into(),
            name: "Micro du casque USB".into(),
        },
        DeviceInfo {
            id: "demo:webcam".into(),
            name: "Webcam (micro stéréo)".into(),
        },
    ];
    a.outputs = vec![DeviceInfo {
        id: "demo:out".into(),
        name: "Casque USB".into(),
    }];
    a.config.input = "demo:mic".into();
    a.config.output = "demo:out".into();
    ui.set_my_name("Atelier".into());
    if args.iter().any(|x| x.contains("talking")) {
        a.call = CallView {
            phase: Phase::Talking,
            name: "Bureau".into(),
            address: "192.168.1.20".into(),
            code: "482 913".into(),
            started: Some(Instant::now() - Duration::from_secs(754)),
        };
        a.invites.clear();
        ui.set_latency(format_latency(12).into());
        Controls::set_f32(&a.shared.controls.mic_level, 0.35);
        Controls::set_f32(&a.shared.controls.out_level, 0.2);
        ui.set_selected_address("192.168.1.20".into());
    } else if args.iter().any(|x| x.contains("waiting")) {
        a.call = CallView {
            phase: Phase::Waiting,
            name: "Bureau".into(),
            address: "192.168.1.20".into(),
            ..Default::default()
        };
        a.invites.clear();
    } else {
        ui.set_selected_address("192.168.1.31".into());
    }
    // « --demo=…-light » / « -dark » : thème forcé pour les captures.
    if args.iter().any(|x| x.contains("light")) {
        a.config.theme = 1;
    } else if args.iter().any(|x| x.contains("dark")) {
        a.config.theme = 2;
    }
    drop(a);
    apply_settings(ui, &app.borrow());
    apply_sound(ui, &app.borrow());
    if args.iter().any(|x| x.contains("settings")) {
        ui.set_settings_open(true);
        ui.set_settings_section(if args.iter().any(|x| x.contains("appearance")) {
            2
        } else {
            1
        });
    }
}
