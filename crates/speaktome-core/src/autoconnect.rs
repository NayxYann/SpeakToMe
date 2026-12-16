//! Connexion automatique aux favoris au démarrage (désactivée par défaut).
//!
//! Règles reprises de DuoVoice 1.4.8 :
//! - **priorité à un favori déjà connecté à nous** (ajout de SpeakToMe) : on
//!   le rejoint aussitôt, même si l'on attendait un autre favori ;
//! - sinon, premier favori **présent sur le réseau** (annonce récente), dans
//!   l'ordre d'ajout ; un favori absent n'empêche pas d'essayer les suivants ;
//! - au plus trois essais par adresse, espacés de 5 s puis 15 s (un essai
//!   échoue si le micro ou la sortie ne s'ouvrent pas) ;
//! - toute connexion ou déconnexion manuelle désarme jusqu'au prochain lancement ;
//! - une connexion réussie désarme aussi : on ne change pas de favori ensuite.
//!
//! Comme dans DuoVoice, la voix ne passe que lorsque l'autre ordinateur se
//! connecte aussi (à la main en un clic, ou avec sa propre option).

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const MAX_ATTEMPTS: u8 = 3;
const DELAYS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(15)];

#[derive(Debug, Default)]
pub struct AutoConnect {
    armed: bool,
    attempts: HashMap<Ipv4Addr, (u8, Instant)>,
}

impl AutoConnect {
    pub fn new(enabled: bool) -> Self {
        Self {
            armed: enabled,
            attempts: HashMap::new(),
        }
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    /// Action manuelle, appel réussi, option décochée : plus rien d'automatique.
    pub fn disarm(&mut self) {
        self.armed = false;
        self.attempts.clear();
    }

    /// Favori connecté à nous à rejoindre en priorité (premier dans l'ordre
    /// d'ajout), s'il y en a un et que l'on n'est pas déjà connecté à lui.
    pub fn join(
        &self,
        favorites: &[Ipv4Addr],
        invites: &[Ipv4Addr],
        current: Option<Ipv4Addr>,
    ) -> Option<Ipv4Addr> {
        if !self.armed {
            return None;
        }
        favorites
            .iter()
            .copied()
            .find(|a| invites.contains(a) && Some(*a) != current)
    }

    /// Favori à appeler maintenant, s'il y en a un. `present` dit si une
    /// adresse s'est annoncée récemment (et n'est pas occupée).
    pub fn next(
        &mut self,
        favorites: &[Ipv4Addr],
        present: impl Fn(Ipv4Addr) -> bool,
        now: Instant,
    ) -> Option<Ipv4Addr> {
        if !self.armed {
            return None;
        }
        let pick = favorites.iter().copied().find(|a| {
            present(*a)
                && match self.attempts.get(a) {
                    None => true,
                    Some((n, at)) => *n < MAX_ATTEMPTS && now >= *at,
                }
        })?;
        let n = self.attempts.get(&pick).map_or(0, |(n, _)| *n) + 1;
        // Prochain essai possible si celui-ci échoue.
        let delay = DELAYS[usize::from(n - 1).min(DELAYS.len() - 1)];
        self.attempts.insert(pick, (n, now + delay));
        Some(pick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 168, 1, n)
    }

    #[test]
    fn premier_favori_present() {
        let t = Instant::now();
        let mut a = AutoConnect::new(true);
        let favs = [ip(1), ip(2)];
        assert_eq!(a.next(&favs, |x| x == ip(2), t), Some(ip(2)));
        assert_eq!(a.next(&favs, |x| x == ip(2), t), None, "attend 5 s");
        assert_eq!(
            a.next(&favs, |_| true, t + Duration::from_secs(1)),
            Some(ip(1))
        );
    }

    #[test]
    fn trois_essais_espaces() {
        let t = Instant::now();
        let mut a = AutoConnect::new(true);
        let favs = [ip(1)];
        let ok = |_| true;
        assert!(a.next(&favs, ok, t).is_some());
        assert!(a.next(&favs, ok, t + Duration::from_secs(4)).is_none());
        assert!(a.next(&favs, ok, t + Duration::from_secs(5)).is_some());
        assert!(a.next(&favs, ok, t + Duration::from_secs(19)).is_none());
        assert!(a.next(&favs, ok, t + Duration::from_secs(20)).is_some());
        assert!(a.next(&favs, ok, t + Duration::from_secs(120)).is_none());
    }

    #[test]
    fn favori_connecte_a_nous_en_priorite() {
        let mut a = AutoConnect::new(true);
        let favs = [ip(1), ip(2), ip(3)];
        // En attente du favori 1, le favori 2 se connecte à nous : on le rejoint.
        assert_eq!(a.join(&favs, &[ip(2)], Some(ip(1))), Some(ip(2)));
        // Déjà connecté à lui : rien à faire.
        assert_eq!(a.join(&favs, &[ip(2)], Some(ip(2))), None);
        // Un ordinateur qui n'est pas en favori ne compte pas.
        assert_eq!(a.join(&favs, &[ip(9)], None), None);
        // Premier dans l'ordre d'ajout.
        assert_eq!(a.join(&favs, &[ip(3), ip(2)], None), Some(ip(2)));
        a.disarm();
        assert_eq!(a.join(&favs, &[ip(2)], None), None);
    }

    #[test]
    fn desactive_ou_desarme() {
        let t = Instant::now();
        assert!(
            AutoConnect::new(false)
                .next(&[ip(1)], |_| true, t)
                .is_none()
        );
        let mut a = AutoConnect::new(true);
        a.disarm();
        assert!(!a.armed());
        assert!(a.next(&[ip(1)], |_| true, t).is_none());
    }
}
