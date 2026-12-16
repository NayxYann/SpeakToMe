//! Chiffrement des appels.
//!
//! - Chaque connexion crée une paire de clés X25519 **éphémère** des deux côtés
//!   (rien n'est gardé sur le disque, rien à configurer).
//! - Le secret partagé passe par HKDF-SHA256 pour donner une clé par sens
//!   (a → b, b → a) et un **code de vérification** à
//!   6 chiffres. Les deux écrans affichent le même code : s'il diffère,
//!   quelqu'un s'est interposé sur le réseau.
//! - Chaque paquet est chiffré et authentifié avec ChaCha20-Poly1305 ; le
//!   numéro de paquet sert de nonce (jamais réutilisé : un compteur par sens)
//!   et l'en-tête est authentifié. Un paquet rejoué est refusé.

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::protocol::secure_header;
use crate::{Error, Result};

/// Octets aléatoires du système.
pub fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|_| Error::Random)?;
    Ok(b)
}

/// Nombre aléatoire (identifiant d'appel, d'instance).
pub fn random_u64() -> Result<u64> {
    random_bytes::<8>().map(u64::from_be_bytes)
}

/// Clé éphémère d'une connexion (gardée en mémoire seulement).
pub struct Ephemeral {
    secret: StaticSecret,
    public: [u8; 32],
}

impl Ephemeral {
    pub fn generate() -> Result<Self> {
        let secret = StaticSecret::from(random_bytes::<32>()?);
        let public = PublicKey::from(&secret).to_bytes();
        Ok(Self { secret, public })
    }

    pub fn public(&self) -> [u8; 32] {
        self.public
    }
}

/// Fenêtre anti-rejeu : accepte un paquet une seule fois, même arrivé dans
/// le désordre, dans la limite des 128 derniers numéros.
#[derive(Default, Debug, Clone)]
pub struct ReplayWindow {
    highest: Option<u64>,
    seen: u128,
}

impl ReplayWindow {
    /// Vrai si `seq` est nouveau (et le note comme vu).
    pub fn accept(&mut self, seq: u64) -> bool {
        let Some(high) = self.highest else {
            self.highest = Some(seq);
            self.seen = 1;
            return true;
        };
        if seq > high {
            let shift = seq - high;
            self.seen = if shift >= 128 { 0 } else { self.seen << shift };
            self.seen |= 1;
            self.highest = Some(seq);
            return true;
        }
        let back = high - seq;
        if back >= 128 {
            return false;
        }
        let bit = 1u128 << back;
        if self.seen & bit != 0 {
            return false;
        }
        self.seen |= bit;
        true
    }
}

/// Session chiffrée d'un appel : un sens d'envoi, un sens de réception.
pub struct Session {
    sealer: Sealer,
    opener: Opener,
    code: String,
}

/// Chiffrement des paquets envoyés.
pub struct Sealer {
    call: u64,
    cipher: ChaCha20Poly1305,
    next_seq: u64,
}

/// Déchiffrement des paquets reçus.
pub struct Opener {
    call: u64,
    cipher: ChaCha20Poly1305,
    replay: ReplayWindow,
}

fn nonce(seq: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&seq.to_be_bytes());
    Nonce::from(n)
}

impl Session {
    /// Établit la session entre deux clés éphémères. Les deux côtés
    /// obtiennent la même session sans rôle convenu à l'avance : la plus
    /// petite clé publique tient le rôle « a ».
    pub fn between(mine: &Ephemeral, theirs: [u8; 32]) -> Result<Self> {
        let first = mine.public < theirs;
        let (lo, hi) = if first {
            (mine.public, theirs)
        } else {
            (theirs, mine.public)
        };
        let mut id = [0u8; 8];
        for (i, b) in id.iter_mut().enumerate() {
            *b = lo[i] ^ hi[i].rotate_left(3);
        }
        Self::new(mine, theirs, u64::from_be_bytes(id), first)
    }

