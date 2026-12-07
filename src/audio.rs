use crate::protocol::{
    encode_audio_into, encode_packet, decode_packet, Packet, AUDIO_SAMPLE_RATE,
    MAX_AUDIO_SAMPLES_PER_PACKET,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use std::f32::consts::TAU;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Jitter-buffer targets for the voice path on the receiver (samples at 16 kHz).
/// PREBUFFER (20 ms) : échantillons en réserve avant de (re)prendre la lecture,
///                     pour masquer la gigue Wi-Fi sans crépitement.
/// MAX (80 ms)       : au-delà, on supprime le plus ancien (rafale Wi-Fi) pour
///                     rester en temps réel au lieu d'accumuler jusqu'à ~200 ms.
/// La profondeur nominale se stabilise autour de 40 ms entre les deux seuils.
pub const VOICE_PREBUFFER_SAMPLES: usize = 320;
pub const VOICE_MAX_BUFFER_SAMPLES: usize = 1280;

/// Shared telemetry and controls for the wireless mic emitter.
pub struct EmitterState {
    pub running: AtomicBool,
    pub transmitting: AtomicBool,
    pub mic_gain_bits: AtomicU32,
    pub mic_level_bits: AtomicU32,
    pub tx_packets: AtomicU64,
}

impl EmitterState {
    pub fn new(gain: f32) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(true),
            transmitting: AtomicBool::new(false),
            mic_gain_bits: AtomicU32::new(gain.to_bits()),
            mic_level_bits: AtomicU32::new(0.0_f32.to_bits()),
            tx_packets: AtomicU64::new(0),
        })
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
}

pub struct EmitterHandle {
    pub state: Arc<EmitterState>,
    _stream: Stream,
}

impl EmitterHandle {
    pub fn stop(self) {
        self.state.running.store(false, Ordering::Relaxed);
        drop(self._stream);
    }
}

/// Shared telemetry and controls for the wireless mic receiver & siren.
pub struct ReceiverState {
    pub running: AtomicBool,
    pub alarm_active: AtomicBool,
    pub alarm_volume_bits: AtomicU32,
    pub rx_level_bits: AtomicU32,
    pub rx_packets: AtomicU64,
}

impl ReceiverState {
    pub fn new(alarm_volume: f32) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(true),
            alarm_active: AtomicBool::new(false),
            alarm_volume_bits: AtomicU32::new(alarm_volume.clamp(0.0, 1.0).to_bits()),
            rx_level_bits: AtomicU32::new(0.0_f32.to_bits()),
            rx_packets: AtomicU64::new(0),
        })
    }

    pub fn set_alarm_active(&self, active: bool) {
        self.alarm_active.store(active, Ordering::Relaxed);
    }

    pub fn set_alarm_volume(&self, volume: f32) {
        self.alarm_volume_bits
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn rx_level(&self) -> f32 {
        f32::from_bits(self.rx_level_bits.load(Ordering::Relaxed))
    }

    pub fn rx_packets(&self) -> u64 {
        self.rx_packets.load(Ordering::Relaxed)
    }
}

pub struct ReceiverHandle {
    pub state: Arc<ReceiverState>,
    _stream: Stream,
    udp_thread: Option<JoinHandle<()>>,
}

impl ReceiverHandle {
    pub fn stop(mut self) {
        self.state.running.store(false, Ordering::Relaxed);
        if let Some(handle) = self.udp_thread.take() {
            let _ = handle.join();
        }
        drop(self._stream);
    }
}

