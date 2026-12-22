//! Moteur audio d'un appel : micro → (canal, rééchantillonnage) → file →
//! fil d'envoi (débruitage, chiffrement, UDP) ; réseau → file → tampon de
//! lecture → sortie.
//!
//! Les fonctions de rappel des périphériques ne font qu'échanger des
//! échantillons avec des files sans verrou de taille fixe : pas d'allocation,
//! pas de verrou, pas de disque. Le débruitage et l'envoi tournent dans un
//! fil séparé, prioritaire (MMCSS sous Windows).

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedStreamConfig,
};
use rtrb::{Consumer, Producer, RingBuffer};
use speaktome_core::crypto::Sealer;
use speaktome_core::dsp::{ChannelPicker, Denoiser, Resampler, peak};
use speaktome_core::jitter::{self, Jitter, Metrics, Packet};
use speaktome_core::pacing::Pacer;
use speaktome_core::protocol::{Inner, Outer, encode_voice};
use speaktome_core::{FRAME, Frame, SAMPLE_RATE};

/// Réglages modifiables pendant un appel, lus sans verrou.
#[derive(Default)]
pub struct Controls {
    pub muted: AtomicBool,
    /// Volume de la voix reçue (bits d'un f32).
    pub volume: AtomicU32,
    pub noise: AtomicBool,
    /// Intensité du débruitage (bits d'un f32).
    pub strength: AtomicU32,
    /// Niveaux pour les vumètres (bits d'un f32, 0 à 1).
    pub mic_level: AtomicU32,
    pub out_level: AtomicU32,
}

impl Controls {
    pub fn f32(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }
    pub fn set_f32(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// Périphérique proposé dans l'interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

/// Hôte audio : PulseAudio (PipeWire le fournit aussi) puis ALSA sous Linux ;
/// WASAPI sous Windows.
pub fn host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    {
        if let Ok(h) = cpal::host_from_id(cpal::HostId::PulseAudio) {
            return h;
        }
    }
    cpal::default_host()
}

/// Les sources « .monitor » de PulseAudio/PipeWire captent ce qui sort des
/// haut-parleurs : les proposer comme micro fabriquerait un écho.
fn is_monitor(id: &str, name: &str) -> bool {
    id.ends_with(".monitor") || name.starts_with("Monitor of ")
}

/// Micros et sorties disponibles (peut prendre une seconde : hors du fil de l'interface).
pub fn list_devices() -> (Vec<DeviceInfo>, Vec<DeviceInfo>) {
    let host = host();
    let collect = |input: bool| {
        let devices = if input {
            host.input_devices()
        } else {
            host.output_devices()
        };
        let mut out: Vec<DeviceInfo> = Vec::new();
        for d in devices.into_iter().flatten() {
            let (Ok(id), Ok(desc)) = (d.id(), d.description()) else {
                continue;
            };
            let name = desc.name().to_string();
            if input && is_monitor(id.id(), &name) {
                continue;
            }
            let usable = if input {
                d.default_input_config().is_ok()
            } else {
                d.default_output_config().is_ok()
            };
            let id = id.to_string();
            if usable && !out.iter().any(|x| x.id == id) {
                out.push(DeviceInfo { id, name });
            }
        }
        out.sort_by_key(|d| d.name.to_lowercase());
        out
    };
    (collect(true), collect(false))
}

fn find_device(host: &cpal::Host, id: &str, input: bool) -> Result<cpal::Device, String> {
    if !id.is_empty()
        && let Ok(parsed) = id.parse::<cpal::DeviceId>()
        && let Some(d) = host.device_by_id(&parsed)
    {
        return Ok(d);
    }
    if !id.is_empty() {
        log::warn!("périphérique {id} introuvable : périphérique par défaut");
    }
    let d = if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    };
    d.ok_or_else(|| {
        if input {
            "aucun micro".to_string()
        } else {
            "aucune sortie audio".to_string()
        }
    })
}