    /// Établit la session. `caller` : vrai du côté qui tient le rôle « a ».
    pub fn new(mine: &Ephemeral, theirs: [u8; 32], call: u64, caller: bool) -> Result<Self> {
        let their_key = PublicKey::from(theirs);
        let shared = mine.secret.diffie_hellman(&their_key);
        // Une clé « de faible ordre » donnerait un secret connu de tous.
        if !shared.was_contributory() {
            return Err(Error::BadKey);
        }
        let (caller_pub, callee_pub) = if caller {
            (mine.public, theirs)
        } else {
            (theirs, mine.public)
        };
        let mut info = Vec::with_capacity(64);
        info.extend_from_slice(&caller_pub);
        info.extend_from_slice(&callee_pub);
        let hk = Hkdf::<Sha256>::new(Some(&call.to_be_bytes()), shared.as_bytes());
        let derive = |label: &[u8]| -> Result<[u8; 32]> {
            let mut okm = [0u8; 32];
            let mut full = label.to_vec();
            full.extend_from_slice(&info);
            hk.expand(&full, &mut okm).map_err(|_| Error::BadKey)?;
            Ok(okm)
        };
        let to_callee = derive(b"speaktome v1 a>b")?;
        let to_caller = derive(b"speaktome v1 b>a")?;
        let code_bytes = derive(b"speaktome v1 code")?;
        let (send, recv) = if caller {
            (to_callee, to_caller)
        } else {
            (to_caller, to_callee)
        };
        let n = u32::from_be_bytes([code_bytes[0], code_bytes[1], code_bytes[2], code_bytes[3]])
            % 1_000_000;
        Ok(Self {
            sealer: Sealer {
                call,
                cipher: ChaCha20Poly1305::new(&send.into()),
                next_seq: 0,
            },
            opener: Opener {
                call,
                cipher: ChaCha20Poly1305::new(&recv.into()),
                replay: ReplayWindow::default(),
            },
            code: format!("{:03} {:03}", n / 1000, n % 1000),
        })
    }

    pub fn call(&self) -> u64 {
        self.sealer.call
    }

    /// Code de vérification à comparer à voix haute (« 123 456 »).
    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn seal(&mut self, buf: &mut Vec<u8>) -> Result<u64> {
        self.sealer.seal(buf)
    }

    pub fn open(&mut self, call: u64, seq: u64, sealed: &[u8], out: &mut Vec<u8>) -> bool {
        self.opener.open(call, seq, sealed, out)
    }

    /// Sépare l'envoi (fil audio) de la réception (fil réseau).
    pub fn split(self) -> (Sealer, Opener, String) {
        (self.sealer, self.opener, self.code)
    }
}

impl Sealer {
    /// Chiffre `buf` en place (contenu puis étiquette) et renvoie son numéro.
    pub fn seal(&mut self, buf: &mut Vec<u8>) -> Result<u64> {
        let seq = self.next_seq;
        self.next_seq += 1;
        let aad = secure_header(self.call, seq);
        self.cipher
            .encrypt_in_place(&nonce(seq), &aad, buf)
            .map_err(|_| Error::BadKey)?;
        Ok(seq)
    }
}

