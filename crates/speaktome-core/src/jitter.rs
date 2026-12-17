//! Tampon de lecture (« jitter buffer »).
//!
//! Repris du moteur de DuoVoice 1.4.7 et simplifié par des numéros 64 bits
//! (jamais de retour à zéro). Utilisé directement dans la fonction de rappel
//! de la sortie audio : aucune allocation, travail borné.
//!
//! - Remet dans l'ordre les paquets arrivés dans le désordre (fenêtre de 64).
//! - Réserve de départ : 40 ms ; augmentée de 20 ms après chaque coupure
//!   (jusqu'à 180 ms), réduite de 10 ms après 10 s sans problème. La trame en
//!   trop n'est jetée que lorsqu'elle est **silencieuse** (pause entre deux
//!   phrases) : jamais au milieu d'un mot (DuoVoice coupait 10 ms de voix).
//! - Pertes courtes (≤ 20 ms) masquées par une copie atténuée ; au-delà,
//!   silence et reconstitution de la réserve (jamais de répétition sans fin).
//! - Retard accumulé : les trames en trop ne sont jetées que si l'excès **dure**
//!   plus d'une seconde. Une sortie audio qui marque une pause puis rattrape
//!   (fréquent sous Windows et PulseAudio) n'est pas du retard : jeter ces
//!   trames vidait ensuite le tampon (micro-coupures de la 0.2).
//! - Transitions adoucies sur 32 échantillons (pas de clic).
//! - Les numéros pris par les messages qui ne sont pas de la voix (latence,
//!   micro coupé) sont annoncés au tampon et sautés sans trou. Avant la 0.3,
//!   le tampon les attendait : deux trames masquées toutes les ~2,5 s, les
//!   petites coupures pendant qu'on parle.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::{FRAME, Frame};

/// Taille de la fenêtre de remise en ordre, en paquets.
pub const CAPACITY: usize = 64;
const MIN_RESERVE: usize = 4;
const MAX_RESERVE: usize = 18;

/// Paquet de voix reçu, prêt pour le tampon.
#[derive(Clone, Copy)]
pub struct Packet {
    pub seq: u64,
    pub samples: Frame,
    pub at: Instant,
    /// Faux : ce numéro a servi à autre chose que la voix ; à sauter.
    pub voice: bool,
}

impl Packet {
    /// Numéro utilisé par un message qui n'est pas de la voix.
    pub fn skip(seq: u64, at: Instant) -> Self {
        Self {
            seq,
            samples: [0; FRAME],
            at,
            voice: false,
        }
    }
}

/// Compteurs de diagnostic, lus sans verrou par l'interface et le journal.
#[derive(Default, Debug)]
pub struct Metrics {
    pub sent: AtomicU64,
    /// Trames envoyées en rattrapage (file du micro trop longue).
    pub catchup: AtomicU64,
    /// Rattrapages du retard côté lecture (trames jetées d'un coup).
    pub backlog_trims: AtomicU64,
    pub received: AtomicU64,
    pub late: AtomicU64,
    pub reordered: AtomicU64,
    pub concealed: AtomicU64,
    pub underruns: AtomicU64,
    pub trimmed: AtomicU64,
    pub queue_dropped: AtomicU64,
    pub capture_dropped: AtomicU64,
    pub send_failed: AtomicU64,
    pub stream_errors: AtomicU64,
    /// Réserve actuelle, en trames de 10 ms.
    pub reserve: AtomicU64,
}

impl Metrics {
    pub fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Ordering::Relaxed);
    }

    /// Résumé lisible pour le journal.
    pub fn summary(&self) -> String {
        let g = |c: &AtomicU64| c.load(Ordering::Relaxed);
        format!(
            "envoyés {} (rattrapage {}) · reçus {} · rattrapages lecture {} · en retard {} · désordre {} · masqués {} · coupures {} · jetés {} · file pleine {} · micro perdu {} · envoi raté {} · erreurs flux {} · réserve {} ms",
            g(&self.sent),
            g(&self.catchup),
            g(&self.received),
            g(&self.backlog_trims),
            g(&self.late),
            g(&self.reordered),
            g(&self.concealed),
            g(&self.underruns),
            g(&self.trimmed),
            g(&self.queue_dropped),
            g(&self.capture_dropped),
            g(&self.send_failed),
            g(&self.stream_errors),
            g(&self.reserve) * 10,
        )
    }
}

