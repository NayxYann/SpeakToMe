//! Tampon de lecture (« jitter buffer »).
//!
//! Repris du moteur de DuoVoice 1.4.7 et simplifié par des numéros 64 bits
//! (jamais de retour à zéro). Utilisé directement dans la fonction de rappel
//! de la sortie audio : aucune allocation, travail borné.
//!
//! - Remet dans l'ordre les paquets arrivés dans le désordre (fenêtre de 64).
//! - Réserve de départ : 40 ms ; augmentée de 20 ms après chaque coupure
//!   (jusqu'à 180 ms), réduite de 10 ms après 10 s sans problème.
//! - Pertes courtes (≤ 20 ms) masquées par une copie atténuée ; au-delà,
//!   silence et reconstitution de la réserve (jamais de répétition sans fin).
//! - Retard accumulé (pic de charge) : les trames trop anciennes sont jetées.
//! - Transitions adoucies sur 32 échantillons (pas de clic).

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
}

/// Compteurs de diagnostic, lus sans verrou par l'interface et le journal.
#[derive(Default, Debug)]
pub struct Metrics {
    pub sent: AtomicU64,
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
            "envoyés {} · reçus {} · en retard {} · désordre {} · masqués {} · coupures {} · jetés {} · file pleine {} · micro perdu {} · envoi raté {} · erreurs flux {} · réserve {} ms",
            g(&self.sent),
            g(&self.received),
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
        Metrics::add(&self.metrics.received, 1);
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
        let Some(seq) = self.expected else { return };
        if self.now.saturating_duration_since(self.stable_since) >= Duration::from_secs(10)
            && self.reserve > MIN_RESERVE
        {
            self.reserve -= 1;
            self.stable_since = self.now;
            if self.held > self.reserve + 1 {
                self.trim_before(seq + 1);
            }
            self.metrics
                .reserve
                .store(self.reserve as u64, Ordering::Relaxed);
        }
        if self.held > self.reserve + 8
            && let Some(h) = self.highest
        {
            self.trim_before(h.saturating_sub(self.reserve as u64 - 1));
        }
        let Some(seq) = self.expected else { return };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(seq: u64, at: Instant) -> Packet {
        Packet {
            seq,
            samples: [(seq as i16 + 1) * 100; FRAME],
            at,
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
        // 30 trames d'un coup (pic de charge) : on ne garde que la fin.
        for seq in 0..30 {
            j.push(packet(seq, t), t);
        }
        play(&mut j);
        assert!(m.trimmed.load(Ordering::Relaxed) > 0);
        assert!(j.held <= j.reserve + 1);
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