/// Choisit 48 kHz si le périphérique le permet (aucun rééchantillonnage),
/// sinon sa fréquence par défaut.
fn choose_config(device: &cpal::Device, input: bool) -> Result<SupportedStreamConfig, String> {
    let default = if input {
        device.default_input_config()
    } else {
        device.default_output_config()
    }
    .map_err(|e| e.to_string())?;
    let supported = |f: SampleFormat| {
        matches!(
            f,
            SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16 | SampleFormat::I32
        )
    };
    let ranges: Vec<_> = if input {
        device
            .supported_input_configs()
            .map(|r| r.collect())
            .unwrap_or_default()
    } else {
        device
            .supported_output_configs()
            .map(|r| r.collect())
            .unwrap_or_default()
    };
    let preferred = [
        default.sample_format(),
        SampleFormat::F32,
        SampleFormat::I16,
        SampleFormat::I32,
        SampleFormat::U16,
    ];
    for format in preferred.into_iter().filter(|f| supported(*f)) {
        // Même nombre de canaux que par défaut si possible.
        let mut candidates: Vec<_> = ranges
            .iter()
            .filter(|r| {
                r.sample_format() == format
                    && r.min_sample_rate() <= SAMPLE_RATE
                    && r.max_sample_rate() >= SAMPLE_RATE
            })
            .collect();
        candidates.sort_by_key(|r| r.channels() != default.channels());
        if let Some(r) = candidates.first() {
            return Ok((**r).with_sample_rate(SAMPLE_RATE));
        }
    }
    if supported(default.sample_format()) {
        return Ok(default);
    }
    Err(format!(
        "format audio non pris en charge ({:?})",
        default.sample_format()
    ))
}

/// Tampon du micro : 10 ms.
const CAPTURE_MS: u32 = 10;
/// Tampon de la sortie : 20 ms. À 10 ms, le moindre retard du système
/// (PC occupé un instant) vidait la carte son : petit claquement. 10 ms de
/// plus ne s'entendent pas dans une conversation et doublent la marge.
const OUTPUT_MS: u32 = 20;

/// Tampon du périphérique de `ms` millisecondes. Sans cela, PulseAudio
/// remplit d'abord 2 s de son à la sortie (2 s de retard) et livre le micro
/// par gros blocs.
fn low_latency(cfg: &SupportedStreamConfig, ms: u32) -> StreamConfig {
    let mut config = cfg.config();
    let wanted = (cfg.sample_rate() * ms / 1000).max(64);
    config.buffer_size = match cfg.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => {
            cpal::BufferSize::Fixed(wanted.clamp(*min, (*max).max(*min)))
        }
        cpal::SupportedBufferSize::Unknown => cpal::BufferSize::Default,
    };
    config
}

/// Un appel en cours côté audio. Le relâcher arrête tout proprement.
pub struct Engine {
    stop: Arc<AtomicBool>,
    /// Trames reçues du micro (débit réel, pour le chien de garde).
    captured: Arc<AtomicU64>,
    in_rate: u32,
    started: Instant,
    /// Le micro a été ouvert avec le tampon de 10 ms.
    capture_fixed: bool,
    input: Option<Stream>,
    output: Option<Stream>,
    sender: Option<thread::JoinHandle<()>>,
    metrics: Arc<Metrics>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Arrêter les rappels avant de détruire leurs files et d'attendre le fil.
        self.input.take();
        self.output.take();
        if let Some(t) = self.sender.take() {
            t.thread().unpark();
            let _ = t.join();
        }
        log::info!("audio arrêté · {}", self.metrics.summary());
    }
}

/// Ce dont le fil d'envoi a besoin.
pub struct Link {
    pub socket: UdpSocket,
    pub remote: SocketAddr,
    pub call: u64,
    pub sealer: Arc<Mutex<Sealer>>,
}

impl Engine {
    pub fn metrics(&self) -> &Arc<Metrics> {
        &self.metrics
    }

