//! Format des paquets UDP de SpeakToMe (version 1, en-tête `STM1`).
//!
//! Tout paquet commence par `STM1` puis un octet de type. Les entiers sont
//! en big-endian. Un paquet reçu du réseau n'est jamais cru : toute
//! incohérence (taille, texte invalide, type inconnu) le fait ignorer.
//!
//! En clair : l'annonce sur le réseau local et la connexion (`Hello`), qui
//! ne transporte qu'une clé publique éphémère. Comme dans DuoVoice, chaque
//! côté se connecte à l'autre (à la main ou au démarrage) ; la voix passe dès
//! que les **deux** sont connectés : pas de sonnerie, rien à accepter.
//! Une fois connectés, **tout** passe par [`Outer::Secure`] : la voix, mais
//! aussi la déconnexion et les mesures de latence, si bien qu'un tiers ne
//! peut ni écouter, ni injecter de son, ni couper la conversation.

/// En-tête de tous les paquets.
pub const MAGIC: [u8; 4] = *b"STM1";
/// Longueur maximale d'un nom d'ordinateur, en octets.
pub const MAX_NAME: usize = 48;
/// Taille d'en-tête d'un paquet chiffré : magic, type, appel, numéro.
pub const SECURE_HEADER: usize = 4 + 1 + 8 + 8;

const T_ANNOUNCE: u8 = 1;
const T_HELLO: u8 = 2;
const T_LEAVE: u8 = 3;
const T_SECURE: u8 = 5;

/// Paquet tel qu'il circule sur le réseau.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outer<'a> {
    /// « Je suis là » (diffusion locale toutes les 2 s).
    Announce { id: u64, name: &'a str, busy: bool },
    /// « Je me connecte à toi », avec la clé publique éphémère de la
    /// connexion. Répété chaque seconde tant que l'autre n'a pas répondu.
    Hello { name: &'a str, key: [u8; 32] },
    /// « Je me déconnecte » (avant que la connexion soit établie).
    Leave,
    /// Contenu chiffré et authentifié ([`Inner`]).
    Secure {
        call: u64,
        seq: u64,
        sealed: &'a [u8],
    },
}

fn put_name(out: &mut Vec<u8>, name: &str) {
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    out.push(end as u8);
    out.extend_from_slice(&name.as_bytes()[..end]);
}

struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.buf.len() < n {
            return None;
        }
        let (a, b) = self.buf.split_at(n);
        self.buf = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_be_bytes)
    }
    fn key(&mut self) -> Option<[u8; 32]> {
        self.take(32).and_then(|b| b.try_into().ok())
    }
    fn name(&mut self) -> Option<&'a str> {
        let n = self.u8()? as usize;
        if n > MAX_NAME {
            return None;
        }
        let s = std::str::from_utf8(self.take(n)?).ok()?;
        // Pas de caractères de contrôle dans un nom affiché.
        (!s.chars().any(char::is_control)).then_some(s)
    }
    fn end(&self) -> bool {
        self.buf.is_empty()
    }
}

impl<'a> Outer<'a> {
    /// Écrit le paquet dans `out` (vidé d'abord).
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(&MAGIC);
        match self {
            Outer::Announce { id, name, busy } => {
                out.push(T_ANNOUNCE);
                out.extend_from_slice(&id.to_be_bytes());
                out.push(u8::from(*busy));
                put_name(out, name);
            }
            Outer::Hello { name, key } => {
                out.push(T_HELLO);
                out.extend_from_slice(key);
                put_name(out, name);
            }
            Outer::Leave => out.push(T_LEAVE),
            Outer::Secure { call, seq, sealed } => {
                out.extend_from_slice(&secure_header(*call, *seq)[4..]);
                out.extend_from_slice(sealed);
            }
        }
    }

    /// Lit un paquet ; `None` s'il n'est pas valide.
    pub fn decode(buf: &'a [u8]) -> Option<Self> {
        let mut r = Reader { buf };
        if r.take(4)? != MAGIC {
            return None;
        }
        let msg = match r.u8()? {
            T_ANNOUNCE => {
                let id = r.u64()?;
                let busy = r.u8()? != 0;
                let name = r.name()?;
                Outer::Announce { id, name, busy }
            }
            T_HELLO => {
                let key = r.key()?;
                let name = r.name()?;
                Outer::Hello { name, key }
            }
            T_LEAVE => Outer::Leave,
            T_SECURE => {
                let call = r.u64()?;
                let seq = r.u64()?;
                // Le reste : contenu chiffré + étiquette d'authentification (16 octets).
                let sealed = r.buf;
                if sealed.len() < 17 {
                    return None;
                }
                return Some(Outer::Secure { call, seq, sealed });
            }
            _ => return None,
        };
        r.end().then_some(msg)
    }
}

/// En-tête d'un paquet chiffré : il sert aussi de « données associées »
/// authentifiées (on ne peut pas recoller un contenu sur un autre appel).
pub fn secure_header(call: u64, seq: u64) -> [u8; SECURE_HEADER] {
    let mut h = [0u8; SECURE_HEADER];
    h[..4].copy_from_slice(&MAGIC);
    h[4] = T_SECURE;
    h[5..13].copy_from_slice(&call.to_be_bytes());
    h[13..21].copy_from_slice(&seq.to_be_bytes());
    h
}

