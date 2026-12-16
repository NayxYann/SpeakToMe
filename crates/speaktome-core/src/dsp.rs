//! Traitement du son, sans périphérique : testable.
//!
//! ## Le problème d'écho stéréo de DuoVoice, et sa correction
//!
//! DuoVoice ramenait un micro stéréo en mono en **faisant la moyenne des
//! canaux**. Or beaucoup de micros « stéréo » ne donnent pas deux fois le
//! même signal : micros-réseaux de portables et de webcams (deux capsules
//! espacées de quelques centimètres), cartes son qui décalent un canal,
//! périphériques virtuels, casques dont un canal est inversé. Moyenner deux
//! copies décalées produit un **filtre en peigne** : voix métallique, double,
//! « écho » ; deux copies en opposition s'annulent presque. RNNoise, qui ne
//! traite qu'un signal mono, amplifiait encore ce défaut en le prenant pour
//! de la voix.
//!
//! SpeakToMe **ne mélange jamais les canaux du micro** : [`ChannelPicker`]
//! suit l'énergie de chaque canal et garde le plus fort (avec une marge pour
//! ne pas sauter de l'un à l'autre). Rien à régler. À la sortie, la voix
//! reçue (mono) est jouée à l'identique dans les deux oreilles.
//!
//! Deuxième source d'écho possible : RNNoise rend sa sortie avec 480
//! échantillons (10 ms) de retard. Pour une intensité inférieure à 100 %, le
//! signal non traité est donc retardé d'exactement autant avant le mélange
//! ([`Denoiser`]) ; sinon on entendrait la voix en double, à 10 ms d'écart.
//! Un test le vérifie sur le vrai RNNoise.

use crate::FRAME;

/// Plus grand nombre de canaux suivis par le mode automatique.
const MAX_CHANNELS: usize = 8;

/// Ramène une trame multicanal à un seul échantillon mono, sans mélanger.
#[derive(Clone, Debug)]
pub struct ChannelPicker {
    energy: [f32; MAX_CHANNELS],
    chosen: usize,
    /// Échantillons depuis le dernier changement de canal.
    since_switch: u32,
    coef: f32,
}

impl ChannelPicker {
    /// `rate` : fréquence du périphérique.
    pub fn new(rate: u32) -> Self {
        // Lissage de l'énergie sur ~150 ms.
        let coef = 1.0 - (-1.0 / (0.15 * rate.max(1) as f32)).exp();
        Self {
            energy: [0.0; MAX_CHANNELS],
            chosen: 0,
            since_switch: 0,
            coef,
        }
    }

    /// Canal suivi actuellement.
    pub fn chosen(&self) -> usize {
        self.chosen
    }

    /// Une trame du périphérique (un échantillon par canal, entre -1 et 1).
    pub fn pick(&mut self, frame: &[f32]) -> f32 {
        let n = frame.len();
        if n <= 1 {
            return frame.first().copied().unwrap_or(0.0);
        }
        let tracked = n.min(MAX_CHANNELS);
        let mut best = self.chosen.min(tracked - 1);
        for (i, s) in frame.iter().take(tracked).enumerate() {
            self.energy[i] += (s * s - self.energy[i]) * self.coef;
            if self.energy[i] > self.energy[best] {
                best = i;
            }
        }
        self.since_switch = self.since_switch.saturating_add(1);
        // Changement seulement si l'autre canal est nettement plus fort
        // (+6 dB) et au plus toutes les ~0,5 s : pas de va-et-vient.
        if best != self.chosen
            && self.energy[best] > 4.0 * self.energy[self.chosen.min(tracked - 1)]
            && self.since_switch > 24_000
        {
            self.chosen = best;
            self.since_switch = 0;
        }
        frame[self.chosen.min(tracked - 1)]
    }
}