    /// Vrai si le micro, ouvert avec un tampon de 10 ms, livre moins de la
    /// moitié de son débit après 1,5 s : certains pilotes (sources virtuelles
    /// de PulseAudio) le gèrent mal. Il faut alors le rouvrir sans.
    pub fn capture_starved(&self) -> bool {
        let elapsed = self.started.elapsed().as_secs_f64();
        self.capture_fixed
            && elapsed > 1.5
            && (self.captured.load(Ordering::Relaxed) as f64)
                < 0.5 * elapsed * f64::from(self.in_rate)
    }

    /// Ouvre le micro et la sortie. Renvoie le moteur et l'entrée de la file
    /// de lecture (alimentée par le fil réseau avec les paquets déchiffrés).
    /// `capture_fixed` : micro avec un tampon de 10 ms (sinon celui du pilote).
    pub fn start(
        input_id: &str,
        output_id: &str,
        capture_fixed: bool,
        controls: Arc<Controls>,
        link: Link,
    ) -> Result<(Self, Producer<Packet>), String> {
        let host = host();
        let input = find_device(&host, input_id, true)?;
        let output = find_device(&host, output_id, false)?;
        let in_cfg = choose_config(&input, true)?;
        let out_cfg = choose_config(&output, false)?;
        log::info!(
            "audio : micro « {} » {:?} {} Hz {} canaux ; sortie « {} » {:?} {} Hz {} canaux",
            input
                .description()
                .map(|d| d.name().to_string())
                .unwrap_or_default(),
            in_cfg.sample_format(),
            in_cfg.sample_rate(),
            in_cfg.channels(),
            output
                .description()
                .map(|d| d.name().to_string())
                .unwrap_or_default(),
            out_cfg.sample_format(),
            out_cfg.sample_rate(),
            out_cfg.channels(),
        );

        let stop = Arc::new(AtomicBool::new(false));
        let metrics = Arc::new(Metrics::default());
        let wake = Arc::new(OnceLock::<thread::Thread>::new());
        // 1 s de marge : certains pilotes livrent le micro par gros blocs.
        let (cap_tx, cap_rx) = RingBuffer::<f32>::new(FRAME * 100);
        let (pkt_tx, pkt_rx) = RingBuffer::<Packet>::new(jitter::CAPACITY);

        let captured = Arc::new(AtomicU64::new(0));
        let max_block = Arc::new(AtomicUsize::new(0));
        let capture = Capture {
            out: cap_tx,
            captured: captured.clone(),
            max_block: max_block.clone(),
            picker: ChannelPicker::new(in_cfg.sample_rate()),
            resampler: Resampler::new(in_cfg.sample_rate(), SAMPLE_RATE),
            wake: wake.clone(),
            metrics: metrics.clone(),
        };
        let in_stream = match in_cfg.sample_format() {
            SampleFormat::F32 => {
                build_input::<f32>(&input, &in_cfg, capture_fixed, capture, &metrics)
            }
            SampleFormat::I16 => {
                build_input::<i16>(&input, &in_cfg, capture_fixed, capture, &metrics)
            }
            SampleFormat::I32 => {
                build_input::<i32>(&input, &in_cfg, capture_fixed, capture, &metrics)
            }
            SampleFormat::U16 => {
                build_input::<u16>(&input, &in_cfg, capture_fixed, capture, &metrics)
            }
            f => return Err(format!("format du micro non pris en charge ({f:?})")),
        }?;

        let playback = Box::new(Playback {
            queue: pkt_rx,
            jitter: Jitter::new(metrics.clone()),
            resampler: Resampler::new(SAMPLE_RATE, out_cfg.sample_rate()),
            controls: controls.clone(),
        });
        let out_stream = match out_cfg.sample_format() {
            SampleFormat::F32 => build_output::<f32>(&output, &out_cfg, playback, &metrics),
            SampleFormat::I16 => build_output::<i16>(&output, &out_cfg, playback, &metrics),
            SampleFormat::I32 => build_output::<i32>(&output, &out_cfg, playback, &metrics),
            SampleFormat::U16 => build_output::<u16>(&output, &out_cfg, playback, &metrics),
            f => return Err(format!("format de sortie non pris en charge ({f:?})")),
        }?;
        in_stream
            .play()
            .map_err(|e| format!("démarrage du micro impossible : {e}"))?;
        out_stream
            .play()
            .map_err(|e| format!("démarrage de la sortie impossible : {e}"))?;

        let sender = {
            let (stop, metrics, controls, wake) = (
                stop.clone(),
                metrics.clone(),
                controls.clone(),
                wake.clone(),
            );
            thread::Builder::new()
                .name("speaktome-envoi".into())
                .spawn(move || {
                    let _ = wake.set(thread::current());
                    send_loop(cap_rx, link, stop, controls, metrics, max_block);
                })
                .map_err(|e| e.to_string())?
        };
        Ok((
            Self {
                stop,
                captured,
                in_rate: in_cfg.sample_rate(),
                started: Instant::now(),
                capture_fixed,
                input: Some(in_stream),
                output: Some(out_stream),
                sender: Some(sender),
                metrics,
            },
            pkt_tx,
        ))
    }
}

