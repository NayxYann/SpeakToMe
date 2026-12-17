//! Cadence d'envoi des trames de voix.
//!
//! Le micro arrive parfois par gros blocs (PulseAudio : jusqu'à ~350 ms) ;
//! tout envoyer d'un coup ferait arriver des rafales chez l'autre, dont le
//! tampon de lecture couperait. On envoie donc au rythme du temps réel :
//! un **crédit** d'une trame s'accumule toutes les 10 ms.
//!
//! Le crédit se calcule sur le temps écoulé, pas sur le nombre de réveils :
//! sous Windows, une pause de 10 ms dure souvent ~15,6 ms (granularité de
//! l'horloge). La version 0.2 envoyait une trame par réveil : elle prenait du
//! retard, la file du micro débordait et des morceaux de voix étaient jetés
//! (petites coupures). Ici, un réveil tardif envoie toutes les trames dues.

use std::time::{Duration, Instant};

/// Trames d'avance au-delà desquelles on rattrape sans attendre le crédit.
pub const CATCH_UP: usize = 6;

#[derive(Debug, Clone)]
pub struct Pacer {
    period: Duration,
    /// Trames qu'on peut envoyer tout de suite.
    credit: f64,
    /// Plafond du crédit : rafale la plus longue permise.
    burst: f64,
    last: Instant,
}

impl Pacer {
    /// `period` : durée d'une trame ; `burst` : trames d'avance au plus.
    pub fn new(now: Instant, period: Duration, burst: u32) -> Self {
        Self {
            period,
            credit: 1.0,
            burst: f64::from(burst.max(1)),
            last: now,
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        self.credit =
            (self.credit + elapsed.as_secs_f64() / self.period.as_secs_f64()).min(self.burst);
    }

    /// Une trame peut-elle partir maintenant ? (consomme le crédit)
    /// `backlog` : trames en attente au-delà d'un bloc normal du pilote ; s'il
    /// grossit (horloge du micro un peu plus rapide), on rattrape sans attendre.
    pub fn try_send(&mut self, now: Instant, backlog: usize) -> bool {
        self.try_send_kind(now, backlog).is_some()
    }

    /// Comme `try_send` ; `Some(true)` si c'est un envoi de rattrapage.
    pub fn try_send_kind(&mut self, now: Instant, backlog: usize) -> Option<bool> {
        self.refill(now);
        if self.credit >= 1.0 {
            self.credit -= 1.0;
            Some(false)
        } else {
            (backlog > CATCH_UP).then_some(true)
        }
    }

    /// Attente avant la prochaine trame permise.
    pub fn wait(&self) -> Duration {
        let missing = (1.0 - self.credit).max(0.0);
        self.period.mul_f64(missing).max(Duration::from_millis(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simule l'envoi : micro régulier (une trame / 10 ms), fil d'envoi qui se
    /// réveille seulement par paliers de `tick` (horloge de Windows).
    fn simulate(tick: Duration, seconds: u64) -> (u64, u64, usize) {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, Duration::from_millis(10), 4);
        let (mut produced, mut sent, mut max_backlog) = (0u64, 0u64, 0usize);
        let mut now = t0;
        while now.duration_since(t0) < Duration::from_secs(seconds) {
            now += tick;
            produced = now.duration_since(t0).as_millis() as u64 / 10;
            let mut backlog = (produced - sent) as usize;
            max_backlog = max_backlog.max(backlog);
            while backlog > 0 && pacer.try_send(now, backlog) {
                sent += 1;
                backlog -= 1;
            }
        }
        (produced, sent, max_backlog)
    }

    #[test]
    fn suit_le_temps_reel_meme_avec_l_horloge_de_windows() {
        // Réveils toutes les 15,6 ms au lieu de 10 : aucune trame ne s'accumule.
        let (produced, sent, max_backlog) = simulate(Duration::from_micros(15_625), 60);
        assert!(produced - sent <= 2, "retard : {} trames", produced - sent);
        assert!(max_backlog <= 3, "file maximale : {max_backlog}");
        // Réveils précis (Linux) : pareil.
        let (produced, sent, _) = simulate(Duration::from_millis(1), 60);
        assert!(produced - sent <= 1);
    }

    #[test]
    fn gros_bloc_du_pilote_lisse() {
        // 35 trames arrivent d'un coup : pas plus de 4 partent aussitôt.
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, Duration::from_millis(10), 4);
        let mut sent = 0;
        while sent < 35 && pacer.try_send(t0, 0) {
            sent += 1;
        }
        assert!(sent <= 4, "{sent}");
        // Puis une trame toutes les 10 ms.
        assert!(!pacer.try_send(t0 + Duration::from_millis(5), 0));
        assert!(pacer.try_send(t0 + Duration::from_millis(10), 0));
        assert!(pacer.wait() >= Duration::from_millis(1));
    }

    #[test]
    fn rattrape_un_micro_un_peu_rapide() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(t0, Duration::from_millis(10), 4);
        while pacer.try_send(t0, 0) {}
        // Plus de crédit, mais 7 trames de trop en attente : on rattrape.
        assert!(pacer.try_send(t0, 7));
    }
}
