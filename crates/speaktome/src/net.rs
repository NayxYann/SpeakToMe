//! Réseau : annonces sur le réseau local et connexions.
//!
//! Deux fils :
//! - **annonces** (port 39481) : « je suis là » toutes les 2 s, sur chaque
//!   interface ; liste des autres ordinateurs SpeakToMe ;
//! - **connexion** (port 39482) : `Hello`, réception de la voix, latence ;
//!   propriétaire du moteur audio.
//!
//! Comme dans DuoVoice : on se connecte à un ordinateur et on l'attend, sans
//! limite de temps. Dès que l'autre se connecte aussi (à la main, en un clic
//! sur « rejoindre », ou automatiquement au démarrage), la voix passe dans les
//! deux sens. Pas de sonnerie, rien à accepter ou refuser. Si l'autre se
//! déconnecte, on reste connecté de son côté et on l'attend de nouveau.
//!
//! Le micro n'est jamais envoyé avant que l'autre se soit connecté : personne
//! ne peut écouter un ordinateur sans que la personne devant l'ait choisi.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rtrb::Producer;
use speaktome_core::crypto::{Ephemeral, Opener, Sealer, Session, random_u64};
use speaktome_core::discovery::{ANNOUNCE_EVERY, Peer, PeerTable};
use speaktome_core::jitter::{Metrics, Packet};
use speaktome_core::protocol::{Inner, Outer, decode_voice, is_voice};
use speaktome_core::{DISCOVERY_PORT, FRAME, VOICE_PORT};

use crate::engine::{Controls, Engine, Link, send_secure};

/// Intervalle des `Hello` tant que l'autre ne s'est pas connecté.
const HELLO_EVERY: Duration = Duration::from_secs(1);
/// Une invitation (« veut te parler ») disparaît sans `Hello` depuis ce délai.
const INVITE_EXPIRY: Duration = Duration::from_secs(4);
/// Sans aucun paquet authentique pendant ce délai, on attend de nouveau.
const LOST_AFTER: Duration = Duration::from_secs(8);

/// Demandes de l'interface.
#[derive(Debug)]
pub enum Command {
    Connect { address: Ipv4Addr, name: String },
    Disconnect,
    SetDevices { input: String, output: String },
    Shutdown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    /// Connecté de notre côté, en attente de l'autre.
    Waiting,
    /// Les deux sont connectés : la voix passe.
    Talking,
}

/// État de la connexion, pour l'interface.
#[derive(Clone, Debug, Default)]
pub struct CallView {
    pub phase: Phase,
    pub name: String,
    pub address: String,
    pub code: String,
    pub started: Option<Instant>,
}

/// Ordinateur connecté à nous, que l'on peut rejoindre en un clic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub name: String,
    pub address: Ipv4Addr,
}

/// Incident à afficher.
#[derive(Clone, Debug)]
pub enum Notice {
    /// L'autre s'est déconnecté (on l'attend de nouveau).
    Left(String),
    /// Plus rien reçu (on l'attend de nouveau).
    Lost(String),
    Audio(String),
    PortBusy,
}