struct Capture {
    out: Producer<f32>,
    captured: Arc<AtomicU64>,
    /// Plus gros bloc reçu, en échantillons à 48 kHz.
    max_block: Arc<AtomicUsize>,
    picker: ChannelPicker,
    resampler: Resampler,
    wake: Arc<OnceLock<thread::Thread>>,
    metrics: Arc<Metrics>,
}

impl Capture {
    fn write<T: Sample>(&mut self, data: &[T], channels: usize)
    where
        f32: FromSample<T>,
    {
        let mut dropped = 0u64;
        let mut produced = 0usize;
        let mut frame = [0f32; 8];
        for chunk in data.chunks(channels.max(1)) {
            let n = chunk.len().min(frame.len());
            for (d, s) in frame.iter_mut().zip(chunk) {
                *d = s.to_sample::<f32>();
            }
            let mono = self.picker.pick(&frame[..n]);
            let out = &mut self.out;
            self.resampler.push(mono, |s| {
                produced += 1;
                if out.push(s).is_err() {
                    dropped += 1;
                }
            });
        }
        let frames = data.len() / channels.max(1);
        self.captured.fetch_add(frames as u64, Ordering::Relaxed);
        self.max_block.fetch_max(produced, Ordering::Relaxed);
        if dropped > 0 {
            Metrics::add(&self.metrics.capture_dropped, dropped);
        }
        if let Some(t) = self.wake.get() {
            t.unpark();
        }
    }
}

/// État d'une fonction de rappel, récupérable si l'ouverture échoue (le
/// second essai, avec le tampon par défaut, le reprend). Le verrou n'est pris
/// qu'au premier rappel.
type Slot<S> = Arc<Mutex<Option<S>>>;

fn take_once<S>(slot: &Slot<S>, local: &mut Option<S>) -> bool {
    if local.is_none()
        && let Ok(mut g) = slot.try_lock()
    {
        *local = g.take();
    }
    local.is_some()
}

/// Ouvre avec un tampon de `ms` millisecondes (`None` : celui du pilote),
/// sinon avec le tampon par défaut.
fn open_with_fallback(
    cfg: &SupportedStreamConfig,
    ms: Option<u32>,
    what: &str,
    mut open: impl FnMut(StreamConfig) -> Result<Stream, cpal::Error>,
) -> Result<Stream, String> {
    let wanted = match ms {
        Some(ms) => low_latency(cfg, ms),
        None => cfg.config(),
    };
    match open(wanted) {
        Ok(s) => Ok(s),
        Err(e) if wanted.buffer_size != cpal::BufferSize::Default => {
            log::info!("{what} : tampon court refusé ({e}), tampon par défaut");
            open(cfg.config()).map_err(|e| format!("{what} : {e}"))
        }
        Err(e) => Err(format!("{what} : {e}")),
    }
}