pub struct Jitter {
    /// Sur le tas : 64 trames, trop gros pour être copié sur la pile.
    slots: Box<[Option<Packet>; CAPACITY]>,
    expected: Option<u64>,
    highest: Option<u64>,
    held: usize,
    /// Trames en trop à retirer, pendant un silence (réserve réduite).
    shrink: usize,
    /// Depuis quand le tampon dépasse nettement la réserve.
    excess_since: Option<Instant>,
    ready: bool,
    played: bool,
    reserve: usize,
    missing: usize,
    cursor: usize,
    current: Frame,
    previous: Frame,
    last_sample: i16,
    smooth_next: bool,
    last_arrival: Option<Instant>,
    stable_since: Instant,
    now: Instant,
    metrics: Arc<Metrics>,
}

impl Jitter {
    pub fn new(metrics: Arc<Metrics>) -> Self {
        let now = Instant::now();
        metrics.reserve.store(MIN_RESERVE as u64, Ordering::Relaxed);
        Self {
            slots: Box::new([None; CAPACITY]),
            expected: None,
            highest: None,
            held: 0,
            shrink: 0,
            excess_since: None,
            ready: false,
            played: false,
            reserve: MIN_RESERVE,
            missing: 0,
            cursor: FRAME,
            current: [0; FRAME],
            previous: [0; FRAME],
            last_sample: 0,
            smooth_next: true,
            last_arrival: None,
            stable_since: now,
            now,
            metrics,
        }
    }

    /// Réserve actuelle, en millisecondes.
    pub fn reserve_ms(&self) -> usize {
        self.reserve * 10
    }

    fn reset(&mut self, seq: u64) {
        self.slots.fill(None);
        self.expected = Some(seq);
        self.highest = None;
        self.held = 0;
        self.shrink = 0;
        self.excess_since = None;
        self.ready = false;
        self.played = false;
        self.missing = 0;
        self.previous = [0; FRAME];
        self.smooth_next = true;
        self.stable_since = self.now;
    }

    /// Ajoute un paquet reçu. `now` : heure actuelle (fournie pour les tests).
    pub fn push(&mut self, packet: Packet, now: Instant) {
        self.now = now;
        // Reprise après un silence (micro coupé) : on repart proprement.
        if self
            .last_arrival
            .is_some_and(|t| packet.at.saturating_duration_since(t) >= Duration::from_millis(500))
        {
            self.reset(packet.seq);
        }
        self.last_arrival = Some(packet.at);
        let expected = *self.expected.get_or_insert(packet.seq);
        if packet.seq < expected {
            if !self.played && expected - packet.seq < CAPACITY as u64 {
                // Arrivé dans le désordre avant la première lecture : on recule.
                self.expected = Some(packet.seq);
            } else {
                Metrics::add(&self.metrics.late, 1);
                return;
            }
        } else if packet.seq - expected >= CAPACITY as u64 {
            // Saut trop grand pour être comblé à temps.
            Metrics::add(&self.metrics.trimmed, self.held as u64);
            self.reset(packet.seq);
            self.reserve = (self.reserve + 2).min(MAX_RESERVE);
        }
        match self.highest {
            Some(h) if packet.seq < h => Metrics::add(&self.metrics.reordered, 1),
            _ => self.highest = Some(packet.seq),
        }
        let index = (packet.seq % CAPACITY as u64) as usize;
        match &self.slots[index] {
            None => self.held += 1,
            Some(old) if old.seq == packet.seq => return, // doublon
            Some(_) => {}
        }
        self.slots[index] = Some(packet);
        if packet.voice {
            Metrics::add(&self.metrics.received, 1);
        }
        self.metrics
            .reserve
            .store(self.reserve as u64, Ordering::Relaxed);
    }