pub enum Event {
    Peers(Vec<Peer>),
    Invites(Vec<Invite>),
    Call(CallView),
    /// Latence aller-retour, en dixièmes de milliseconde.
    Latency(Option<u32>),
    Notice(Notice),
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// Ce que l'interface partage avec le réseau.
pub struct Shared {
    pub name: Mutex<String>,
    pub controls: Arc<Controls>,
    pub peers: Mutex<PeerTable>,
    busy: AtomicBool,
    /// Compteurs de la conversation en cours (journal).
    pub metrics: Mutex<Option<Arc<Metrics>>>,
}

impl Shared {
    pub fn new(name: String, controls: Arc<Controls>) -> Self {
        Self {
            name: Mutex::new(name),
            controls,
            peers: Mutex::new(PeerTable::default()),
            busy: AtomicBool::new(false),
            metrics: Mutex::new(None),
        }
    }
}

pub struct Service {
    tx: Sender<Command>,
    threads: Vec<thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl Service {
    pub fn start(
        shared: Arc<Shared>,
        input: String,
        output: String,
        emit: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let emit: Emit = Arc::new(emit);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let id = random_u64().unwrap_or_else(|_| u64::from(std::process::id()));
        let mut threads = Vec::new();
        {
            let (shared, emit, stop) = (shared.clone(), emit.clone(), stop.clone());
            if let Ok(t) = thread::Builder::new()
                .name("speaktome-annonces".into())
                .spawn(move || discovery_loop(id, shared, emit, stop))
            {
                threads.push(t);
            }
        }
        if let Ok(t) = thread::Builder::new()
            .name("speaktome-connexion".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || voice_loop(rx, shared, emit, input, output))
        {
            threads.push(t);
        }
        Self { tx, threads, stop }
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Command::Shutdown);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Annonces
// ---------------------------------------------------------------------------

fn bind_reusable(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;
    Ok(s.into())
}

/// Adresses de diffusion : générale, plus celle de chaque interface (Windows
/// n'envoie la diffusion générale que sur une seule carte réseau).
fn broadcast_targets() -> Vec<Ipv4Addr> {
    let mut out = vec![Ipv4Addr::BROADCAST];
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for i in ifaces {
            if i.is_loopback() {
                continue;
            }
            if let if_addrs::IfAddr::V4(v4) = i.addr
                && let Some(b) = v4.broadcast
                && !out.contains(&b)
            {
                out.push(b);
            }
        }
    }
    out
}

fn discovery_loop(id: u64, shared: Arc<Shared>, emit: Emit, stop: Arc<AtomicBool>) {
    let socket = loop {
        match bind_reusable(DISCOVERY_PORT) {
            Ok(s) => break s,
            Err(e) => {
                log::warn!("annonces : port UDP {DISCOVERY_PORT} indisponible ({e}), nouvel essai");
                for _ in 0..50 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(250)));
    let mut last_announce = Instant::now() - ANNOUNCE_EVERY;
    let mut targets = broadcast_targets();
    let mut targets_at = Instant::now();
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now.duration_since(last_announce) >= ANNOUNCE_EVERY {
            last_announce = now;
            // Interfaces relues toutes les 30 s (Wi-Fi changé, VPN…).
            if now.duration_since(targets_at) > Duration::from_secs(30) {
                targets = broadcast_targets();
                targets_at = now;
            }
            let name = shared.name.lock().map(|n| n.clone()).unwrap_or_default();
            Outer::Announce {
                id,
                name: &name,
                busy: shared.busy.load(Ordering::Relaxed),
            }
            .encode(&mut out);
            for t in &targets {
                let _ = socket.send_to(&out, SocketAddrV4::new(*t, DISCOVERY_PORT));
            }
        }
        let mut changed = false;
        if let Ok((n, SocketAddr::V4(from))) = socket.recv_from(&mut buf)
            && let Some(Outer::Announce {
                id: peer_id,
                name,
                busy,
            }) = Outer::decode(&buf[..n])
            && peer_id != id
            && let Ok(mut table) = shared.peers.lock()
        {
            changed |= table.seen(
                Peer {
                    id: peer_id,
                    name: name.to_string(),
                    address: *from.ip(),
                    busy,
                },
                Instant::now(),
            );
        }
        if let Ok(mut table) = shared.peers.lock() {
            changed |= table.expire(Instant::now());
            if changed {
                emit(Event::Peers(table.list()));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Connexion
// ---------------------------------------------------------------------------

/// Conversation établie (les deux côtés connectés).
struct Talk {
    call: u64,
    their_key: [u8; 32],
    opener: Opener,
    sealer: Arc<Mutex<Sealer>>,
    engine: Option<Engine>,
    playback: Option<Producer<Packet>>,
    code: String,
    started: Instant,
    last_rx: Instant,
    last_ping: Instant,
}

/// Notre connexion à un ordinateur.
struct Conn {
    remote: SocketAddr,
    name: String,
    /// Clé éphémère de cette connexion (resert si l'autre se reconnecte).
    eph: Ephemeral,
    last_hello: Option<Instant>,
    talk: Option<Box<Talk>>,
}

struct InviteState {
    name: String,
    key: [u8; 32],
    last: Instant,
}

struct Voice {
    socket: Option<UdpSocket>,
    /// Micro avec un tampon de 10 ms ; abandonné si le pilote le gère mal.
    capture_fixed: bool,
    shared: Arc<Shared>,
    emit: Emit,
    input: String,
    output: String,
    conn: Option<Conn>,
    invites: HashMap<Ipv4Addr, InviteState>,
    out: Vec<u8>,
    plain: Vec<u8>,
    base: Instant,
}

fn voice_loop(
    rx: Receiver<Command>,
    shared: Arc<Shared>,
    emit: Emit,
    input: String,
    output: String,
) {
    // Réception en priorité élevée comme l'envoi : un paquet lu en retard
    // peut manquer à la carte son.
    let _priority = crate::engine::priority::Multimedia::new();
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, VOICE_PORT)) {
        Ok(s) => {
            let _ = s.set_read_timeout(Some(Duration::from_millis(10)));
            if let Err(e) = socket2::SockRef::from(&s).set_recv_buffer_size(256 * 1024) {
                log::info!("tampon de réception : {e}");
            }
            Some(s)
        }
        Err(e) => {
            log::error!("port UDP {VOICE_PORT} indisponible : {e}");
            emit(Event::Notice(Notice::PortBusy));
            None
        }
    };
    let mut v = Voice {
        socket,
        capture_fixed: true,
        shared,
        emit,
        input,
        output,
        conn: None,
        invites: HashMap::new(),
        out: Vec::with_capacity(2048),
        plain: Vec::with_capacity(2048),
        base: Instant::now(),
    };
    let mut buf = [0u8; 2048];
    loop {
        loop {
            match rx.try_recv() {
                Ok(Command::Shutdown) | Err(TryRecvError::Disconnected) => {
                    v.disconnect();
                    return;
                }
                Ok(cmd) => v.command(cmd),
                Err(TryRecvError::Empty) => break,
            }
        }
        if v.socket.is_none() {
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        // Les paquets en attente, puis les minuteries au moins toutes les 10 ms :
        // pendant une conversation les paquets arrivent sans arrêt, et la
        // boucle ne doit pas retarder la latence ni les délais (avant la 0.3 :
        // 256 paquets, soit ~2,5 s, entre deux passages).
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(10) {
            let received = v.socket.as_ref().map(|s| s.recv_from(&mut buf));
            match received {
                Some(Ok((n, from))) => v.packet(&buf[..n], from),
                _ => break,
            }
        }
        v.timers();
    }
}

impl Voice {
    fn send(&mut self, msg: &Outer, to: SocketAddr) {
        msg.encode(&mut self.out);
        if let Some(s) = &self.socket {
            let _ = s.send_to(&self.out, to);
        }
    }

    fn send_hello(&mut self) {
        let Some(c) = &mut self.conn else { return };
        c.last_hello = Some(Instant::now());
        let (to, key) = (c.remote, c.eph.public());
        let name = self
            .shared
            .name
            .lock()
            .map(|n| n.clone())
            .unwrap_or_default();
        self.send(&Outer::Hello { name: &name, key }, to);
    }

    /// Envoie un message chiffré de la conversation (déconnexion, latence).
    fn send_inner(&mut self, inner: &Inner, remote: SocketAddr, call: u64, sealer: &Mutex<Sealer>) {
        if let Some(socket) = &self.socket {
            inner.encode(&mut self.plain);
            send_secure(socket, remote, call, sealer, &mut self.plain, &mut self.out);
        }
    }

    fn view(&self) -> CallView {
        match &self.conn {
            None => CallView::default(),
            Some(c) => CallView {
                phase: if c.talk.is_some() {
                    Phase::Talking
                } else {
                    Phase::Waiting
                },
                name: c.name.clone(),
                address: c.remote.ip().to_string(),
                code: c.talk.as_ref().map(|t| t.code.clone()).unwrap_or_default(),
                started: c.talk.as_ref().map(|t| t.started),
            },
        }
    }

    fn changed(&mut self) {
        self.shared.busy.store(
            self.conn.as_ref().is_some_and(|c| c.talk.is_some()),
            Ordering::Relaxed,
        );
        (self.emit)(Event::Call(self.view()));
    }

    fn emit_invites(&self) {
        let mut list: Vec<Invite> = self
            .invites
            .iter()
            .map(|(a, i)| Invite {
                name: i.name.clone(),
                address: *a,
            })
            .collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        (self.emit)(Event::Invites(list));
    }

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::Connect { address, name } => {
                if self.socket.is_none() {
                    return;
                }
                let remote = SocketAddr::V4(SocketAddrV4::new(address, VOICE_PORT));
                if self.conn.as_ref().is_some_and(|c| c.remote == remote) {
                    return;
                }
                self.disconnect();
                let Ok(eph) = Ephemeral::generate() else {
                    return;
                };
                log::info!("connexion à {remote}");
                // L'autre est déjà connecté à nous : on le rejoint aussitôt.
                let invite = self.invites.remove(&address);
                let name = invite
                    .as_ref()
                    .map(|i| i.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or(name);
                self.conn = Some(Conn {
                    remote,
                    name,
                    eph,
                    last_hello: None,
                    talk: None,
                });
                self.send_hello();
                if let Some(i) = invite {
                    self.establish(i.key);
                    self.emit_invites();
                }
                self.changed();
            }
            Command::Disconnect => self.disconnect(),
            Command::SetDevices { input, output } => {
                let changed = input != self.input || output != self.output;
                self.input = input;
                self.output = output;
                if changed {
                    self.restart_audio();
                }
            }
            Command::Shutdown => {}
        }
    }

    fn disconnect(&mut self) {
        let Some(c) = self.conn.take() else { return };
        match &c.talk {
            Some(t) => {
                // Déconnexion chiffrée : trois envois contre les pertes.
                let (call, sealer) = (t.call, t.sealer.clone());
                for _ in 0..3 {
                    self.send_inner(&Inner::Bye, c.remote, call, &sealer);
                }
            }
            None => {
                for _ in 0..2 {
                    self.send(&Outer::Leave, c.remote);
                }
            }
        }
        log::info!("déconnecté de {}", c.remote);
        drop(c); // arrête l'audio
        self.after_talk_end();
        self.changed();
    }

    fn after_talk_end(&mut self) {
        if let Ok(mut m) = self.shared.metrics.lock() {
            *m = None;
        }
        (self.emit)(Event::Latency(None));
    }

    /// Les deux sont connectés : session chiffrée et audio.
    fn establish(&mut self, their_key: [u8; 32]) {
        let Some(c) = &mut self.conn else { return };
        let session = match Session::between(&c.eph, their_key) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("clé refusée ({}) : {e}", c.remote);
                return;
            }
        };
        let call = session.call();
        let (sealer, opener, code) = session.split();
        let now = Instant::now();
        log::info!("conversation établie avec {} (code {code})", c.remote);
        c.talk = Some(Box::new(Talk {
            call,
            their_key,
            opener,
            sealer: Arc::new(Mutex::new(sealer)),
            engine: None,
            playback: None,
            code,
            started: now,
            last_rx: now,
            last_ping: now,
        }));
        self.restart_audio();
        self.changed();
    }

    /// Retour à l'attente (l'autre est parti) : on garde notre connexion.
    fn back_to_waiting(&mut self, notice: impl FnOnce(String) -> Notice) {
        let Some(c) = &mut self.conn else { return };
        if c.talk.take().is_none() {
            return;
        }
        let name = c.name.clone();
        // Nouvelle clé : l'ancienne session ne peut plus servir.
        if let Ok(eph) = Ephemeral::generate() {
            c.eph = eph;
        }
        c.last_hello = None;
        self.after_talk_end();
        (self.emit)(Event::Notice(notice(name)));
        self.changed();
    }

    fn restart_audio(&mut self) {
        let Some(c) = &mut self.conn else { return };
        let remote = c.remote;
        let Some(t) = &mut c.talk else { return };
        t.engine = None;
        t.playback = None;
        let Some(socket) = self.socket.as_ref().and_then(|s| s.try_clone().ok()) else {
            return;
        };
        let link = Link {
            socket,
            remote,
            call: t.call,
            sealer: t.sealer.clone(),
        };
        let capture_fixed = self.capture_fixed;
        match Engine::start(
            &self.input,
            &self.output,
            capture_fixed,
            self.shared.controls.clone(),
            link,
        ) {
            Ok((engine, playback)) => {
                if let Ok(mut m) = self.shared.metrics.lock() {
                    *m = Some(engine.metrics().clone());
                }
                t.engine = Some(engine);
                t.playback = Some(playback);
            }
            Err(e) => {
                log::error!("audio impossible : {e}");
                (self.emit)(Event::Notice(Notice::Audio(e)));
                self.disconnect();
            }
        }
    }

    fn packet(&mut self, buf: &[u8], from: SocketAddr) {
        let Some(msg) = Outer::decode(buf) else {
            return;
        };
        let SocketAddr::V4(from4) = from else { return };
        let now = Instant::now();
        match msg {
            Outer::Announce { .. } => {}
            Outer::Hello { name, key } => {
                let ours = self.conn.as_ref().is_some_and(|c| c.remote == from);
                if !ours {
                    // Quelqu'un se connecte à nous : « veut te parler ».
                    let new = !self.invites.contains_key(from4.ip());
                    self.invites.insert(
                        *from4.ip(),
                        InviteState {
                            name: if name.is_empty() {
                                from4.ip().to_string()
                            } else {
                                name.to_string()
                            },
                            key,
                            last: now,
                        },
                    );
                    if new {
                        log::info!("{from} se connecte à nous");
                        self.emit_invites();
                    }
                    return;
                }
                let Some(c) = &mut self.conn else { return };
                if !name.is_empty() && c.name != name {
                    c.name = name.to_string();
                    (self.emit)(Event::Call(self.view()));
                }
                let Some(c) = &mut self.conn else { return };
                match &c.talk {
                    // Il n'a pas encore reçu notre Hello : on le renvoie.
                    Some(t) if t.their_key == key => {
                        if c.last_hello
                            .is_none_or(|t| now.duration_since(t) > Duration::from_millis(300))
                        {
                            self.send_hello();
                        }
                    }
                    // Il s'est reconnecté (nouvelle clé) : nouvelle session.
                    Some(_) => {
                        log::info!("{from} s'est reconnecté");
                        self.send_hello();
                        self.establish(key);
                    }
                    None => {
                        self.send_hello();
                        self.establish(key);
                    }
                }
            }
            Outer::Leave => {
                if self.invites.remove(from4.ip()).is_some() {
                    self.emit_invites();
                }
            }
            Outer::Secure { call, seq, sealed } => {
                let Some(c) = &mut self.conn else { return };
                if from != c.remote {
                    return;
                }
                let remote = c.remote;
                let Some(t) = &mut c.talk else { return };
                if !t.opener.open(call, seq, sealed, &mut self.plain) {
                    return;
                }
                t.last_rx = now;
                if let Some(rest) = is_voice(&self.plain) {
                    let mut pkt = Packet {
                        seq,
                        samples: [0; FRAME],
                        at: now,
                        voice: true,
                    };
                    if decode_voice(rest, &mut pkt.samples).is_some()
                        && let Some(p) = t.playback.as_mut()
                        && p.push(pkt).is_err()
                        && let Some(e) = &t.engine
                    {
                        Metrics::add(&e.metrics().queue_dropped, 1);
                    }
                    return;
                }
                // Ce numéro n'est pas de la voix : le tampon de lecture le saute.
                if let Some(p) = t.playback.as_mut() {
                    let _ = p.push(Packet::skip(seq, now));
                }
                match Inner::decode(&self.plain) {
                    Some(Inner::Bye) => {
                        log::info!("{remote} s'est déconnecté");
                        self.back_to_waiting(Notice::Left);
                    }
                    Some(Inner::Ping(stamp)) => {
                        let (call, sealer) = (t.call, t.sealer.clone());
                        self.send_inner(&Inner::Pong(stamp), remote, call, &sealer);
                    }
                    Some(Inner::Pong(stamp)) => {
                        let now_us = self.base.elapsed().as_micros() as u64;
                        if let Some(rtt) = now_us.checked_sub(stamp) {
                            (self.emit)(Event::Latency(Some((rtt / 100) as u32)));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn timers(&mut self) {
        let now = Instant::now();
        let before = self.invites.len();
        self.invites
            .retain(|_, i| now.duration_since(i.last) < INVITE_EXPIRY);
        if self.invites.len() != before {
            self.emit_invites();
        }
        let Some(c) = &mut self.conn else { return };
        match &mut c.talk {
            None => {
                if c.last_hello
                    .is_none_or(|t| now.duration_since(t) >= HELLO_EVERY)
                {
                    self.send_hello();
                }
            }
            Some(t) => {
                if t.engine.as_ref().is_some_and(Engine::capture_starved) {
                    log::warn!(
                        "le micro ne suit pas avec un tampon de 10 ms : réouverture avec le tampon du pilote"
                    );
                    self.capture_fixed = false;
                    self.restart_audio();
                    return;
                }
                if now.duration_since(t.last_rx) > LOST_AFTER {
                    log::warn!("plus rien reçu de {} : en attente", c.remote);
                    self.back_to_waiting(Notice::Lost);
                    return;
                }
                if now.duration_since(t.last_ping) >= Duration::from_secs(1) {
                    t.last_ping = now;
                    let (remote, call, sealer) = (c.remote, t.call, t.sealer.clone());
                    let stamp = self.base.elapsed().as_micros() as u64;
                    self.send_inner(&Inner::Ping(stamp), remote, call, &sealer);
                }
            }
        }
    }
}