fn build_input<T>(
    device: &cpal::Device,
    cfg: &SupportedStreamConfig,
    fixed: bool,
    capture: Capture,
    metrics: &Arc<Metrics>,
) -> Result<Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = usize::from(cfg.channels());
    let slot: Slot<Capture> = Arc::new(Mutex::new(Some(capture)));
    open_with_fallback(
        cfg,
        fixed.then_some(CAPTURE_MS),
        "ouverture du micro impossible",
        |config| {
            let (slot, m) = (slot.clone(), metrics.clone());
            let mut local = None;
            device.build_input_stream::<T, _, _>(
                config,
                move |data: &[T], _| {
                    if take_once(&slot, &mut local)
                        && let Some(c) = local.as_mut()
                    {
                        c.write(data, channels);
                    }
                },
                move |e| {
                    log::warn!("flux du micro : {e}");
                    Metrics::add(&m.stream_errors, 1);
                },
                None,
            )
        },
    )
}

struct Playback {
    queue: Consumer<Packet>,
    jitter: Jitter,
    resampler: Resampler,
    controls: Arc<Controls>,
}

fn build_output<T>(
    device: &cpal::Device,
    cfg: &SupportedStreamConfig,
    playback: Box<Playback>,
    metrics: &Arc<Metrics>,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = usize::from(cfg.channels()).max(1);
    let slot: Slot<Box<Playback>> = Arc::new(Mutex::new(Some(playback)));
    open_with_fallback(
        cfg,
        Some(OUTPUT_MS),
        "ouverture de la sortie impossible",
        |config| {
            let (slot, m) = (slot.clone(), metrics.clone());
            let mut local: Option<Box<Playback>> = None;
            device.build_output_stream::<T, _, _>(
                config,
                move |data: &mut [T], _| {
                    if !take_once(&slot, &mut local) {
                        data.fill(0.0f32.to_sample::<T>());
                        return;
                    }
                    let Some(p) = local.as_mut() else { return };
                    let now = Instant::now();
                    // Au plus une file pleine par rappel : travail borné.
                    for _ in 0..jitter::CAPACITY {
                        let Ok(pkt) = p.queue.pop() else { break };
                        p.jitter.push(pkt, now);
                    }
                    p.jitter.tick(now);
                    let volume = Controls::f32(&p.controls.volume);
                    let mut level = 0f32;
                    let jitter = &mut p.jitter;
                    for frame in data.chunks_mut(channels) {
                        let s = p.resampler.pull(|| jitter.next_sample() as f32 / 32768.0);
                        let s = soft_limit(s * volume);
                        level = level.max(s.abs());
                        // Le même signal mono dans les deux oreilles.
                        frame.fill(s.to_sample::<T>());
                    }
                    let prev = Controls::f32(&p.controls.out_level);
                    Controls::set_f32(&p.controls.out_level, level.max(prev * 0.85));
                },
                move |e| {
                    log::warn!("flux de sortie : {e}");
                    Metrics::add(&m.stream_errors, 1);
                },
                None,
            )
        },
    )
}

/// Chiffre `plain` et l'envoie ; renvoie faux si l'envoi échoue.
pub fn send_secure(
    socket: &UdpSocket,
    remote: SocketAddr,
    call: u64,
    sealer: &Mutex<Sealer>,
    plain: &mut Vec<u8>,
    packet: &mut Vec<u8>,
) -> bool {
    let seq = match sealer.lock() {
        Ok(mut s) => match s.seal(plain) {
            Ok(seq) => seq,
            Err(_) => return false,
        },
        Err(_) => return false,
    };
    Outer::Secure {
        call,
        seq,
        sealed: plain,
    }
    .encode(packet);
    socket.send_to(packet, remote).is_ok()
}