/// Rééchantillonnage linéaire en continu (périphériques sans 48 kHz).
#[derive(Clone, Debug)]
pub struct Resampler {
    /// Pas de sortie, en échantillons d'entrée.
    step: f64,
    t: f64,
    prev: f32,
    cur: f32,
    /// Filtre passe-bas simple avant une réduction de fréquence.
    lowpass: Option<f32>,
    lp_state: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to.max(1) as f64;
        // Réduction : un passe-bas d'ordre 1 limite le repliement.
        let lowpass = (step > 1.0).then(|| {
            let fc = 0.45 / step as f32;
            1.0 - (-2.0 * std::f32::consts::PI * fc).exp()
        });
        Self {
            step,
            t: 1.0,
            prev: 0.0,
            cur: 0.0,
            lowpass,
            lp_state: 0.0,
        }
    }

    pub fn is_identity(&self) -> bool {
        (self.step - 1.0).abs() < 1e-9
    }

    /// Donne un échantillon d'entrée ; `emit` reçoit 0, 1 ou plusieurs sorties.
    pub fn push(&mut self, x: f32, mut emit: impl FnMut(f32)) {
        let x = match self.lowpass {
            Some(a) => {
                self.lp_state += (x - self.lp_state) * a;
                self.lp_state
            }
            None => x,
        };
        if self.is_identity() {
            emit(x);
            return;
        }
        self.prev = self.cur;
        self.cur = x;
        while self.t <= 1.0 {
            let t = self.t as f32;
            emit(self.prev + (self.cur - self.prev) * t);
            self.t += self.step;
        }
        self.t -= 1.0;
    }

    /// Produit un échantillon de sortie en tirant l'entrée de `pull`.
    pub fn pull(&mut self, mut pull: impl FnMut() -> f32) -> f32 {
        if self.is_identity() {
            return pull();
        }
        while self.t >= 1.0 {
            self.prev = self.cur;
            self.cur = pull();
            self.t -= 1.0;
        }
        let out = self.prev + (self.cur - self.prev) * self.t as f32;
        self.t += self.step;
        out
    }
}

/// Retard de la sortie de RNNoise, en échantillons (mesuré : une trame).
pub const RNNOISE_DELAY: usize = FRAME;

/// Débruitage RNNoise, avec mélange « intensité » sans écho.
pub struct Denoiser {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    /// Trame non traitée précédente (retard identique à celui de RNNoise).
    dry: [f32; FRAME],
    /// Les premières trames de RNNoise contiennent un fondu d'entrée.
    warm: bool,
}

impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Denoiser {
    pub fn new() -> Self {
        Self {
            state: nnnoiseless::DenoiseState::new(),
            dry: [0.0; FRAME],
            warm: false,
        }
    }

    /// Débruite une trame en place (échelle 16 bits : -32768..32767).
    /// `strength` : 0 = son d'origine, 1 = débruitage complet.
    /// La sortie a toujours 10 ms de retard, quelle que soit l'intensité :
    /// changer l'intensité en cours d'appel ne crée ni saut ni écho.
    pub fn process(&mut self, frame: &mut [f32; FRAME], strength: f32) {
        let strength = strength.clamp(0.0, 1.0);
        let mut wet = [0.0f32; FRAME];
        self.state.process_frame(&mut wet, &frame[..]);
        let dry = std::mem::replace(&mut self.dry, *frame);
        if !self.warm {
            // Première trame : RNNoise rend surtout du silence ; on garde le silence.
            self.warm = true;
            *frame = [0.0; FRAME];
            return;
        }
        for ((out, w), d) in frame.iter_mut().zip(wet).zip(dry) {
            *out = (d + (w - d) * strength).clamp(-32768.0, 32767.0);
        }
    }
}