    fn trim_before(&mut self, seq: u64) {
        self.smooth_next = true;
        for slot in self.slots.iter_mut() {
            if slot.as_ref().is_some_and(|p| p.seq < seq) {
                *slot = None;
                self.held -= 1;
                Metrics::add(&self.metrics.trimmed, 1);
            }
        }
        self.expected = Some(seq);
    }

    fn rebuffer(&mut self) {
        self.ready = false;
        self.smooth_next = true;
        self.reserve = (self.reserve + 2).min(MAX_RESERVE);
        self.stable_since = self.now;
        Metrics::add(&self.metrics.underruns, 1);
        self.metrics
            .reserve
            .store(self.reserve as u64, Ordering::Relaxed);
    }

    fn frame(&mut self) {
        self.current = [0; FRAME];
        if !self.ready {
            if self.held < self.reserve {
                return;
            }
            self.ready = true;
            self.missing = 0;
            self.stable_since = self.now;
        }
        if self.expected.is_none() {
            return;
        }
        if self.now.saturating_duration_since(self.stable_since) >= Duration::from_secs(10)
            && self.reserve > MIN_RESERVE
        {
            self.reserve -= 1;
            self.stable_since = self.now;
            if self.held > self.reserve + 1 {
                self.shrink += 1;
            }
            self.metrics
                .reserve
                .store(self.reserve as u64, Ordering::Relaxed);
        }
        if self.held > self.reserve + 8 {
            let since = *self.excess_since.get_or_insert(self.now);
            if self.now.saturating_duration_since(since) >= Duration::from_secs(1)
                && let Some(h) = self.highest
            {
                Metrics::add(&self.metrics.backlog_trims, 1);
                self.trim_before(h.saturating_sub(self.reserve as u64 - 1));
                self.excess_since = None;
            }
        } else {
            self.excess_since = None;
        }
        let Some(mut seq) = self.expected else { return };
        // Numéros qui n'étaient pas de la voix : on passe au suivant, sans trou.
        for _ in 0..CAPACITY {
            let index = (seq % CAPACITY as u64) as usize;
            if self.slots[index]
                .take_if(|p| p.seq == seq && !p.voice)
                .is_none()
            {
                break;
            }
            self.held -= 1;
            // Une perte juste après ne doit pas répéter une vieille trame.
            self.previous = [0; FRAME];
            seq += 1;
            self.expected = Some(seq);
        }
        // Réserve réduite : on retire une trame en trop, seulement si elle est
        // silencieuse et que la suivante est là (aucun trou audible).
        if self.shrink > 0 {
            if self.held <= self.reserve + 1 {
                self.shrink = 0;
            } else {
                let index = (seq % CAPACITY as u64) as usize;
                let next = ((seq + 1) % CAPACITY as u64) as usize;
                let quiet = self.slots[index]
                    .as_ref()
                    .is_some_and(|p| p.seq == seq && is_quiet(&p.samples));
                let has_next = self.slots[next].as_ref().is_some_and(|p| p.seq == seq + 1);
                if quiet && has_next {
                    self.slots[index] = None;
                    self.held -= 1;
                    self.shrink -= 1;
                    Metrics::add(&self.metrics.trimmed, 1);
                    seq += 1;
                    self.expected = Some(seq);
                }
            }
        }
        let index = (seq % CAPACITY as u64) as usize;
        if let Some(p) = self.slots[index].take_if(|p| p.seq == seq) {
            self.held -= 1;
            self.smooth_next |= self.missing > 0;
            self.current = p.samples;
            self.previous = p.samples;
            self.missing = 0;
            self.played = true;
        } else if self.missing < 2 && self.played {
            // Perte courte : copie atténuée, jamais de répétition sans fin.
            self.smooth_next = true;
            self.missing += 1;
            let gain = if self.missing == 1 { 0.6 } else { 0.25 };
            for (out, prev) in self.current.iter_mut().zip(self.previous) {
                *out = (prev as f32 * gain) as i16;
            }
            Metrics::add(&self.metrics.concealed, 1);
        } else {
            if self.held > 0
                && let Some(next) = self.slots.iter().flatten().map(|p| p.seq).min()
            {
                self.trim_before(next);
            }
            self.rebuffer();
            return;
        }
        self.expected = Some(seq + 1);
        if self.smooth_next {
            for i in 0..32 {
                let blend = (i + 1) as f32 / 32.0;
                self.current[i] = (self.last_sample as f32 * (1.0 - blend)
                    + self.current[i] as f32 * blend) as i16;
            }
            self.smooth_next = false;
        }
    }