fn send_loop(
    mut input: Consumer<f32>,
    link: Link,
    stop: Arc<AtomicBool>,
    controls: Arc<Controls>,
    metrics: Arc<Metrics>,
    max_block: Arc<AtomicUsize>,
) {
    let _priority = priority::Multimedia::with_timer();
    let mut denoiser: Option<Denoiser> = None;
    let mut plain = Vec::with_capacity(FRAME * 2 + 64);
    let mut packet = Vec::with_capacity(FRAME * 2 + 64);
    let mut frame = [0f32; FRAME];
    let mut pcm: Frame = [0; FRAME];
    let mut muted_frames = 0u32;
    // Cadence du temps réel, calculée sur le temps écoulé (voir `pacing`) :
    // pas de rafale après un gros bloc du pilote, pas de retard sous Windows.
    let mut pacer = Pacer::new(Instant::now(), Duration::from_millis(10), 4);
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let block = max_block.load(Ordering::Relaxed);
        let backlog = input.slots().saturating_sub(block) / FRAME;
        if input.slots() >= FRAME {
            match pacer.try_send_kind(now, backlog) {
                None => {
                    thread::park_timeout(pacer.wait());
                    continue;
                }
                Some(true) => Metrics::add(&metrics.catchup, 1),
                Some(false) => {}
            }
        }
        let available = input.slots();
        // Retard réel seulement au-delà de deux blocs du pilote : un gros bloc
        // qui vient d'arriver n'est pas du retard, il ne faut pas le jeter.
        let limit = (FRAME * 12).max(2 * max_block.load(Ordering::Relaxed) + FRAME * 2);
        if available > limit {
            // Après un pic de charge : ne pas envoyer une rafale de vieux son.
            let trim = available - FRAME * 2;
            if let Ok(chunk) = input.read_chunk(trim) {
                chunk.commit_all();
            }
            denoiser = None;
        }
        let Ok(chunk) = input.read_chunk(FRAME) else {
            thread::park_timeout(Duration::from_millis(20));
            continue;
        };
        let (a, b) = chunk.as_slices();
        frame[..a.len()].copy_from_slice(a);
        frame[a.len()..].copy_from_slice(b);
        chunk.commit_all();
        for s in &mut frame {
            *s *= 32767.0;
        }

        if controls.muted.load(Ordering::Relaxed) {
            denoiser = None;
            Controls::set_f32(&controls.mic_level, 0.0);
            // Micro coupé : un paquet « silence » tous les 250 ms garde l'appel vivant.
            muted_frames += 1;
            if muted_frames % 25 == 1 {
                Inner::Silence.encode(&mut plain);
                if !send_secure(
                    &link.socket,
                    link.remote,
                    link.call,
                    &link.sealer,
                    &mut plain,
                    &mut packet,
                ) {
                    Metrics::add(&metrics.send_failed, 1);
                }
            }
            continue;
        }
        muted_frames = 0;
        if controls.noise.load(Ordering::Relaxed) {
            denoiser
                .get_or_insert_with(Denoiser::new)
                .process(&mut frame, Controls::f32(&controls.strength));
        } else {
            denoiser = None;
        }
        let level = peak(&frame);
        let prev = Controls::f32(&controls.mic_level);
        Controls::set_f32(&controls.mic_level, level.max(prev * 0.85));
        for (d, s) in pcm.iter_mut().zip(frame) {
            *d = s.round().clamp(-32768.0, 32767.0) as i16;
        }
        encode_voice(&pcm, &mut plain);
        Metrics::add(&metrics.sent, 1);
        if !send_secure(
            &link.socket,
            link.remote,
            link.call,
            &link.sealer,
            &mut plain,
            &mut packet,
        ) {
            Metrics::add(&metrics.send_failed, 1);
        }
    }
}

/// Limiteur doux : rien ne change sous 0,8 ; au-dessus, la voix est
/// arrondie vers 1 au lieu d'être coupée net (saturation audible à 200 %).
pub fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let room = 1.0 - KNEE;
        (KNEE + room * ((a - KNEE) / room).tanh()).copysign(x)
    }
}

pub(crate) mod priority {
    /// Inscription d'un fil audio (envoi, réception) auprès du planificateur
    /// multimédia de Windows (MMCSS), tant que la valeur vit.
    #[cfg(windows)]
    pub struct Multimedia(*mut std::ffi::c_void, bool);

