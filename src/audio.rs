use crate::feedback::{Biquad, FeedbackSuppressor};
mod receiver;
use crate::protocol::{
    decode_packet, encode_authenticated_alarm, encode_opus_into, encode_packet, resolve_target,
    Packet, AUDIO_SAMPLE_RATE, MAX_AUDIO_SAMPLES_PER_PACKET,
};
use audiopus::coder::{Decoder, Encoder};
use audiopus::{Application, Bitrate, Channels as OpusChannels, SampleRate as OpusRate};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, Stream, StreamConfig};
#[cfg(test)]
pub use receiver::start_receiver;
pub use receiver::{
    start_receiver_with_debug_port, ReceiverHandle, VOICE_PREBUFFER_MAX_MS,
    VOICE_PREBUFFER_MIN_MS, VOICE_PREBUFFER_MS,
};
pub(super) use receiver::UnderrunTracker;
use socket2::{Domain, Protocol, Socket, Type};
use std::f32::consts::TAU;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Mode du codec. `LowDelay` (CELT seul, sans le délai de compensation de
/// SILK) retire 4 ms de délai algorithmique par rapport à `Voip` : mesuré à
/// 2,5 ms contre 6,5 ms, soit l'équivalent d'un tampon réseau entier. Les trames
/// de 5 ms imposaient déjà CELT ; on ne perd donc rien en qualité de parole.
const OPUS_APPLICATION: Application = Application::LowDelay;

/// Opus frame size: one packet per 5 ms of voice, so compression does not add
/// packetisation delay on top of the 5 ms transport interval.
const OPUS_FRAME_SAMPLES: usize = MAX_AUDIO_SAMPLES_PER_PACKET;
const OPUS_FRAME_SAMPLES_48KHZ: usize = OPUS_FRAME_SAMPLES * 3;
const OPUS_MAX_FRAME_SAMPLES: usize = OPUS_FRAME_SAMPLES_48KHZ;
/// 32 kbps is plenty for a 16 kHz mono voice stream (~10× smaller than the raw
/// PCM16 it replaces), which cuts Wi-Fi airtime and therefore jitter.
const OPUS_BITRATE_BPS: i32 = 32_000;
/// Upper edge of the voice band kept when resampling (Hz). 7.2 kHz keeps the
/// useful speech content of the 16 kHz stream while leaving room for the
/// filter transition band below Nyquist.
const VOICE_BAND_EDGE_HZ: f32 = 7_200.0;

/// Preferred hardware buffer (~5 ms at 48 kHz). If the driver refuses it, a
/// ~10 ms buffer is tried before falling back to the system default.
const PREFERRED_BUFFER_FRAMES: u32 = 240;
const FALLBACK_BUFFER_FRAMES: u32 = 480;

/// Butterworth section Qs for a 4th- and a 6th-order response.
const BUTTERWORTH_4TH_Q: [f32; 2] = [0.541_196, 1.306_563];
const BUTTERWORTH_6TH_Q: [f32; 3] = [0.517_638, std::f32::consts::FRAC_1_SQRT_2, 1.931_852];

/// Cascaded biquads shaping the voice band. A single biquad only rolls off
/// 12 dB/octave, which lets too much of the out-of-band content fold back into
/// the 8 kHz-wide voice stream after decimation.
#[derive(Clone, Copy)]
struct BandFilter {
    sections: [Biquad; 3],
    active: usize,
}

impl BandFilter {
    fn low_pass(rate: f32, cutoff: f32) -> Self {
        Self::build(rate, cutoff, &BUTTERWORTH_6TH_Q, Biquad::low_pass)
    }

    fn high_pass(rate: f32, cutoff: f32) -> Self {
        Self::build(rate, cutoff, &BUTTERWORTH_4TH_Q, Biquad::high_pass)
    }

    fn build(rate: f32, cutoff: f32, qs: &[f32], make: fn(f32, f32, f32) -> Biquad) -> Self {
        let mut sections = [Biquad::default(); 3];
        for (section, &q) in sections.iter_mut().zip(qs) {
            *section = make(rate, cutoff, q);
        }
        Self {
            sections,
            active: qs.len(),
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let mut y = x;
        for section in &mut self.sections[..self.active] {
            y = section.process(y);
        }
        y
    }
}

/// Soft-knee limiter: transparent below 0.8, saturating smoothly above, so
/// gain boosts distort far less than a hard clamp.
#[inline]
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let ax = x.abs();
    if ax <= KNEE {
        x
    } else {
        // Dépasse rarement 1 : la courbe sature sans jamais l'atteindre.
        let over = (ax - KNEE) / (1.0 - KNEE);
        x.signum() * (KNEE + (1.0 - KNEE) * (over / (1.0 + over)))
    }
}

/// Gestionnaire d'erreur des flux `cpal`. Une panne (périphérique débranché,
/// sortie par défaut changée, mise en veille d'un casque Bluetooth…) fait
/// déclencher l'erreur à chaque cycle audio : on la mémorise une fois, avec une
/// seule trace dans le terminal, pour que l'application relance le flux.
fn stream_error_handler(
    failed: Arc<AtomicBool>,
    label: &'static str,
) -> impl FnMut(cpal::StreamError) + Send + 'static {
    move |err| {
        if !failed.swap(true, Ordering::Relaxed) {
            eprintln!("Erreur flux audio {label}: {err}");
        }
    }
}