/// Crête d'une trame, entre 0 et 1 (vumètre).
pub fn peak(frame: &[f32]) -> f32 {
    frame.iter().fold(0.0f32, |m, s| m.max(s.abs())) / 32768.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(len: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..len)
            .map(|i| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let t = i as f32 / 48_000.0;
                let env = if (i / 4800) % 2 == 0 { 1.0 } else { 0.2 };
                env * ((t * 2.0 * std::f32::consts::PI * 220.0).sin() * 0.3
                    + (t * 2.0 * std::f32::consts::PI * 710.0).sin() * 0.15
                    + ((s >> 8) as f32 / 16_777_216.0 - 0.5) * 0.1)
            })
            .collect()
    }

    /// Ancien comportement de DuoVoice : moyenne des canaux.
    fn average(frame: &[f32]) -> f32 {
        frame.iter().sum::<f32>() / frame.len() as f32
    }

    /// Corrélation normalisée entre `a` et `b` décalé de `lag`.
    fn corr(a: &[f32], b: &[f32], lag: usize) -> f32 {
        let n = a.len().min(b.len().saturating_sub(lag));
        let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..n {
            let (x, y) = (a[i] as f64, b[i + lag] as f64);
            ab += x * y;
            aa += x * x;
            bb += y * y;
        }
        (ab / (aa.sqrt() * bb.sqrt()).max(1e-12)) as f32
    }

    #[test]
    fn micro_stereo_decale_sans_peigne() {
        // Deux capsules : le canal droit reçoit la voix 0,3 ms plus tard (15 éch.).
        let left = voice(48_000, 1);
        let delay = 15;
        let mut p = ChannelPicker::new(48_000);
        let (mut auto_out, mut mix_out) = (Vec::new(), Vec::new());
        for i in 0..left.len() {
            let r = if i >= delay { left[i - delay] } else { 0.0 };
            auto_out.push(p.pick(&[left[i], r * 0.9]));
            mix_out.push(average(&[left[i], r * 0.9]));
        }
        // SpeakToMe rend exactement un canal : aucune copie décalée.
        assert!(auto_out.iter().zip(&left).all(|(a, b)| a == b));
        // La moyenne de DuoVoice contient la copie décalée (le « peigne ») :
        // sa corrélation avec le signal retardé est forte.
        assert!(corr(&mix_out, &left, 0) < 0.99);
        assert!(corr(&left, &mix_out, delay) > 0.6);
    }

    #[test]
    fn canaux_en_opposition_ne_s_annulent_pas() {
        let left = voice(24_000, 2);
        let mut p = ChannelPicker::new(48_000);
        let (mut ea, mut em, mut es) = (0.0, 0.0, 0.0);
        for &s in &left {
            let a = p.pick(&[s, -s]);
            let b = average(&[s, -s]);
            ea += a * a;
            em += b * b;
            es += s * s;
        }
        assert!(em < es * 1e-6, "la moyenne annule la voix");
        assert!((ea - es).abs() < es * 1e-3, "SpeakToMe la garde entière");
    }

    #[test]
    fn suit_le_canal_le_plus_fort() {
        let sig = voice(96_000, 3);
        let mut p = ChannelPicker::new(48_000);
        // Canal gauche presque muet (capsule couverte), voix à droite.
        for &s in &sig {
            p.pick(&[s * 0.01, s]);
        }
        assert_eq!(p.chosen(), 1);
        assert_eq!(p.pick(&[0.1, 0.5]), 0.5);
        // Micro mono : tel quel.
        assert_eq!(p.pick(&[0.3]), 0.3);
    }

    #[test]
    fn denoise_sans_voix_en_double() {
        // Intensité 50 % : si le signal brut n'était pas retardé comme RNNoise,
        // la sortie contiendrait deux copies à 480 échantillons d'écart.
        // Signal large bande sans périodicité (sinon la corrélation à 10 ms
        // d'écart ne prouverait rien).
        let mut seed = 9u32;
        let x: Vec<f32> = (0..48_000)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let env = if (i / 2400) % 3 == 0 { 0.2 } else { 1.0 };
                env * ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * 20_000.0
            })
            .collect();
        let mut d = Denoiser::new();
        let mut y = Vec::new();
        for chunk in x.chunks_exact(FRAME) {
            let mut f = [0.0; FRAME];
            f.copy_from_slice(chunk);
            d.process(&mut f, 0.5);
            y.extend_from_slice(&f);
        }
        let aligned = corr(&x, &y, RNNOISE_DELAY);
        let doubled = corr(&x, &y, 0);
        assert!(aligned > 0.8, "sortie alignée sur le retard : {aligned}");
        assert!(
            doubled < 0.3 * aligned,
            "pas de copie en avance : {doubled}"
        );
    }

    #[test]
    fn intensite_nulle_rend_le_son_d_origine_retarde() {
        let x: Vec<f32> = voice(4800, 5).iter().map(|s| s * 32767.0).collect();
        let mut d = Denoiser::new();
        let mut y = Vec::new();
        for chunk in x.chunks_exact(FRAME) {
            let mut f = [0.0; FRAME];
            f.copy_from_slice(chunk);
            d.process(&mut f, 0.0);
            y.extend_from_slice(&f);
        }
        for i in FRAME..x.len() {
            assert_eq!(y[i], x[i - FRAME]);
        }
    }

    #[test]
    fn reechantillonnage() {
        // 44,1 kHz → 48 kHz : bon nombre d'échantillons, constante conservée.
        let mut r = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..44_100 {
            r.push(0.5, |s| out.push(s));
        }
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
        assert!(out[100..].iter().all(|s| (s - 0.5).abs() < 1e-4));
        // 48 kHz → 96 kHz en tirant.
        let mut r = Resampler::new(48_000, 96_000);
        let mut n = 0;
        let v: Vec<f32> = (0..2000)
            .map(|_| {
                r.pull(|| {
                    n += 1;
                    0.25
                })
            })
            .collect();
        assert!((n as i64 - 1000).abs() <= 2);
        assert!(v[10..].iter().all(|s| (s - 0.25).abs() < 1e-6));
        // 96 kHz → 48 kHz : moitié moins.
        let mut r = Resampler::new(96_000, 48_000);
        let mut c = 0;
        for _ in 0..9600 {
            r.push(0.0, |_| c += 1);
        }
        assert!((c as i64 - 4800).abs() <= 2);
        assert!(Resampler::new(48_000, 48_000).is_identity());
    }

    #[test]
    fn crete() {
        assert_eq!(peak(&[0.0, -16384.0, 100.0]), 0.5);
    }
}