    #[cfg(windows)]
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
        fn timeEndPeriod(ms: u32) -> u32;
    }

    #[cfg(windows)]
    #[repr(C)]
    struct PowerThrottling {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn SetProcessInformation(
            process: *mut std::ffi::c_void,
            class: i32,
            info: *const std::ffi::c_void,
            size: u32,
        ) -> i32;
    }

    /// Fenêtre cachée ou en arrière-plan, Windows 11 bride le processus
    /// (« mode efficacité ») et ignore sa demande de minuterie fine : le son
    /// saccade jusqu'à ce que la fenêtre réapparaisse. On refuse ce bridage.
    #[cfg(windows)]
    pub fn keep_full_speed() {
        // PROCESS_POWER_THROTTLING_EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION,
        // état 0 : jamais bridé.
        let state = PowerThrottling {
            version: 1,
            control_mask: 0x1 | 0x4,
            state_mask: 0,
        };
        // SAFETY : pseudo-poignée du processus courant ; `state` est une
        // structure PROCESS_POWER_THROTTLING_STATE valide pendant l'appel.
        let ok = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                4, // ProcessPowerThrottling
                (&raw const state).cast(),
                std::mem::size_of::<PowerThrottling>() as u32,
            )
        };
        if ok == 0 {
            log::info!("bridage d'arrière-plan de Windows : réglage refusé");
        }
    }

    #[cfg(not(windows))]
    pub fn keep_full_speed() {}

    #[cfg(windows)]
    #[link(name = "avrt")]
    unsafe extern "system" {
        fn AvSetMmThreadCharacteristicsW(
            task: *const u16,
            index: *mut u32,
        ) -> *mut std::ffi::c_void;
        fn AvSetMmThreadPriority(handle: *mut std::ffi::c_void, priority: i32) -> i32;
        fn AvRevertMmThreadCharacteristics(handle: *mut std::ffi::c_void) -> i32;
    }

    #[cfg(windows)]
    impl Multimedia {
        /// Comme `new`, avec la minuterie de Windows à 1 ms le temps de l'appel.
        pub fn with_timer() -> Self {
            // SAFETY : simple demande au système, rendue dans `drop`.
            unsafe { timeBeginPeriod(1) };
            let mut m = Self::new();
            m.1 = true;
            m
        }

        pub fn new() -> Self {
            let task: Vec<u16> = "Audio".encode_utf16().chain([0]).collect();
            let mut index = 0u32;
            // SAFETY : `task` est une chaîne UTF-16 terminée par zéro et `index`
            // une variable locale, tous deux valides pendant l'appel ; le
            // système possède la poignée renvoyée.
            let handle = unsafe { AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut index) };
            if handle.is_null() {
                log::info!("MMCSS indisponible : priorité normale");
            } else {
                // SAFETY : poignée non nulle tout juste obtenue.
                unsafe { AvSetMmThreadPriority(handle, 1) };
            }
            Self(handle, false)
        }
    }

    #[cfg(windows)]
    impl Drop for Multimedia {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY : poignée obtenue par AvSetMmThreadCharacteristicsW
                // dans ce fil, rendue une seule fois.
                unsafe { AvRevertMmThreadCharacteristics(self.0) };
            }
            if self.1 {
                // SAFETY : rend la demande faite dans `with_timer`.
                unsafe { timeEndPeriod(1) };
            }
        }
    }

    #[cfg(not(windows))]
    pub struct Multimedia;

    #[cfg(not(windows))]
    impl Multimedia {
        pub fn new() -> Self {
            Self
        }
        pub fn with_timer() -> Self {
            Self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::soft_limit;

    #[test]
    fn limiteur_doux_ne_touche_pas_une_voix_normale() {
        for x in [0.0, 0.3, -0.5, 0.8, -0.8] {
            assert_eq!(soft_limit(x), x);
        }
    }

    #[test]
    fn limiteur_doux_ne_depasse_jamais_1_et_reste_continu() {
        let mut prev = soft_limit(0.0);
        for i in 1..=4000 {
            let y = soft_limit(i as f32 / 1000.0);
            assert!(y <= 1.0 && y >= prev);
            assert!(y - prev < 0.002, "pas de saut");
            prev = y;
        }
        assert_eq!(soft_limit(-2.0), -soft_limit(2.0));
    }
}