/// Builds an audio stream with the shortest hardware buffer the driver accepts.
fn build_stream_with_fallback<F>(
    base: &StreamConfig,
    mut build: F,
) -> Result<Stream, cpal::BuildStreamError>
where
    F: FnMut(&StreamConfig) -> Result<Stream, cpal::BuildStreamError>,
{
    for frames in [PREFERRED_BUFFER_FRAMES, FALLBACK_BUFFER_FRAMES] {
        let mut cfg = base.clone();
        cfg.buffer_size = BufferSize::Fixed(frames);
        match build(&cfg) {
            Ok(stream) => return Ok(stream),
            Err(_) => {
                eprintln!("Tampon audio fixe de {frames} échantillons refusé, taille suivante")
            }
        }
    }
    eprintln!("Tampons audio fixes refusés, repli sur le défaut système");
    build(base)
}

/// Chooses the playback configuration: 48 kHz when the device offers it, so
/// PipeWire/ALSA never insert their own resampler between our 16 kHz stream and
/// the hardware (the graph runs at 48 kHz on typical Linux setups). Falls back
/// to the system default when nothing else is available.
fn preferred_output_config(device: &cpal::Device) -> Result<cpal::SupportedStreamConfig, String> {
    fn rank(format: SampleFormat) -> u8 {
        match format {
            SampleFormat::F32 => 3,
            SampleFormat::I16 => 2,
            SampleFormat::U16 => 1,
            _ => 0,
        }
    }

    if let Ok(ranges) = device.supported_output_configs() {
        let mut best: Option<cpal::SupportedStreamConfigRange> = None;
        for range in ranges {
            // Mono ou stéréo : inutile d'écrire sur des canaux surround.
            if rank(range.sample_format()) == 0 || range.channels() > 2 {
                continue;
            }
            if range.min_sample_rate().0 > 48_000 || range.max_sample_rate().0 < 48_000 {
                continue;
            }
            let better = match best.as_ref() {
                None => true,
                Some(current) => rank(range.sample_format()) > rank(current.sample_format()),
            };
            if better {
                best = Some(range);
            }
        }
        if let Some(range) = best {
            return Ok(range.with_sample_rate(cpal::SampleRate(48_000)));
        }
    }

    device
        .default_output_config()
        .map_err(|e| format!("Configuration sortie audio impossible: {e}"))
}

/// Shared telemetry and controls for the wireless mic emitter.
pub struct EmitterState {
    pub running: AtomicBool,
    pub transmitting: AtomicBool,
    pub mic_gain_bits: AtomicU32,
    pub mic_level_bits: AtomicU32,
    pub tx_packets: AtomicU64,
    /// Suppresseur de réaction (larsen) activé depuis l'interface.
    pub feedback_suppressor: AtomicBool,
    /// Le flux micro est tombé en panne : il faut le rouvrir.
    pub stream_failed: Arc<AtomicBool>,
}

impl EmitterState {
    pub fn new(gain: f32) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(true),
            transmitting: AtomicBool::new(false),
            mic_gain_bits: AtomicU32::new(gain.to_bits()),
            mic_level_bits: AtomicU32::new(0.0_f32.to_bits()),
            tx_packets: AtomicU64::new(0),
            feedback_suppressor: AtomicBool::new(true),
            stream_failed: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn set_feedback_suppressor(&self, enabled: bool) {
        self.feedback_suppressor.store(enabled, Ordering::Relaxed);
    }