const I_VOICE: u8 = 1;
const I_SILENCE: u8 = 2;
const I_BYE: u8 = 3;
const I_PING: u8 = 4;
const I_PONG: u8 = 5;

/// Contenu d'un paquet chiffré.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inner {
    /// 10 ms de voix, PCM 16 bits mono 48 kHz.
    Voice(Box<crate::Frame>),
    /// Micro coupé ou silence : maintient l'appel sans envoyer de son.
    Silence,
    /// Déconnexion volontaire.
    Bye,
    Ping(u64),
    Pong(u64),
}

impl Inner {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        match self {
            Inner::Voice(frame) => encode_voice(frame, out),
            Inner::Silence => out.push(I_SILENCE),
            Inner::Bye => out.push(I_BYE),
            Inner::Ping(t) => {
                out.push(I_PING);
                out.extend_from_slice(&t.to_be_bytes());
            }
            Inner::Pong(t) => {
                out.push(I_PONG);
                out.extend_from_slice(&t.to_be_bytes());
            }
        }
    }

    pub fn decode(buf: &[u8]) -> Option<Self> {
        let (&kind, rest) = buf.split_first()?;
        let stamp = || rest.try_into().ok().map(u64::from_be_bytes);
        match kind {
            I_VOICE => {
                let mut frame = Box::new([0i16; crate::FRAME]);
                decode_voice(rest, &mut frame)?;
                Some(Inner::Voice(frame))
            }
            I_SILENCE if rest.is_empty() => Some(Inner::Silence),
            I_BYE if rest.is_empty() => Some(Inner::Bye),
            I_PING => stamp().map(Inner::Ping),
            I_PONG => stamp().map(Inner::Pong),
            _ => None,
        }
    }
}

/// Écrit une trame de voix sans passer par une allocation (fil d'envoi).
pub fn encode_voice(frame: &crate::Frame, out: &mut Vec<u8>) {
    out.clear();
    out.push(I_VOICE);
    for s in frame {
        out.extend_from_slice(&s.to_le_bytes());
    }
}

/// Lit une trame de voix (sans l'octet de type) ; `None` si la taille est fausse.
pub fn decode_voice(rest: &[u8], frame: &mut crate::Frame) -> Option<()> {
    if rest.len() != crate::FRAME * 2 {
        return None;
    }
    let (pairs, _) = rest.as_chunks::<2>();
    for (s, b) in frame.iter_mut().zip(pairs) {
        *s = i16::from_le_bytes(*b);
    }
    Some(())
}

/// Vrai si le contenu déchiffré est une trame de voix (lecture sans allocation).
pub fn is_voice(buf: &[u8]) -> Option<&[u8]> {
    match buf.split_first() {
        Some((&I_VOICE, rest)) => Some(rest),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(m: Outer) {
        let mut buf = Vec::new();
        m.encode(&mut buf);
        assert_eq!(Outer::decode(&buf), Some(m));
    }

    #[test]
    fn aller_retour() {
        roundtrip(Outer::Announce {
            id: 7,
            name: "Bureau",
            busy: true,
        });
        roundtrip(Outer::Hello {
            name: "Salon é",
            key: [3; 32],
        });
        roundtrip(Outer::Leave);
        roundtrip(Outer::Secure {
            call: 3,
            seq: 4,
            sealed: &[1; 40],
        });
    }

    #[test]
    fn paquets_invalides_ignores() {
        assert_eq!(Outer::decode(b""), None);
        assert_eq!(Outer::decode(b"DV01\x01"), None);
        assert_eq!(Outer::decode(b"STM1\x09"), None);
        // Annonce tronquée, octets en trop, nom trop long, caractère de contrôle.
        let mut buf = Vec::new();
        Outer::Announce {
            id: 1,
            name: "ab",
            busy: false,
        }
        .encode(&mut buf);
        assert_eq!(Outer::decode(&buf[..buf.len() - 1]), None);
        let mut long = buf.clone();
        long.push(0);
        assert_eq!(Outer::decode(&long), None);
        let mut ctrl = buf.clone();
        let n = ctrl.len();
        ctrl[n - 1] = b'\n';
        assert_eq!(Outer::decode(&ctrl), None);
        let mut big = buf[..13].to_vec();
        big.push(200);
        big.extend(std::iter::repeat_n(b'a', 200));
        assert_eq!(Outer::decode(&big), None);
    }

    #[test]
    fn nom_coupe_sans_casser_un_caractere() {
        let name = "é".repeat(40); // 80 octets
        let mut buf = Vec::new();
        Outer::Announce {
            id: 1,
            name: &name,
            busy: false,
        }
        .encode(&mut buf);
        match Outer::decode(&buf) {
            Some(Outer::Announce { name, .. }) => assert_eq!(name, "é".repeat(24)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn contenu_chiffre() {
        let mut frame = Box::new([0i16; crate::FRAME]);
        frame[0] = -5;
        frame[479] = 32767;
        for m in [
            Inner::Voice(frame),
            Inner::Silence,
            Inner::Bye,
            Inner::Ping(42),
            Inner::Pong(43),
        ] {
            let mut buf = Vec::new();
            m.encode(&mut buf);
            assert_eq!(Inner::decode(&buf), Some(m));
        }
        assert_eq!(Inner::decode(&[I_VOICE, 1, 2]), None);
        assert_eq!(Inner::decode(&[I_BYE, 0]), None);
    }
}