/// Sends a one-shot control packet (Alarm or Ping) to `target_ip:port`.
pub fn send_control_packet(target_ip: &str, port: u16, packet: &Packet) -> Result<(), String> {
    let addr: SocketAddr = format!("{}:{}", target_ip.trim(), port)
        .parse()
        .map_err(|e| format!("Adresse cible invalide: {e}"))?;
    let socket =
        UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("Erreur socket UDP: {e}"))?;
    let bytes = encode_packet(packet);
    socket
        .send_to(&bytes, addr)
        .map_err(|e| format!("Erreur envoi UDP: {e}"))?;
    Ok(())
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Starts capturing microphone audio and streaming PCM16 frames over UDP.
pub fn start_emitter(
    target_ip: &str,
    port: u16,
    initial_transmitting: bool,
    initial_gain: f32,
) -> Result<EmitterHandle, String> {
    let target_addr: SocketAddr = format!("{}:{}", target_ip.trim(), port)
        .parse()
        .map_err(|e| format!("Adresse cible invalide: {e}"))?;

    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("Impossible d'ouvrir le socket UDP: {e}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|e| format!("Impossible de configurer UDP non-bloquant: {e}"))?;

    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "Aucun microphone détecté sur le système".to_string())?;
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
        return Err(format!("Format audio micro non supporté: {sample_format:?}"));
    }

    let state = EmitterState::new(initial_gain);
    state.set_transmitting(initial_transmitting);

    let err_fn = |err| {
        eprintln!("Erreur flux audio micro: {err}");
    };

    let state_cb = Arc::clone(&state);
    let mut seq: u32 = 0;
    let mut phase: f64 = 0.0;
    let mut pending_samples: Vec<i16> = Vec::with_capacity(MAX_AUDIO_SAMPLES_PER_PACKET * 2);
    let mut udp_buf: Vec<u8> = Vec::with_capacity(1024);

    let process_mono = move |mono: &[f32]| {
        if !state_cb.running.load(Ordering::Relaxed) {
            return;
        }
        let gain = f32::from_bits(state_cb.mic_gain_bits.load(Ordering::Relaxed));

        // Compute RMS VU meter level for UI feedback regardless of PTT state.
        let mut sum_sq = 0.0_f64;
        for &s in mono {
            let amplified = (s * gain).clamp(-1.0, 1.0) as f64;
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

        // Resample from device rate to 16 kHz mono and convert to i16.
        let step = in_rate as f64 / AUDIO_SAMPLE_RATE as f64;
        while (phase as usize) < mono.len() {
            let idx = phase as usize;
            let frac = (phase - idx as f64) as f32;
            let s0 = mono[idx];
            let s1 = if idx + 1 < mono.len() { mono[idx + 1] } else { s0 };
            let interp = (s0 + (s1 - s0) * frac) * gain;
            let sample_i16 = (interp.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            pending_samples.push(sample_i16);
            phase += step;
        }
        phase -= mono.len() as f64;
        if phase < 0.0 {
            phase = 0.0;
        }

        while pending_samples.len() >= MAX_AUDIO_SAMPLES_PER_PACKET {
            let chunk: Vec<i16> = pending_samples.drain(..MAX_AUDIO_SAMPLES_PER_PACKET).collect();
            encode_audio_into(seq, AUDIO_SAMPLE_RATE, &chunk, &mut udp_buf);
            if socket.send_to(&udp_buf, target_addr).is_ok() {
                state_cb.tx_packets.fetch_add(1, Ordering::Relaxed);
            }
            seq = seq.wrapping_add(1);
        }
    };

    // Tampon matériel réduit (~10 ms à 48 kHz) avec repli automatique sur le
    // défaut du système si le pilote refuse la taille demandée.
    let mut fixed_cfg = config.clone();
    fixed_cfg.buffer_size = BufferSize::Fixed(480);

    let process_shared: Arc<Mutex<dyn FnMut(&[f32]) + Send>> = Arc::new(Mutex::new(process_mono));

    let build_input = |cfg: &StreamConfig| -> Result<Stream, cpal::BuildStreamError> {
        match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                cfg,
                {
                    let process = Arc::clone(&process_shared);
                    move |data: &[f32], _| {
                        let mono = downmix_f32(data, channels);
                        (*process.lock().unwrap())(&mono);
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                cfg,
                {
                    let process = Arc::clone(&process_shared);
                    move |data: &[i16], _| {
                        let mono = downmix_i16(data, channels);
                        (*process.lock().unwrap())(&mono);
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                cfg,
                {
                    let process = Arc::clone(&process_shared);
                    move |data: &[u16], _| {
                        let mono = downmix_u16(data, channels);
                        (*process.lock().unwrap())(&mono);
                    }
                },
                err_fn,
                None,
            ),
            _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
        }
    };

    let stream = match build_input(&fixed_cfg) {
        Ok(stream) => stream,
        Err(_) => {
            eprintln!("Taille de tampon micro fixe refusée, repli sur le défaut système");
            build_input(&config)
                .map_err(|e| format!("Impossible d'ouvrir le flux micro: {e}"))?
        }
    };

    stream
        .play()
        .map_err(|e| format!("Impossible de démarrer la capture micro: {e}"))?;

    Ok(EmitterHandle {
        state,
        _stream: stream,
    })
}

/// Starts listening on UDP `port`, playing incoming voice audio and optional alarm siren.
pub fn start_receiver<F>(
    port: u16,
    initial_alarm_volume: f32,
    on_alarm_changed: F,
) -> Result<ReceiverHandle, String>
where
    F: Fn(bool) + Send + 'static,
{
    let socket = UdpSocket::bind(format!("0.0.0.0:{port}"))
        .map_err(|e| format!("Impossible d'écouter sur le port UDP {port}: {e}"))?;
    socket
        .set_read_timeout(Some(Duration::from_millis(50)))
        .map_err(|e| format!("Configuration timeout UDP impossible: {e}"))?;

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "Aucun haut-parleur / sortie audio détecté".to_string())?;
    let supported_config = device
        .default_output_config()
        .map_err(|e| format!("Configuration sortie audio impossible: {e}"))?;

    let sample_format = supported_config.sample_format();
    let config: StreamConfig = supported_config.into();
    let channels = config.channels.max(1) as usize;
    let out_rate = config.sample_rate.0.max(8000);

    if !matches!(
        sample_format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
    ) {
        return Err(format!("Format audio sortie non supporté: {sample_format:?}"));
    }

    let state = ReceiverState::new(initial_alarm_volume);
    let rb = HeapRb::<i16>::new(AUDIO_SAMPLE_RATE as usize);
    let (mut prod, mut cons) = rb.split();

    let out_state = Arc::clone(&state);
    let err_fn = |err| {
        eprintln!("Erreur flux audio sortie: {err}");
    };

    let mut resample_acc: f64 = 0.0;
    let mut current_sample: f32 = 0.0;
    let mut next_sample: f32 = 0.0;
    let mut siren_phase: f32 = 0.0;
    let mut siren_lfo_phase: f32 = 0.0;
    let step = AUDIO_SAMPLE_RATE as f64 / out_rate as f64;
    // Pré-tampon armé : la voix ne démarre qu'avec PREBUFFER échantillons en réserve.
    let mut buffer_started = false;

    let mut fill_mono = move |out_len: usize, out_mono: &mut Vec<f32>| {
        out_mono.clear();
        out_mono.reserve(out_len);

        let alarm_on = out_state.alarm_active.load(Ordering::Relaxed);
        let alarm_vol = f32::from_bits(out_state.alarm_volume_bits.load(Ordering::Relaxed));
        let mut sum_sq = 0.0_f64;

        // Après une rafale Wi-Fi, on supprime le plus ancien pour rester en
        // temps réel (la sirène, elle, n'est jamais supprimée).
        while cons.occupied_len() > VOICE_MAX_BUFFER_SAMPLES {
            let _ = cons.try_pop();
        }
        if buffer_started && cons.occupied_len() == 0 {
            buffer_started = false; // sous-urne : on ré-amorce le pré-tampon
        }
        if !buffer_started && cons.occupied_len() >= VOICE_PREBUFFER_SAMPLES {
            buffer_started = true;
        }
        let voice_ready = buffer_started;

        for _ in 0..out_len {
            resample_acc += step;
            while resample_acc >= 1.0 {
                resample_acc -= 1.0;
                current_sample = next_sample;
                next_sample = if voice_ready {
                    cons.try_pop()
                        .map(|s| s as f32 / i16::MAX as f32)
                        .unwrap_or(0.0)
                } else {
                    0.0
                };
            }
            let frac = resample_acc as f32;
            let voice = current_sample + (next_sample - current_sample) * frac;

            let siren = if alarm_on {
                // Two-tone / swept emergency siren between 680 Hz and 1180 Hz at 2.4 Hz.
                siren_lfo_phase = (siren_lfo_phase + 2.4 / out_rate as f32) % 1.0;
                let freq = if siren_lfo_phase < 0.5 { 680.0 } else { 1180.0 };
                siren_phase = (siren_phase + freq / out_rate as f32) % 1.0;
                (siren_phase * TAU).sin() * alarm_vol * 0.65
            } else {
                0.0
            };

            let mixed = (voice + siren).clamp(-1.0, 1.0);
            sum_sq += (mixed as f64) * (mixed as f64);
            out_mono.push(mixed);
        }

        let rms = if out_len == 0 {
            0.0
        } else {
            (sum_sq / out_len as f64).sqrt() as f32
        };
        out_state
            .rx_level_bits
            .store((rms * 2.2).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    };

    // Tampon matériel réduit (~10 ms à 48 kHz) avec repli automatique sur le
    // défaut du système si le pilote refuse la taille demandée.
    let mut fixed_cfg = config.clone();
    fixed_cfg.buffer_size = BufferSize::Fixed(480);

    let fill_shared: Arc<Mutex<dyn FnMut(usize, &mut Vec<f32>) + Send>> =
        Arc::new(Mutex::new(fill_mono));

    let build_output = |cfg: &StreamConfig| -> Result<Stream, cpal::BuildStreamError> {
        match sample_format {
            SampleFormat::F32 => device.build_output_stream(
                cfg,
                {
                    let fill = Arc::clone(&fill_shared);
                    let mut scratch_mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &mut [f32], _| {
                        let frames = data.len() / channels;
                        (*fill.lock().unwrap())(frames, &mut scratch_mono);
                        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
                            let s = scratch_mono[i];
                            frame.fill(s);
                        }
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_output_stream(
                cfg,
                {
                    let fill = Arc::clone(&fill_shared);
                    let mut scratch_mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &mut [i16], _| {
                        let frames = data.len() / channels;
                        (*fill.lock().unwrap())(frames, &mut scratch_mono);
                        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
                            let s = (scratch_mono[i] * i16::MAX as f32) as i16;
                            frame.fill(s);
                        }
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_output_stream(
                cfg,
                {
                    let fill = Arc::clone(&fill_shared);
                    let mut scratch_mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &mut [u16], _| {
                        let frames = data.len() / channels;
                        (*fill.lock().unwrap())(frames, &mut scratch_mono);
                        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
                            let s = ((scratch_mono[i] * 0.5 + 0.5) * u16::MAX as f32) as u16;
                            frame.fill(s);
                        }
                    }
                },
                err_fn,
                None,
            ),
            _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
        }
    };

    let stream = match build_output(&fixed_cfg) {
        Ok(stream) => stream,
        Err(_) => {
            eprintln!("Taille de tampon sortie fixe refusée, repli sur le défaut système");
            build_output(&config)
                .map_err(|e| format!("Impossible d'ouvrir le flux audio sortie: {e}"))?
        }
    };

    stream
        .play()
        .map_err(|e| format!("Impossible de démarrer la lecture audio: {e}"))?;

    let udp_state = Arc::clone(&state);
    let udp_thread = thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while udp_state.running.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    if let Some(pkt) = decode_packet(&buf[..len]) {
                        udp_state.rx_packets.fetch_add(1, Ordering::Relaxed);
                        match pkt {
                            Packet::Audio { samples, .. } => {
                                // Le fil de lecture gère lui-même la gigue
                                // (pré-tampon + écrêtage au-delà de 80 ms).
                                let _ = prod.push_slice(&samples);
                            }
                            Packet::Alarm { active } => {
                                let prev = udp_state.alarm_active.swap(active, Ordering::Relaxed);
                                if prev != active {
                                    on_alarm_changed(active);
                                }
                            }
                            Packet::Ping { timestamp_ms } => {
                                let pong = encode_packet(&Packet::Pong { timestamp_ms });
                                let _ = socket.send_to(&pong, src);
                            }
                            Packet::Pong { .. } => {}
                        }
                    }
                }
                Err(ref e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => {
                    eprintln!("Erreur réception UDP: {e}");
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
    });

    Ok(ReceiverHandle {
        state,
        _stream: stream,
        udp_thread: Some(udp_thread),
    })
}

fn downmix_f32(data: &[f32], channels: usize) -> Vec<f32> {
    if channels == 1 {
        return data.to_vec();
    }
    let inv = 1.0 / channels as f32;
    data.chunks_exact(channels)
        .map(|frame| frame.iter().copied().sum::<f32>() * inv)
        .collect()
}

fn downmix_i16(data: &[i16], channels: usize) -> Vec<f32> {
    let scale = 1.0 / (i16::MAX as f32 * channels as f32);
    data.chunks_exact(channels)
        .map(|frame| frame.iter().map(|&s| s as f32).sum::<f32>() * scale)
        .collect()
}

fn downmix_u16(data: &[u16], channels: usize) -> Vec<f32> {
    let inv_channels = 1.0 / channels as f32;
    data.chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame
                .iter()
                .map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0)
                .sum();
            sum * inv_channels
        })
        .collect()
}