    pub fn set_transmitting(&self, enabled: bool) {
        self.transmitting.store(enabled, Ordering::Relaxed);
    }

    pub fn set_gain(&self, gain: f32) {
        self.mic_gain_bits
            .store(gain.clamp(0.0, 4.0).to_bits(), Ordering::Relaxed);
    }

    pub fn mic_level(&self) -> f32 {
        f32::from_bits(self.mic_level_bits.load(Ordering::Relaxed))
    }

    pub fn tx_packets(&self) -> u64 {
        self.tx_packets.load(Ordering::Relaxed)
    }

    pub fn stream_failed(&self) -> bool {
        self.stream_failed.load(Ordering::Relaxed)
    }
}

pub struct EmitterHandle {
    pub state: Arc<EmitterState>,
    _stream: Stream,
    encoder_thread: Option<JoinHandle<()>>,
}

impl EmitterHandle {
    pub fn stop(self) {
        self.state.running.store(false, Ordering::Relaxed);
        drop(self._stream);
        if let Some(thread) = self.encoder_thread {
            let _ = thread.join();
        }
    }
}

/// Marque les datagrammes comme « voix » (DSCP EF) : sur un Wi-Fi WMM ou un
/// routeur qui honore la QoS, ils passent devant le trafic ordinaire au lieu de
/// patienter dans la même file que les téléchargements. Meilleur effort : un
/// refus du système est sans conséquence.
#[cfg(unix)]
fn mark_low_latency(socket: &UdpSocket) {
    use std::os::fd::AsRawFd;
    let tos: libc::c_int = 0xB8;
    let (level, option) = match socket.local_addr() {
        Ok(SocketAddr::V6(_)) => (libc::IPPROTO_IPV6, libc::IPV6_TCLASS),
        _ => (libc::IPPROTO_IP, libc::IP_TOS),
    };
    // SAFETY: descripteur valide pour la durée de l'appel, pointeur et taille
    // correspondent à un `c_int`.
    unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            level,
            option,
            (&tos as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

#[cfg(not(unix))]
fn mark_low_latency(_socket: &UdpSocket) {}

fn bind_udp_for_target(target: SocketAddr) -> io::Result<UdpSocket> {
    let (domain, local) = if target.is_ipv4() {
        (
            Domain::IPV4,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        )
    } else {
        (
            Domain::IPV6,
            SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
        )
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    socket.bind(&local.into())?;
    Ok(socket.into())
}

pub fn send_authenticated_alarm(
    target: &str,
    port: u16,
    active: bool,
    command_id: u64,
    key: &str,
) -> Result<(), String> {
    if key.as_bytes().len() < 16 {
        return Err("La clé partagée doit contenir au moins 16 octets.".to_string());
    }
    let addr = resolve_target(target, port)?;
    let socket = bind_udp_for_target(addr).map_err(|e| format!("Erreur socket UDP: {e}"))?;
    mark_low_latency(&socket);
    let bytes = encode_authenticated_alarm(active, command_id, key.as_bytes())?;
    socket
        .send_to(&bytes, addr)
        .map_err(|e| format!("Erreur envoi UDP: {e}"))?;
    Ok(())
}

/// Sends a UDP `Ping` to `target_ip:port` and waits up to `timeout` for the
/// matching `Pong`, returning the measured round-trip time.
///
/// Reports whether the peer actually answered instead of assuming the
/// datagram reached it, so the UI can show latency or a real "no answer" error.
pub fn ping_target(target_ip: &str, port: u16, timeout: Duration) -> Result<Duration, String> {
    let addr = resolve_target(target_ip, port)?;
    let socket = bind_udp_for_target(addr).map_err(|e| format!("Erreur socket UDP: {e}"))?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("Configuration timeout UDP impossible: {e}"))?;

    let sent_at = now_millis();
    let bytes = encode_packet(&Packet::Ping {
        timestamp_ms: sent_at,
    });
    socket
        .send_to(&bytes, addr)
        .map_err(|e| format!("Erreur envoi UDP: {e}"))?;

    let started = Instant::now();
    let mut buf = [0u8; 64];
    loop {
        match socket.recv_from(&mut buf) {
            Ok((len, _)) => {
                if let Some(Packet::Pong { timestamp_ms }) = decode_packet(&buf[..len]) {
                    if timestamp_ms == sent_at {
                        return Ok(started.elapsed());
                    }
                }
                // Datagramme sans rapport : on continue d'attendre le Pong.
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(format!(
                    "Aucune réponse de {addr} après {} ms (IP, port ou pare-feu ?)",
                    timeout.as_millis()
                ));
            }
            Err(e) => return Err(format!("Erreur réception UDP: {e}")),
        }
    }
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Liste les microphones disponibles (noms tels que vus par `cpal`).
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    match host.input_devices() {
        Ok(devices) => devices.filter_map(|device| device.name().ok()).collect(),
        Err(_) => Vec::new(),
    }
}

/// Choisit le microphone demandé, ou le défaut si absent ou non trouvé.
fn select_input_device(requested: Option<&str>) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if let Some(name) = requested.filter(|value| !value.is_empty()) {
        if let Ok(devices) = host.input_devices() {
            for device in devices {
                if device.name().ok().as_deref() == Some(name) {
                    return Ok(device);
                }
            }
        }
    }
    host.default_input_device()
        .ok_or_else(|| "Aucun microphone détecté sur le système".to_string())
}

/// Starts capturing microphone audio and streaming PCM16 frames over UDP.
pub fn start_emitter(
    target_ip: &str,
    port: u16,
    initial_transmitting: bool,
    initial_gain: f32,
    suppress_feedback: bool,
    opus_48khz: bool,
    threaded_encoder: bool,
    device_name: Option<&str>,
) -> Result<EmitterHandle, String> {
    let target_addr = resolve_target(target_ip, port)?;

    let socket = bind_udp_for_target(target_addr)
        .map_err(|e| format!("Impossible d'ouvrir le socket UDP: {e}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|e| format!("Impossible de configurer UDP non-bloquant: {e}"))?;
    mark_low_latency(&socket);

    let device = select_input_device(device_name)?;
    let supported_config = device
        .default_input_config()
        .map_err(|e| format!("Configuration micro impossible: {e}"))?;

    let sample_format = supported_config.sample_format();
    let config: StreamConfig = supported_config.into();
    let channels = config.channels.max(1) as usize;
    let in_rate = config.sample_rate.0.max(8000);

    if !matches!(
        sample_format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
    ) {
        return Err(format!(
            "Format audio micro non supporté: {sample_format:?}"
        ));
    }

    let state = EmitterState::new(initial_gain);
    state.set_transmitting(initial_transmitting);
    state.set_feedback_suppressor(suppress_feedback);

    let state_cb = Arc::clone(&state);
    let mut seq: u32 = 0;
    let mut phase: f64 = 0.0;
    let opus_sample_rate = if opus_48khz { 48_000 } else { AUDIO_SAMPLE_RATE };
    let opus_rate = if opus_48khz {
        OpusRate::Hz48000
    } else {
        OpusRate::Hz16000
    };
    let frame_samples = if opus_48khz {
        OPUS_FRAME_SAMPLES_48KHZ
    } else {
        OPUS_FRAME_SAMPLES
    };
    let mut pending_samples: Vec<i16> = Vec::with_capacity(OPUS_MAX_FRAME_SAMPLES * 2);
    let mut udp_buf: Vec<u8> = Vec::with_capacity(1024);
    // Nettoyage du signal capté : coupe-bas pour retirer le rumble sous la
    // voix, puis anti-repliement avant la décimation vers 16 kHz (sans lui,
    // tout ce qui dépasse 8 kHz se replie dans la bande utile).
    let mut dc_block = BandFilter::high_pass(in_rate as f32, 90.0);
    let mut anti_alias = BandFilter::low_pass(
        in_rate as f32,
        (in_rate as f32 * 0.45).min(VOICE_BAND_EDGE_HZ),
    );
    let mut filtered: Vec<f32> = Vec::with_capacity(2048);
    let mut opus_packet: Vec<u8> = vec![0u8; 512];
    // Anti-larsen : analyse et coupe-bandes appliqués au signal capté, avant
    // décimation et compression, pour casser la boucle au plus tôt.
    let mut suppressor = FeedbackSuppressor::new(in_rate as f32);

    // Optional bounded handoff keeps Opus encoding and UDP writes off the
    // real-time CPAL callback. A full queue drops one frame instead of
    // blocking microphone capture or accumulating latency.
    let (threaded_sender, encoder_thread) = if threaded_encoder {
        let (sender, receiver) =
            mpsc::sync_channel::<(u32, [i16; OPUS_MAX_FRAME_SAMPLES])>(4);
        let worker_socket = socket
            .try_clone()
            .map_err(|e| format!("Impossible de dupliquer le socket UDP: {e}"))?;
        let worker_state = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("mic-opus-encoder".into())
            .spawn(move || {
                let Ok(mut encoder) = Encoder::new(
                    opus_rate,
                    OpusChannels::Mono,
                    OPUS_APPLICATION,
                ) else {
                    eprintln!("Initialisation du codec Opus impossible dans le thread audio");
                    return;
                };
                if encoder
                    .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
                    .is_err()
                {
                    eprintln!("Réglage du débit Opus impossible dans le thread audio");
                    return;
                }
                let _ = encoder.set_inband_fec(true);
                let _ = encoder.set_packet_loss_perc(10);
                let mut encoded = vec![0_u8; 512];
                let mut datagram = Vec::with_capacity(512);
                while let Ok((frame_seq, frame)) = receiver.recv() {
                    if !worker_state.running.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(len) = encoder.encode(&frame[..frame_samples], &mut encoded) else {
                        continue;
                    };
                    encode_opus_into(
                        frame_seq,
                        opus_sample_rate,
                        &encoded[..len],
                        &mut datagram,
                    );
                    if worker_socket.send_to(&datagram, target_addr).is_ok() {
                        worker_state.tx_packets.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })
            .map_err(|e| format!("Impossible de démarrer le thread Opus: {e}"))?;
        (Some(sender), Some(worker))
    } else {
        (None, None)
    };

    // Voix compressée en Opus (32 kbps mono au lieu de 256 kbps de PCM16) :
    // dix fois moins d'airtime Wi-Fi, donc moins de gigue, avec trames de
    // 5 ms pour ne rien ajouter à la latence de paquétisation. La FEC et
    // l'estimation de pertes rendent les coupures isolées quasi inaudibles.
    let mut encoder = Encoder::new(opus_rate, OpusChannels::Mono, OPUS_APPLICATION)
        .map_err(|e| format!("Initialisation du codec Opus impossible: {e}"))?;
    encoder
        .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
        .map_err(|e| format!("Réglage du débit Opus impossible: {e}"))?;
    let _ = encoder.set_inband_fec(true);
    let _ = encoder.set_packet_loss_perc(10);

    let process_mono = move |mono: &[f32]| {
        if !state_cb.running.load(Ordering::Relaxed) {
            return;
        }
        let gain = f32::from_bits(state_cb.mic_gain_bits.load(Ordering::Relaxed));
        let suppress = state_cb.feedback_suppressor.load(Ordering::Relaxed);
        // Réduction de gain calculée au bloc précédent : un larsen fait baisser
        // le gain micro pour casser la boucle sur les gros haut-parleurs.
        let duck = suppressor.duck();

        // Filtres en place dans un tampon réutilisé : aucune allocation dans
        // le callback audio. Le gain est appliqué ici pour que le détecteur de
        // larsen voie le signal réellement envoyé au pair.
        filtered.clear();
        if suppress {
            filtered.extend(mono.iter().map(|&s| {
                suppressor.process(anti_alias.process(dc_block.process(s))) * gain * duck
            }));
        } else {
            suppressor.clear();
            filtered.extend(
                mono.iter()
                    .map(|&s| anti_alias.process(dc_block.process(s)) * gain),
            );
        }

        // Compute RMS VU meter level for UI feedback regardless of PTT state.
        let mut sum_sq = 0.0_f64;
        for &s in &filtered {
            let amplified = s.clamp(-1.0, 1.0) as f64;
            sum_sq += amplified * amplified;
        }
        let rms = if mono.is_empty() {
            0.0
        } else {
            (sum_sq / mono.len() as f64).sqrt() as f32
        };
        state_cb
            .mic_level_bits
            .store((rms * 2.2).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);

        if !state_cb.transmitting.load(Ordering::Relaxed) {
            pending_samples.clear();
            return;
        }

        // Resample to the selected Opus input rate and convert to i16 mono.
        let step = in_rate as f64 / opus_sample_rate as f64;
        while (phase as usize) < filtered.len() {
            let idx = phase as usize;
            let frac = (phase - idx as f64) as f32;
            let s0 = filtered[idx];
            let s1 = if idx + 1 < filtered.len() {
                filtered[idx + 1]
            } else {
                s0
            };
            let interp = s0 + (s1 - s0) * frac;
            pending_samples.push((soft_clip(interp) * i16::MAX as f32) as i16);
            phase += step;
        }
        phase -= filtered.len() as f64;
        if phase < 0.0 {
            phase = 0.0;
        }

        // Encodage direct depuis le tampon : tampons réutilisés, donc aucune
        // allocation par paquet dans le callback temps réel.
        while pending_samples.len() >= frame_samples {
            if let Some(sender) = &threaded_sender {
                let mut frame = [0_i16; OPUS_MAX_FRAME_SAMPLES];
                frame[..frame_samples].copy_from_slice(&pending_samples[..frame_samples]);
                let frame_seq = seq;
                seq = seq.wrapping_add(1);
                let _ = match sender.try_send((frame_seq, frame)) {
                    Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => (),
                };
                pending_samples.drain(..frame_samples);
                continue;
            }
            let Ok(len) = encoder.encode(&pending_samples[..frame_samples], &mut opus_packet)
            else {
                // Refus du codec (trame invalide) : on jette la trame pour
                // éviter de bloquer le flux.
                pending_samples.drain(..frame_samples);
                continue;
            };
            encode_opus_into(seq, opus_sample_rate, &opus_packet[..len], &mut udp_buf);
            if socket.send_to(&udp_buf, target_addr).is_ok() {
                state_cb.tx_packets.fetch_add(1, Ordering::Relaxed);
            }
            pending_samples.drain(..frame_samples);
            seq = seq.wrapping_add(1);
        }
    };

    let process_shared: Arc<Mutex<dyn FnMut(&[f32]) + Send>> = Arc::new(Mutex::new(process_mono));

    let build_input = |cfg: &StreamConfig| -> Result<Stream, cpal::BuildStreamError> {
        match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                cfg,
                {
                    let process = Arc::clone(&process_shared);
                    let mut mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &[f32], _| {
                        downmix_f32_into(data, channels, &mut mono);
                        if let Ok(mut process) = process.lock() {
                            process(&mono);
                        }
                    }
                },
                stream_error_handler(Arc::clone(&state.stream_failed), "micro"),
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                cfg,
                {
                    let process = Arc::clone(&process_shared);
                    let mut mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &[i16], _| {
                        downmix_i16_into(data, channels, &mut mono);
                        if let Ok(mut process) = process.lock() {
                            process(&mono);
                        }
                    }
                },
                stream_error_handler(Arc::clone(&state.stream_failed), "micro"),
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                cfg,
                {
                    let process = Arc::clone(&process_shared);
                    let mut mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &[u16], _| {
                        downmix_u16_into(data, channels, &mut mono);
                        if let Ok(mut process) = process.lock() {
                            process(&mono);
                        }
                    }
                },
                stream_error_handler(Arc::clone(&state.stream_failed), "micro"),
                None,
            ),
            _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
        }
    };

    let stream = build_stream_with_fallback(&config, build_input)
        .map_err(|e| format!("Impossible d'ouvrir le flux micro: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Impossible de démarrer la capture micro: {e}"))?;

    Ok(EmitterHandle {
        state,
        _stream: stream,
        encoder_thread,
    })
}

// Downmixing writes into a caller-owned scratch buffer so the real-time audio
// callback never allocates.
fn downmix_f32_into(data: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    if channels == 1 {
        out.extend_from_slice(data);
        return;
    }
    let inv = 1.0 / channels as f32;
    out.extend(
        data.chunks_exact(channels)
            .map(|frame| frame.iter().copied().sum::<f32>() * inv),
    );
}

fn downmix_i16_into(data: &[i16], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    let scale = 1.0 / (i16::MAX as f32 * channels as f32);
    out.extend(
        data.chunks_exact(channels)
            .map(|frame| frame.iter().map(|&s| s as f32).sum::<f32>() * scale),
    );
}

fn downmix_u16_into(data: &[u16], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    let inv_channels = 1.0 / channels as f32;
    out.extend(data.chunks_exact(channels).map(|frame| {
        let sum: f32 = frame
            .iter()
            .map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0)
            .sum();
        sum * inv_channels
    }));
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;