impl Opener {
    /// Déchiffre un paquet reçu dans `out` : vrai s'il est authentique,
    /// destiné à cet appel et jamais vu.
    pub fn open(&mut self, call: u64, seq: u64, sealed: &[u8], out: &mut Vec<u8>) -> bool {
        if call != self.call {
            return false;
        }
        out.clear();
        out.extend_from_slice(sealed);
        let aad = secure_header(call, seq);
        if self
            .cipher
            .decrypt_in_place(&nonce(seq), &aad, out)
            .is_err()
        {
            return false;
        }
        // Le rejeu est vérifié après l'authentification : un faux paquet ne
        // peut pas faire avancer la fenêtre.
        self.replay.accept(seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Session, Session) {
        let a = Ephemeral::generate().unwrap();
        let b = Ephemeral::generate().unwrap();
        let (pa, pb) = (a.public(), b.public());
        (
            Session::new(&a, pb, 77, true).unwrap(),
            Session::new(&b, pa, 77, false).unwrap(),
        )
    }

    #[test]
    fn meme_code_des_deux_cotes() {
        let (a, b) = pair();
        assert_eq!(a.code(), b.code());
        assert_eq!(a.code().len(), 7);
    }

    #[test]
    fn chiffre_dans_les_deux_sens() {
        let (mut a, mut b) = pair();
        let mut buf = b"bonjour".to_vec();
        let seq = a.seal(&mut buf).unwrap();
        assert_ne!(&buf[..7], b"bonjour");
        let mut out = Vec::new();
        assert!(b.open(77, seq, &buf, &mut out));
        assert_eq!(out, b"bonjour");
        // Rejeu refusé.
        assert!(!b.open(77, seq, &buf, &mut out));
        // Dans l'autre sens, la clé est différente.
        let mut back = b"salut".to_vec();
        let s2 = b.seal(&mut back).unwrap();
        assert!(!b.open(77, s2, &back, &mut out));
        assert!(a.open(77, s2, &back, &mut out));
    }

    #[test]
    fn falsification_refusee() {
        let (mut a, mut b) = pair();
        let mut buf = b"voix".to_vec();
        let seq = a.seal(&mut buf).unwrap();
        let mut out = Vec::new();
        let mut bad = buf.clone();
        bad[0] ^= 1;
        assert!(!b.open(77, seq, &bad, &mut out));
        // Autre numéro ou autre appel : l'en-tête est authentifié.
        assert!(!b.open(77, seq + 1, &buf, &mut out));
        assert!(!b.open(78, seq, &buf, &mut out));
        assert!(b.open(77, seq, &buf, &mut out));
    }

    #[test]
    fn interposition_visible_au_code() {
        // Un intermédiaire qui remplace les clés obtient des codes différents.
        let a = Ephemeral::generate().unwrap();
        let m1 = Ephemeral::generate().unwrap();
        let m2 = Ephemeral::generate().unwrap();
        let b = Ephemeral::generate().unwrap();
        let (pa, pb, pm1, pm2) = (a.public(), b.public(), m1.public(), m2.public());
        let sa = Session::new(&a, pm1, 5, true).unwrap();
        let sb = Session::new(&b, pm2, 5, false).unwrap();
        let _ = (pa, pb);
        assert_ne!(sa.code(), sb.code());
    }

    #[test]
    fn cle_nulle_refusee() {
        let a = Ephemeral::generate().unwrap();
        assert!(Session::new(&a, [0; 32], 1, true).is_err());
    }

    #[test]
    fn sans_role_convenu() {
        // Chacun se connecte de son côté : même session des deux côtés.
        let a = Ephemeral::generate().unwrap();
        let b = Ephemeral::generate().unwrap();
        let (pa, pb) = (a.public(), b.public());
        let mut sa = Session::between(&a, pb).unwrap();
        let mut sb = Session::between(&b, pa).unwrap();
        assert_eq!(sa.call(), sb.call());
        assert_eq!(sa.code(), sb.code());
        let mut buf = b"ok".to_vec();
        let seq = sb.seal(&mut buf).unwrap();
        let mut out = Vec::new();
        assert!(sa.open(sb.call(), seq, &buf, &mut out));
        // La même clé éphémère resert si l'autre se reconnecte.
        let c = Ephemeral::generate().unwrap();
        assert!(Session::between(&a, c.public()).is_ok());
    }

    #[test]
    fn fenetre_anti_rejeu() {
        let mut w = ReplayWindow::default();
        assert!(w.accept(10));
        assert!(w.accept(12));
        assert!(w.accept(11)); // désordre accepté
        assert!(!w.accept(11));
        assert!(!w.accept(10));
        assert!(w.accept(500));
        assert!(!w.accept(300)); // trop ancien
        assert!(w.accept(400));
    }
}
