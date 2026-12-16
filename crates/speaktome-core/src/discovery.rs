//! Ordinateurs SpeakToMe vus sur le réseau local.
//!
//! Chaque instance annonce son nom toutes les 2 s (diffusion UDP). Une
//! machine non entendue depuis 6 s disparaît de la liste.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

/// Intervalle entre deux annonces.
pub const ANNOUNCE_EVERY: Duration = Duration::from_secs(2);
/// Au-delà, une machine est considérée absente.
pub const EXPIRY: Duration = Duration::from_secs(6);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: u64,
    pub name: String,
    pub address: Ipv4Addr,
    pub busy: bool,
}

#[derive(Default, Debug)]
pub struct PeerTable {
    peers: HashMap<u64, (Peer, Instant)>,
}

impl PeerTable {
    /// Note une annonce reçue ; renvoie vrai si la liste visible change.
    pub fn seen(&mut self, peer: Peer, now: Instant) -> bool {
        // Une même adresse ne garde qu'une entrée (redémarrage de l'autre côté).
        let before = self.peers.len();
        self.peers
            .retain(|id, (p, _)| *id == peer.id || p.address != peer.address);
        let changed =
            self.peers.len() != before || self.peers.get(&peer.id).is_none_or(|(p, _)| *p != peer);
        self.peers.insert(peer.id, (peer, now));
        changed
    }

    /// Retire les machines muettes ; renvoie vrai si la liste change.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.peers.len();
        self.peers
            .retain(|_, (_, t)| now.saturating_duration_since(*t) < EXPIRY);
        self.peers.len() != before
    }

    /// Machines présentes, triées par nom.
    pub fn list(&self) -> Vec<Peer> {
        let mut v: Vec<Peer> = self.peers.values().map(|(p, _)| p.clone()).collect();
        v.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.address.cmp(&b.address))
        });
        v
    }

    /// Une machine a-t-elle annoncé cette adresse récemment ?
    pub fn is_present(&self, address: Ipv4Addr, now: Instant) -> bool {
        self.peers
            .values()
            .any(|(p, t)| p.address == address && now.saturating_duration_since(*t) < EXPIRY)
    }

    pub fn name_of(&self, address: Ipv4Addr) -> Option<String> {
        self.peers
            .values()
            .find(|(p, _)| p.address == address)
            .map(|(p, _)| p.name.clone())
    }
}

/// Adresse IPv4 saisie à la main : privée ou locale seulement.
pub fn parse_lan_address(text: &str) -> Option<Ipv4Addr> {
    let ip: Ipv4Addr = text.trim().parse().ok()?;
    (ip.is_private() || ip.is_link_local() || ip.is_loopback() || is_cgnat(ip)).then_some(ip)
}

/// 100.64.0.0/10 (Tailscale, réseaux d'opérateur) : utile pour un VPN.
fn is_cgnat(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(id: u64, name: &str, last: u8) -> Peer {
        Peer {
            id,
            name: name.into(),
            address: Ipv4Addr::new(192, 168, 1, last),
            busy: false,
        }
    }

    #[test]
    fn apparition_et_expiration() {
        let t = Instant::now();
        let mut table = PeerTable::default();
        assert!(table.seen(peer(1, "bureau", 10), t));
        assert!(!table.seen(peer(1, "bureau", 10), t + Duration::from_secs(1)));
        assert!(table.seen(peer(2, "Atelier", 11), t));
        assert_eq!(table.list()[0].name, "Atelier");
        assert!(table.is_present(Ipv4Addr::new(192, 168, 1, 10), t));
        assert!(table.expire(t + Duration::from_secs(7)));
        assert!(table.list().is_empty());
    }

    #[test]
    fn redemarrage_remplace_l_entree() {
        let t = Instant::now();
        let mut table = PeerTable::default();
        table.seen(peer(1, "bureau", 10), t);
        assert!(table.seen(peer(9, "bureau", 10), t));
        assert_eq!(table.list().len(), 1);
        assert!(table.seen(peer(9, "bureau 2", 10), t));
        assert_eq!(
            table.name_of(Ipv4Addr::new(192, 168, 1, 10)).unwrap(),
            "bureau 2"
        );
    }

    #[test]
    fn adresses_saisies() {
        assert!(parse_lan_address(" 192.168.0.12 ").is_some());
        assert!(parse_lan_address("10.0.0.1").is_some());
        assert!(parse_lan_address("100.100.1.1").is_some());
        assert!(parse_lan_address("8.8.8.8").is_none());
        assert!(parse_lan_address("bureau").is_none());
    }
}