    /// Échantillon suivant à jouer (48 kHz).
    pub fn next_sample(&mut self) -> i16 {
        if self.cursor == FRAME {
            self.frame();
            self.cursor = 0;
        }
        let s = self.current[self.cursor];
        self.cursor += 1;
        self.last_sample = s;
        s
    }

    /// Met à jour l'heure (appelé au début de chaque rappel audio).
    pub fn tick(&mut self, now: Instant) {
        self.now = now;
    }
}

/// Trame silencieuse : crête sous -38 dBFS (pause, souffle débruité).
fn is_quiet(frame: &Frame) -> bool {
    frame.iter().all(|s| s.unsigned_abs() < 400)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(seq: u64, at: Instant) -> Packet {
        Packet {
            seq,
            samples: [(seq as i16 + 1) * 100; FRAME],
            at,
            voice: true,
        }
    }

    /// Joue une trame et renvoie son dernier échantillon (après le fondu).
    fn play(j: &mut Jitter) -> i16 {
        let mut last = 0;
        for _ in 0..FRAME {
            last = j.next_sample();
        }
        last
    }

    #[test]
    fn attend_la_reserve_puis_joue_dans_l_ordre() {
        let t = Instant::now();
        let mut j = Jitter::new(Arc::default());
        for seq in 0..3 {
            j.push(packet(seq, t), t);
        }
        assert_eq!(play(&mut j), 0, "réserve incomplète : silence");
        j.push(packet(3, t), t);
        for seq in 0..4 {
            assert_eq!(play(&mut j), (seq as i16 + 1) * 100);
        }
    }

    #[test]
    fn remet_dans_l_ordre() {
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        for seq in [1, 0, 3, 2, 4] {
            j.push(packet(seq, t), t);
        }
        for seq in 0..5 {
            assert_eq!(play(&mut j), (seq as i16 + 1) * 100);
        }
        assert!(m.reordered.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn perte_courte_masquee_puis_reprise() {
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        for seq in [0, 1, 2, 3, 5, 6, 7] {
            j.push(packet(seq, t), t);
        }
        for seq in 0..4 {
            assert_eq!(play(&mut j), (seq as i16 + 1) * 100);
        }
        // Trame 4 perdue : copie atténuée de la 3.
        assert_eq!(play(&mut j), (400.0 * 0.6) as i16);
        assert_eq!(play(&mut j), 600);
        assert_eq!(m.concealed.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn longue_coupure_silence_et_reserve_augmentee() {
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        for seq in 0..4 {
            j.push(packet(seq, t), t);
        }
        for _ in 0..4 {
            play(&mut j);
        }
        play(&mut j);
        play(&mut j);
        assert_eq!(play(&mut j), 0, "plus de 20 ms manquantes : silence");
        assert_eq!(m.underruns.load(Ordering::Relaxed), 1);
        assert_eq!(j.reserve_ms(), 60);
    }

    #[test]
    fn paquet_en_retard_et_doublon_ignores() {
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        for seq in 0..4 {
            j.push(packet(seq, t), t);
        }
        for _ in 0..3 {
            play(&mut j);
        }
        j.push(packet(1, t), t);
        assert_eq!(m.late.load(Ordering::Relaxed), 1);
        j.push(packet(3, t), t);
        assert_eq!(m.received.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn retard_accumule_rattrape() {
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        // Retard qui dure : 30 trames d'avance, toujours 30 au bout d'1 s.
        let mut seq = 0;
        for _ in 0..30 {
            j.push(packet(seq, t), t);
            seq += 1;
        }
        let mut now = t;
        for _ in 0..120 {
            now += Duration::from_millis(10);
            j.push(packet(seq, now), now);
            seq += 1;
            j.tick(now);
            play(&mut j);
        }
        assert!(m.trimmed.load(Ordering::Relaxed) > 0);
        assert!(j.held <= j.reserve + 2);
    }

    #[test]
    fn pause_de_la_sortie_sans_coupure() {
        // La sortie s'arrête 150 ms puis rattrape d'un coup (Windows, PulseAudio) :
        // rien ne doit être jeté ni masqué.
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        let mut now = t;
        let mut played = 0u64;
        for step in 0..3000u64 {
            now += Duration::from_millis(10);
            j.push(frame_of(step, true, now), now);
            // Trames que la sortie aurait dû jouer à cet instant.
            let due = step + 1;
            // Toutes les 2 s, la sortie marque une pause de 150 ms.
            if step % 200 >= 15 {
                j.tick(now);
                while played + 4 < due {
                    play(&mut j);
                    played += 1;
                }
            }
        }
        assert_eq!(m.backlog_trims.load(Ordering::Relaxed), 0);
        assert_eq!(m.trimmed.load(Ordering::Relaxed), 0);
        assert_eq!(m.concealed.load(Ordering::Relaxed), 0);
    }

    /// Trame « voix » (forte) ou « silence ».
    fn frame_of(seq: u64, loud: bool, at: Instant) -> Packet {
        Packet {
            seq,
            samples: [if loud { 8000 } else { 50 }; FRAME],
            at,
            voice: true,
        }
    }

    #[test]
    fn numeros_hors_voix_sautes_sans_trou() {
        // Toutes les 100 trames, deux numéros servent à la latence (ping, pong).
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        let mut now = t;
        let mut played = Vec::new();
        for seq in 0..1000u64 {
            now += Duration::from_millis(10);
            if seq % 100 == 98 || seq % 100 == 99 {
                j.push(Packet::skip(seq, now), now);
            } else {
                j.push(frame_of(seq, true, now), now);
                j.tick(now);
                played.push(play(&mut j));
            }
        }
        assert_eq!(
            m.concealed.load(Ordering::Relaxed),
            0,
            "aucune trame masquée"
        );
        assert_eq!(m.underruns.load(Ordering::Relaxed), 0);
        assert!(played[10..].iter().all(|s| *s == 8000), "aucun trou");
    }

    #[test]
    fn reduction_de_reserve_jamais_pendant_la_voix() {
        // Réserve montée à 60 ms, puis 10 s sans problème : elle redescend,
        // mais la trame en trop ne doit pas être prise dans la voix.
        let t = Instant::now();
        let m = Arc::new(Metrics::default());
        let mut j = Jitter::new(m.clone());
        j.reserve = 6;
        let mut seq = 0u64;
        for _ in 0..8 {
            j.push(frame_of(seq, true, t), t);
            seq += 1;
        }
        let mut now = t;
        let mut played = Vec::new();
        // 12 s de voix continue (une trame reçue par trame jouée, 2 d'avance).
        for _ in 0..1200 {
            now += Duration::from_millis(10);
            j.push(frame_of(seq, true, now), now);
            seq += 1;
            j.tick(now);
            played.push(play(&mut j));
        }
        assert_eq!(j.reserve, 5, "la réserve a bien été réduite");
        assert_eq!(m.trimmed.load(Ordering::Relaxed), 0, "aucune voix jetée");
        assert!(played.iter().all(|s| *s == 8000), "aucun trou dans la voix");
        // Arrive une pause : la trame en trop est retirée là, sans trou de voix.
        for i in 0..30 {
            now += Duration::from_millis(10);
            j.push(frame_of(seq, i >= 10, now), now);
            seq += 1;
            j.tick(now);
            play(&mut j);
        }
        assert_eq!(m.trimmed.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn reprise_apres_silence() {
        let t = Instant::now();
        let mut j = Jitter::new(Arc::default());
        for seq in 0..4 {
            j.push(packet(seq, t), t);
        }
        for _ in 0..4 {
            play(&mut j);
        }
        // Micro coupé 2 s puis reprise plus loin : pas de saut compté comme perte.
        let later = t + Duration::from_secs(2);
        for seq in 200..204 {
            j.push(packet(seq, later), later);
        }
        let mut heard = Vec::new();
        for _ in 0..8 {
            heard.push(play(&mut j));
        }
        assert!(heard.contains(&((200i16 + 1) * 100)));
    }
}
