use audiopus::coder::{Decoder, GenericCtl};
use audiopus::{Channels as OpusChannels, SampleRate as OpusRate};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{
    build_stream_with_fallback, now_millis, preferred_output_config, soft_clip,
    stream_error_handler, BandFilter, TAU,
};
use crate::protocol::{
    decode_packet, encode_packet, is_newer_sequence, verify_authenticated_alarm, Packet,
    AUDIO_SAMPLE_RATE,
};

/// Opus 48 kHz packets are reduced to the receiver's internal 16 kHz voice
/// buffer. The emitter already band-limits the signal below 7.2 kHz.
fn opus_samples_to_voice_rate(samples: &[i16], sample_rate: u32, output: &mut Vec<i16>) {
    output.clear();
    match sample_rate {
        16_000 => output.extend_from_slice(samples),
        48_000 => output.extend(samples.iter().step_by(3).copied()),
        _ => {}
    }
}

#[derive(Clone, Copy)]
enum LatencyLogRecord {
    Packet {
        time_us: u64,
        source: SocketAddr,
        sequence: u32,
        codec_rate: u32,
        packet_bytes: usize,
        buffered_samples: usize,
        prebuffer_samples: u32,
        audio_samples_dropped: u64,
    },
    Render {
        time_us: u64,
        output_frames: usize,
        buffered_samples: usize,
        prebuffer_samples: u32,
        audio_samples_dropped: u64,
        rx_level: f32,
    },
    Event {
        time_us: u64,
        name: &'static str,
        source: Option<SocketAddr>,
        value: u64,
    },
}

enum LatencyLogCommand {
    Start {
        path: std::path::PathBuf,
        reply: SyncSender<Result<(), String>>,
    },
    Record(LatencyLogRecord),
    Stop {
        dropped_records: u64,
        reply: SyncSender<()>,
    },
}

/// CSV logger whose bounded queue keeps filesystem writes off the audio callback.
pub struct LatencyLogger {
    commands: SyncSender<LatencyLogCommand>,
    active: AtomicBool,
    dropped_records: AtomicU64,
    path: Mutex<Option<std::path::PathBuf>>,
}

impl LatencyLogger {
    fn new() -> io::Result<Arc<Self>> {
        let (commands, receiver) = mpsc::sync_channel(4096);
        thread::Builder::new()
            .name("mic-wifi-latency-log".into())
            .spawn(move || latency_log_writer(receiver))?;
        Ok(Arc::new(Self {
            commands,
            active: AtomicBool::new(false),
            dropped_records: AtomicU64::new(0),
            path: Mutex::new(None),
        }))
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn path(&self) -> String {
        self.path
            .lock()
            .ok()
            .and_then(|path| path.as_ref().map(|path| path.display().to_string()))
            .unwrap_or_default()
    }

    pub fn dropped_records(&self) -> u64 {
        self.dropped_records.load(Ordering::Relaxed)
    }

    pub fn start(&self) -> Result<String, String> {
        if self.is_active() {
            return Ok(self.path());
        }
        let directory = log_directory();
        fs::create_dir_all(&directory)
            .map_err(|error| format!("Création du dossier de mesure impossible : {error}"))?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_micros())
            .unwrap_or_default();
        let path = directory.join(format!("mic-wifi-latence-{timestamp}.csv"));
        let (reply, response) = mpsc::sync_channel(1);
        self.commands
            .send(LatencyLogCommand::Start {
                path: path.clone(),
                reply,
            })
            .map_err(|_| "Le service de journalisation est arrêté.".to_string())?;
        response
            .recv()
            .map_err(|_| "Le fichier de mesure n'a pas pu être ouvert.".to_string())??;
        if let Ok(mut current_path) = self.path.lock() {
            *current_path = Some(path.clone());
        }
        self.dropped_records.store(0, Ordering::Relaxed);
        self.active.store(true, Ordering::Release);
        Ok(path.display().to_string())
    }

    pub fn stop(&self) -> String {
        if self.active.swap(false, Ordering::AcqRel) {
            let (reply, response) = mpsc::sync_channel(1);
            if self
                .commands
                .send(LatencyLogCommand::Stop {
                    dropped_records: self.dropped_records(),
                    reply,
                })
                .is_ok()
            {
                let _ = response.recv();
            }
        }
        self.path()
    }

    fn record_packet(
        &self,
        source: SocketAddr,
        sequence: u32,
        codec_rate: u32,
        packet_bytes: usize,
        buffered_samples: usize,
        prebuffer_samples: u32,
        audio_samples_dropped: u64,
    ) {
        self.record(LatencyLogRecord::Packet {
            time_us: monotonic_micros(),
            source,
            sequence,
            codec_rate,
            packet_bytes,
            buffered_samples,
            prebuffer_samples,
            audio_samples_dropped,
        });
    }

    fn record_render(
        &self,
        output_frames: usize,
        buffered_samples: usize,
        prebuffer_samples: u32,
        audio_samples_dropped: u64,
        rx_level: f32,
    ) {
        self.record(LatencyLogRecord::Render {
            time_us: monotonic_micros(),
            output_frames,
            buffered_samples,
            prebuffer_samples,
            audio_samples_dropped,
            rx_level,
        });
    }

    fn record_event(&self, name: &'static str, source: Option<SocketAddr>, value: u64) {
        self.record(LatencyLogRecord::Event {
            time_us: monotonic_micros(),
            name,
            source,
            value,
        });
    }

    fn record(&self, record: LatencyLogRecord) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        if let Err(TrySendError::Full(_)) =
            self.commands.try_send(LatencyLogCommand::Record(record))
        {
            self.dropped_records.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn log_directory() -> std::path::PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/state"))
        })
        .unwrap_or_else(std::env::temp_dir)
        .join("mic-wifi")
}

fn monotonic_micros() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_micros()
        .min(u64::MAX as u128) as u64
}

fn latency_log_writer(receiver: mpsc::Receiver<LatencyLogCommand>) {
    let mut writer: Option<BufWriter<File>> = None;
    while let Ok(command) = receiver.recv() {
        match command {
            LatencyLogCommand::Start { path, reply } => {
                let result = File::create(&path)
                    .map(BufWriter::new)
                    .and_then(|mut file| {
                        writeln!(
                            file,
                            "event,time_us,source,sequence,codec_rate,packet_bytes,output_frames,buffered_samples,prebuffer_samples,audio_samples_dropped,rx_level,log_records_dropped,detail_value"
                        )?;
                        let mut columns = vec![String::new(); 13];
                        columns[0] = "start".into();
                        columns[1] = monotonic_micros().to_string();
                        writeln!(file, "{}", columns.join(","))?;
                        writer = Some(file);
                        Ok(())
                    })
                    .map_err(|error| format!("Ouverture du journal impossible : {error}"));
                let _ = reply.send(result);
            }
            LatencyLogCommand::Record(record) => {
                if let Some(file) = writer.as_mut() {
                    let _ = write_latency_record(file, record);
                }
            }
            LatencyLogCommand::Stop {
                dropped_records,
                reply,
            } => {
                if let Some(mut file) = writer.take() {
                    let mut columns = vec![String::new(); 13];
                    columns[0] = "stop".into();
                    columns[1] = monotonic_micros().to_string();
                    columns[11] = dropped_records.to_string();
                    let _ = writeln!(file, "{}", columns.join(","));
                    let _ = file.flush();
                }
                let _ = reply.send(());
            }
        }
    }
    if let Some(mut file) = writer {
        let _ = file.flush();
    }
}

fn write_latency_record(writer: &mut BufWriter<File>, record: LatencyLogRecord) -> io::Result<()> {
    match record {
        LatencyLogRecord::Packet {
            time_us,
            source,
            sequence,
            codec_rate,
            packet_bytes,
            buffered_samples,
            prebuffer_samples,
            audio_samples_dropped,
        } => writeln!(
            writer,
            "packet,{time_us},{source},{sequence},{codec_rate},{packet_bytes},,{buffered_samples},{prebuffer_samples},{audio_samples_dropped},,,"
        ),
        LatencyLogRecord::Render {
            time_us,
            output_frames,
            buffered_samples,
            prebuffer_samples,
            audio_samples_dropped,
            rx_level,
        } => writeln!(
            writer,
            "render,{time_us},,,,,{output_frames},{buffered_samples},{prebuffer_samples},{audio_samples_dropped},{rx_level:.6},,"
        ),
        LatencyLogRecord::Event {
            time_us,
            name,
            source,
            value,
        } => {
            let mut columns = vec![String::new(); 13];
            columns[0] = name.into();
            columns[1] = time_us.to_string();
            columns[2] = source.map(|addr| addr.to_string()).unwrap_or_default();
            columns[12] = value.to_string();
            writeln!(writer, "{}", columns.join(","))
        }
    }
}

/// Jitter-buffer targets for the voice path on the receiver (samples at 16 kHz).
/// PREBUFFER (5 à 80 ms, réglable dans l'UI) : réserve minimale avant de
///                    (re)prendre la lecture. Elle est alignée sur un paquet
///                    pour démarrer dès le premier datagramme reçu. Si une
///                    sous-urne survient (gigue Wi-Fi), la cible monte de 5 ms
///                    par incident jusqu'à 30 ms, puis redescend vers la valeur
///                    choisie après 5 s de lecture stable.
/// MAX (80 ms)      : plafond absolu, au-delà on supprime le plus ancien (rafale
///                    Wi-Fi) pour rester en temps réel au lieu d'accumuler.
/// DRAIN            : asservissement qui ramène l'occupation vers la cible. Sans
///                    lui, chaque rafale Wi-Fi laissait sa durée en retard
///                    définitif (mesuré : 80 ms après quelques rafales).
pub const VOICE_PREBUFFER_MS: u32 = 5;
/// Bornes du pré-tampon réglable depuis l'interface (millisecondes).
pub const VOICE_PREBUFFER_MIN_MS: u32 = 5;
pub const VOICE_PREBUFFER_MAX_MS: u32 = 80;
pub const VOICE_PREBUFFER_SAMPLES: usize = (VOICE_PREBUFFER_MS as usize) * 16;
const VOICE_MAX_PREBUFFER_SAMPLES: usize = 480;
const VOICE_PREBUFFER_STEP: usize = 80;
pub const VOICE_MAX_BUFFER_SAMPLES: usize = 1280;
/// Écart toléré au-dessus de la cible avant d'agir (5 ms).
const VOICE_DRAIN_DEADBAND_SAMPLES: usize = 80;
/// Au-delà de cet écart (15 ms), on retire une trame entière (5 ms) par
/// remplissage : la réserve se résorbe en quelques dizaines de millisecondes
/// au lieu de rester bloquée.
const VOICE_DRAIN_COARSE_SAMPLES: usize = 240;
/// Rattrapage fin, appliqué dans la zone morte : on consomme 2 % plus vite,
/// soit 34 centièmes de ton, inaudible sur de la parole, et seulement le temps
/// de revenir à la cible.
const VOICE_DRAIN_RATIO: f64 = 0.02;

/// Fenêtre dans laquelle les paquets doivent reprendre pour qu'un tampon vide
/// compte comme une sous-urne de gigue (et non comme une fin de parole).
const UNDERRUN_RESUME_WINDOW: Duration = Duration::from_millis(150);

/// Distingue une vraie sous-urne de gigue Wi-Fi d'un simple silence.
///
/// Quand l'émetteur est en Push-to-Talk, relâcher la touche arrête les paquets
/// et vide le tampon du récepteur : ce n'est pas un incident réseau. Compter
/// chaque relâchement comme une sous-urne gonflait la réserve de 5 ms à chaque
/// phrase (jusqu'à 30 ms). Le tampon vide est donc seulement *mémorisé* ; il ne
/// compte que si des échantillons reviennent presque aussitôt.
#[derive(Default)]
pub(crate) struct UnderrunTracker {
    emptied_at: Option<Instant>,
}

impl UnderrunTracker {
    /// Le tampon vient de se vider en pleine lecture.
    pub(crate) fn buffer_emptied(&mut self, now: Instant) {
        self.emptied_at.get_or_insert(now);
    }

    /// Des échantillons sont à nouveau disponibles : renvoie `true` s'il s'agit
    /// de la reprise d'une vraie sous-urne.
    pub(crate) fn samples_available(&mut self, now: Instant) -> bool {
        match self.emptied_at.take() {
            Some(at) => now.duration_since(at) <= UNDERRUN_RESUME_WINDOW,
            None => false,
        }
    }
}

/// Shared telemetry and controls for the wireless mic receiver & siren.
pub struct ReceiverState {
    pub running: AtomicBool,
    pub alarm_active: AtomicBool,
    pub alarm_volume_bits: AtomicU32,
    pub rx_level_bits: AtomicU32,
    pub rx_packets: AtomicU64,
    /// Échantillons écartés à l'insertion ou pendant le rattrapage du tampon.
    pub rx_buffer_dropped: AtomicU64,
    /// Sample rate announced by the latest audio packet (Hz), used by the
    /// playback thread so a peer sending a different rate still sounds right.
    pub input_rate: AtomicU32,
    /// Réserve minimale demandée par l'utilisateur, en millisecondes. Un réseau
    /// stable supporte la valeur minimale ; sur Wi-Fi instable, l'augmenter
    /// échange un peu de latence contre beaucoup moins de coupures.
    pub prebuffer_ms: AtomicU32,
    /// Target including the adaptive jitter margin, in 16 kHz samples.
    pub effective_prebuffer_samples: AtomicU32,
    pub buffered_samples: AtomicU32,
    pub latency_logger: Arc<LatencyLogger>,
    /// Le flux de sortie est tombé en panne : il faut le rouvrir.
    pub stream_failed: Arc<AtomicBool>,
}

impl ReceiverState {
    pub fn new(alarm_volume: f32) -> Result<Arc<Self>, String> {
        let latency_logger = LatencyLogger::new()
            .map_err(|error| format!("Démarrage du journal de latence impossible : {error}"))?;
        Ok(Arc::new(Self {
            running: AtomicBool::new(true),
            alarm_active: AtomicBool::new(false),
            alarm_volume_bits: AtomicU32::new(alarm_volume.clamp(0.0, 1.0).to_bits()),
            rx_level_bits: AtomicU32::new(0.0_f32.to_bits()),
            rx_packets: AtomicU64::new(0),
            rx_buffer_dropped: AtomicU64::new(0),
            input_rate: AtomicU32::new(AUDIO_SAMPLE_RATE),
            prebuffer_ms: AtomicU32::new(VOICE_PREBUFFER_MS),
            effective_prebuffer_samples: AtomicU32::new(VOICE_PREBUFFER_SAMPLES as u32),
            buffered_samples: AtomicU32::new(0),
            latency_logger,
            stream_failed: Arc::new(AtomicBool::new(false)),
        }))
    }

    /// Sets the user-requested jitter-buffer floor, in milliseconds.
    pub fn set_prebuffer_ms(&self, ms: u32) {
        self.prebuffer_ms.store(
            ms.clamp(VOICE_PREBUFFER_MIN_MS, VOICE_PREBUFFER_MAX_MS),
            Ordering::Relaxed,
        );
    }

    /// Current jitter-buffer floor in samples (16 samples per millisecond).
    pub fn prebuffer_samples(&self) -> usize {
        (self
            .prebuffer_ms
            .load(Ordering::Relaxed)
            .clamp(VOICE_PREBUFFER_MIN_MS, VOICE_PREBUFFER_MAX_MS) as usize)
            * 16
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

    pub fn rx_buffer_dropped(&self) -> u64 {
        self.rx_buffer_dropped.load(Ordering::Relaxed)
    }

    pub fn stream_failed(&self) -> bool {
        self.stream_failed.load(Ordering::Relaxed)
    }

    pub fn latency_log_active(&self) -> bool {
        self.latency_logger.is_active()
    }

    pub fn start_latency_log(&self) -> Result<String, String> {
        self.latency_logger.start()
    }

    pub fn stop_latency_log(&self) -> String {
        self.latency_logger.stop()
    }
}

pub struct ReceiverHandle {
    pub state: Arc<ReceiverState>,
    _stream: Stream,
    udp_thread: Option<JoinHandle<()>>,
    debug_thread: Option<JoinHandle<()>>,
}

impl ReceiverHandle {
    pub fn stop(mut self) {
        self.state.stop_latency_log();
        self.state.running.store(false, Ordering::Relaxed);
        if let Some(handle) = self.udp_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.debug_thread.take() {
            let _ = handle.join();
        }
        drop(self._stream);
    }
}

/// Prefer one dual-stack IPv6 socket. Fall back to IPv4-only on platforms that
/// do not support dual-stack UDP sockets.
fn bind_udp_receiver(port: u16) -> io::Result<UdpSocket> {
    let ipv6_local = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port);
    let ipv6 = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP)).and_then(|socket| {
        socket.set_only_v6(false)?;
        socket.bind(&ipv6_local.into())?;
        Ok(socket)
    });
    match ipv6 {
        Ok(socket) => Ok(socket.into()),
        Err(ipv6_error) => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|ipv4_error| {
            io::Error::new(
                ipv4_error.kind(),
                format!("IPv6 indisponible ({ipv6_error}); IPv4 impossible ({ipv4_error})"),
            )
        }),
    }
}

/// Starts listening on UDP `port`, playing incoming voice audio and optional alarm siren.
#[cfg(test)]
pub fn start_receiver<F>(
    port: u16,
    initial_alarm_volume: f32,
    alarm_key: String,
    on_alarm_changed: F,
) -> Result<ReceiverHandle, String>
where
    F: Fn(bool) + Send + 'static,
{
    start_receiver_inner(
        port,
        None,
        initial_alarm_volume,
        alarm_key,
        on_alarm_changed,
    )
}

/// Starts a receiver with a second UDP port dedicated to diagnostic Ping/Pong.
pub fn start_receiver_with_debug_port<F>(
    port: u16,
    debug_port: u16,
    initial_alarm_volume: f32,
    alarm_key: String,
    on_alarm_changed: F,
) -> Result<ReceiverHandle, String>
where
    F: Fn(bool) + Send + 'static,
{
    start_receiver_inner(
        port,
        Some(debug_port),
        initial_alarm_volume,
        alarm_key,
        on_alarm_changed,
    )
}

fn start_receiver_inner<F>(
    port: u16,
    debug_port: Option<u16>,
    initial_alarm_volume: f32,
    alarm_key: String,
    on_alarm_changed: F,
) -> Result<ReceiverHandle, String>
where
    F: Fn(bool) + Send + 'static,
{
    let socket = bind_udp_receiver(port)
        .map_err(|e| format!("Impossible d'écouter sur le port UDP {port}: {e}"))?;
    socket
        .set_read_timeout(Some(Duration::from_millis(50)))
        .map_err(|e| format!("Configuration timeout UDP impossible: {e}"))?;
    let debug_socket = debug_port
        .map(|debug_port| {
            let socket = bind_udp_receiver(debug_port).map_err(|error| {
                format!("Impossible d'écouter sur le port de diagnostic UDP {debug_port}: {error}")
            })?;
            socket
                .set_read_timeout(Some(Duration::from_millis(100)))
                .map_err(|error| format!("Configuration du port diagnostic impossible: {error}"))?;
            Ok::<_, String>(socket)
        })
        .transpose()?;

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "Aucun haut-parleur / sortie audio détecté".to_string())?;
    let supported_config = preferred_output_config(&device)?;

    let sample_format = supported_config.sample_format();
    let config: StreamConfig = supported_config.into();
    let channels = config.channels.max(1) as usize;
    let out_rate = config.sample_rate.0.max(8000);

    if !matches!(
        sample_format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
    ) {
        return Err(format!(
            "Format audio sortie non supporté: {sample_format:?}"
        ));
    }

    let state = ReceiverState::new(initial_alarm_volume)?;
    let rb = HeapRb::<i16>::new(AUDIO_SAMPLE_RATE as usize);
    let (mut prod, mut cons) = rb.split();

    let out_state = Arc::clone(&state);
    let render_logger = Arc::clone(&state.latency_logger);

    let mut resample_acc: f64 = 0.0;
    let mut current_sample: f32 = 0.0;
    let mut next_sample: f32 = 0.0;
    let mut siren_phase: f32 = 0.0;
    let mut siren_lfo_phase: f32 = 0.0;
    // Rampe anti-clic (montée/descente douce quand la voix démarre ou se tait)
    // et filtre de sortie anti-image de l'interpolation.
    let mut voice_gain: f32 = 0.0;
    let mut out_filter: Option<(u32, BandFilter)> = None;
    // Pré-tampon adaptatif : démarre au minimum puis s'élargit si la gigue
    // Wi-Fi provoque des sous-urnes, et redescend quand le réseau est stable.
    let mut prebuffer_target = VOICE_PREBUFFER_SAMPLES;
    let mut last_underrun: Option<Instant> = None;
    let mut underruns = UnderrunTracker::default();
    let mut last_decay = Instant::now();
    let mut buffer_started = false;
    let mut output_was_active: Option<bool> = None;

    let fill_mono = move |out_len: usize, out_mono: &mut Vec<f32>| {
        out_mono.clear();
        out_mono.reserve(out_len);

        let alarm_on = out_state.alarm_active.load(Ordering::Relaxed);
        let alarm_vol = f32::from_bits(out_state.alarm_volume_bits.load(Ordering::Relaxed));
        // Le débit d'entrée peut changer d'un émetteur à l'autre : on le relit
        // à chaque remplissage au lieu de supposer 16 kHz en dur.
        let in_rate = out_state
            .input_rate
            .load(Ordering::Relaxed)
            .clamp(8_000, 96_000);
        let mut step = in_rate as f64 / out_rate as f64;
        let mut sum_sq = 0.0_f64;
        // Une sous-urne ne produit plus un saut brutal : la voix s'éteint en
        // 4 ms et remonte de même quand les paquets reviennent.
        let ramp = 1.0 / (0.004 * out_rate as f32);
        // L'interpolation linéaire laisse passer des images au-delà de la
        // bande utile : on les coupe sans toucher au contenu parlé.
        let band_edge = 0.45 * in_rate.min(out_rate) as f32;
        if out_filter.as_ref().is_none_or(|(rate, _)| *rate != in_rate) {
            out_filter = Some((in_rate, BandFilter::low_pass(out_rate as f32, band_edge)));
        }

        let now = Instant::now();
        // Plancher choisi par l'utilisateur : la cible adaptative ne descend
        // jamais sous lui et s'y recale dès qu'il change.
        let prebuffer_floor = out_state.prebuffer_samples();
        if prebuffer_target < prebuffer_floor {
            prebuffer_target = prebuffer_floor;
        }

        // Filet de sécurité contre une accumulation sans fin.
        let mut dropped = 0_u64;
        while cons.occupied_len() > VOICE_MAX_BUFFER_SAMPLES {
            if cons.try_pop().is_some() {
                dropped += 1;
            }
        }
        // Asservissement de la réserve : elle doit revenir vers la cible, sinon
        // chaque rafale Wi-Fi laisse sa durée en retard permanent (le curseur
        // « Tampon » ne pouvait alors plus rien changer).
        let occupied = cons.occupied_len();
        if occupied > prebuffer_target + VOICE_DRAIN_COARSE_SAMPLES {
            // Une trame de 5 ms par remplissage : la réserve fond en quelques
            // dizaines de millisecondes, sans coupure longue.
            for _ in 0..VOICE_PREBUFFER_STEP {
                if cons.try_pop().is_some() {
                    dropped += 1;
                }
            }
        } else if occupied > prebuffer_target + VOICE_DRAIN_DEADBAND_SAMPLES {
            // Zone fine : on consomme très légèrement plus vite jusqu'à la
            // cible, sans jamais sauter d'échantillon.
            step *= 1.0 + VOICE_DRAIN_RATIO;
        }
        if dropped > 0 {
            out_state
                .rx_buffer_dropped
                .fetch_add(dropped, Ordering::Relaxed);
            render_logger.record_event("audio_buffer_trimmed", None, dropped);
        }
        if buffer_started && cons.occupied_len() == 0 {
            // Tampon vide : on ré-arme. On ne sait pas encore s'il s'agit de
            // gigue ou d'une fin de parole (PTT relâché) : la réserve ne sera
            // élargie que si les paquets reprennent tout de suite.
            buffer_started = false;
            underruns.buffer_emptied(now);
            render_logger.record_event("audio_buffer_underrun", None, occupied as u64);
        } else if !buffer_started && cons.occupied_len() > 0 && underruns.samples_available(now) {
            // Reprise rapide : vraie sous-urne, on élargit la réserve (5 ms).
            prebuffer_target =
                (prebuffer_target + VOICE_PREBUFFER_STEP).min(VOICE_MAX_PREBUFFER_SAMPLES);
            last_underrun = Some(now);
            render_logger.record_event("audio_buffer_recovered", None, cons.occupied_len() as u64);
        } else if now.duration_since(last_decay) >= Duration::from_secs(5) {
            // 5 s sans sous-urne : on redescend vers la réserve choisie.
            last_decay = now;
            let stable =
                last_underrun.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5));
            if stable {
                prebuffer_target = prebuffer_target
                    .saturating_sub(VOICE_PREBUFFER_STEP)
                    .max(prebuffer_floor);
            }
        }
        if !buffer_started && cons.occupied_len() >= prebuffer_target {
            buffer_started = true;
        }
        out_state.effective_prebuffer_samples.store(
            prebuffer_target.min(u32::MAX as usize) as u32,
            Ordering::Relaxed,
        );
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
            let target = if voice_ready { 1.0 } else { 0.0 };
            voice_gain += (target - voice_gain).clamp(-ramp, ramp);
            let voice = (current_sample + (next_sample - current_sample) * frac) * voice_gain;

            let siren = if alarm_on {
                // Two-tone / swept emergency siren between 680 Hz and 1180 Hz at 2.4 Hz.
                siren_lfo_phase = (siren_lfo_phase + 2.4 / out_rate as f32) % 1.0;
                let freq = if siren_lfo_phase < 0.5 { 680.0 } else { 1180.0 };
                siren_phase = (siren_phase + freq / out_rate as f32) % 1.0;
                (siren_phase * TAU).sin() * alarm_vol * 0.65
            } else {
                0.0
            };

            let clean_voice = match out_filter.as_mut() {
                Some((_, filter)) => filter.process(voice),
                None => voice,
            };
            let mixed = soft_clip(clean_voice + siren);
            sum_sq += (mixed as f64) * (mixed as f64);
            out_mono.push(mixed);
        }

        let rms = if out_len == 0 {
            0.0
        } else {
            (sum_sq / out_len as f64).sqrt() as f32
        };
        let output_active = rms > 0.001;
        if output_was_active != Some(output_active) {
            render_logger.record_event(
                if output_active {
                    "audio_output_active"
                } else {
                    "audio_output_silent"
                },
                None,
                (rms * 1_000_000.0) as u64,
            );
            output_was_active = Some(output_active);
        }
        out_state
            .rx_level_bits
            .store((rms * 2.2).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        let buffered_samples = cons.occupied_len();
        out_state.buffered_samples.store(
            buffered_samples.min(u32::MAX as usize) as u32,
            Ordering::Relaxed,
        );
        render_logger.record_render(
            out_len,
            buffered_samples,
            prebuffer_target.min(u32::MAX as usize) as u32,
            out_state.rx_buffer_dropped.load(Ordering::Relaxed),
            (rms * 2.2).clamp(0.0, 1.0),
        );
    };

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
                        (*fill.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))(
                            frames,
                            &mut scratch_mono,
                        );
                        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
                            let s = scratch_mono[i];
                            frame.fill(s);
                        }
                    }
                },
                stream_error_handler(Arc::clone(&state.stream_failed), "sortie"),
                None,
            ),
            SampleFormat::I16 => device.build_output_stream(
                cfg,
                {
                    let fill = Arc::clone(&fill_shared);
                    let mut scratch_mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &mut [i16], _| {
                        let frames = data.len() / channels;
                        (*fill.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))(
                            frames,
                            &mut scratch_mono,
                        );
                        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
                            let s = (scratch_mono[i] * i16::MAX as f32) as i16;
                            frame.fill(s);
                        }
                    }
                },
                stream_error_handler(Arc::clone(&state.stream_failed), "sortie"),
                None,
            ),
            SampleFormat::U16 => device.build_output_stream(
                cfg,
                {
                    let fill = Arc::clone(&fill_shared);
                    let mut scratch_mono: Vec<f32> = Vec::with_capacity(2048);
                    move |data: &mut [u16], _| {
                        let frames = data.len() / channels;
                        (*fill.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))(
                            frames,
                            &mut scratch_mono,
                        );
                        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
                            let s = ((scratch_mono[i] * 0.5 + 0.5) * u16::MAX as f32) as u16;
                            frame.fill(s);
                        }
                    }
                },
                stream_error_handler(Arc::clone(&state.stream_failed), "sortie"),
                None,
            ),
            _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
        }
    };

    let stream = build_stream_with_fallback(&config, build_output)
        .map_err(|e| format!("Impossible d'ouvrir le flux audio sortie: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Impossible de démarrer la lecture audio: {e}"))?;

    // Décodeur Opus du flux entrant. Un pair plus ancien peut encore envoyer
    // du PCM16 brut : les deux formats restent acceptés.
    let udp_state = Arc::clone(&state);
    let packet_logger = Arc::clone(&state.latency_logger);
    let udp_thread = thread::spawn(move || {
        let mut buf = [0u8; 2048];
        // 120 ms à 48 kHz : large pour n'importe quelle trame Opus acceptée.
        let mut decode_buf = vec![0i16; 5_760];
        // Les séquences et l'état Opus sont isolés par pair UDP : deux sources
        // ne se font plus rejeter mutuellement leurs paquets.
        let mut last_seq_by_source: HashMap<SocketAddr, u32> = HashMap::new();
        let mut decoders: HashMap<SocketAddr, (Decoder, u32)> = HashMap::new();
        let mut voice_samples = Vec::with_capacity(240);
        let mut last_audio_seen: HashMap<SocketAddr, Instant> = HashMap::new();
        let mut last_alarm_command_by_ip: HashMap<IpAddr, u64> = HashMap::new();
        let mut invalid_datagrams = 0_u64;
        while udp_state.running.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    let decoded = decode_packet(&buf[..len]);
                    if decoded.is_none() {
                        invalid_datagrams = invalid_datagrams.saturating_add(1);
                        if invalid_datagrams == 1 || invalid_datagrams.is_power_of_two() {
                            packet_logger.record_event(
                                "invalid_datagram",
                                Some(src),
                                invalid_datagrams,
                            );
                        }
                    }
                    if let Some(pkt) = decoded {
                        udp_state.rx_packets.fetch_add(1, Ordering::Relaxed);
                        match &pkt {
                            Packet::Audio {
                                seq, sample_rate, ..
                            }
                            | Packet::OpusAudio {
                                seq, sample_rate, ..
                            } => {
                                packet_logger.record_packet(
                                    src,
                                    *seq,
                                    *sample_rate,
                                    len,
                                    udp_state.buffered_samples.load(Ordering::Relaxed) as usize,
                                    udp_state
                                        .effective_prebuffer_samples
                                        .load(Ordering::Relaxed),
                                    udp_state.rx_buffer_dropped.load(Ordering::Relaxed),
                                );
                            }
                            _ => {}
                        }
                        if matches!(&pkt, Packet::Audio { .. } | Packet::OpusAudio { .. }) {
                            let now = Instant::now();
                            last_audio_seen.retain(|_, seen| {
                                now.duration_since(*seen) < Duration::from_secs(60)
                            });
                            last_seq_by_source
                                .retain(|source, _| last_audio_seen.contains_key(source));
                            decoders.retain(|source, _| last_audio_seen.contains_key(source));
                            if !last_audio_seen.contains_key(&src) && last_audio_seen.len() >= 32 {
                                if let Some(oldest) = last_audio_seen
                                    .iter()
                                    .min_by_key(|(_, seen)| **seen)
                                    .map(|(source, _)| *source)
                                {
                                    last_audio_seen.remove(&oldest);
                                    last_seq_by_source.remove(&oldest);
                                    decoders.remove(&oldest);
                                }
                            }
                            last_audio_seen.insert(src, now);
                        }
                        match pkt {
                            Packet::Audio {
                                seq,
                                sample_rate,
                                samples,
                            } => {
                                let last_seq = last_seq_by_source.get(&src).copied();
                                let fresh = last_seq.is_none_or(|prev| {
                                    (seq == 0 && prev != 0) || is_newer_sequence(seq, prev)
                                });
                                if !fresh {
                                    packet_logger.record_event(
                                        "audio_packet_reordered",
                                        Some(src),
                                        u64::from(seq),
                                    );
                                    continue;
                                }
                                last_seq_by_source.insert(src, seq);
                                if (8_000..=96_000).contains(&sample_rate) {
                                    udp_state.input_rate.store(sample_rate, Ordering::Relaxed);
                                }
                                // Le fil de lecture gère lui-même la gigue
                                // (pré-tampon + écrêtage au-delà de 80 ms).
                                let written = prod.push_slice(&samples);
                                let dropped = samples.len().saturating_sub(written);
                                udp_state
                                    .rx_buffer_dropped
                                    .fetch_add(dropped as u64, Ordering::Relaxed);
                                if dropped > 0 {
                                    packet_logger.record_event(
                                        "audio_buffer_overflow",
                                        Some(src),
                                        dropped as u64,
                                    );
                                }
                            }
                            Packet::OpusAudio {
                                seq,
                                sample_rate,
                                payload,
                            } => {
                                let last_seq = last_seq_by_source.get(&src).copied();
                                let fresh = last_seq.is_none_or(|prev| {
                                    (seq == 0 && prev != 0) || is_newer_sequence(seq, prev)
                                });
                                if !fresh {
                                    packet_logger.record_event(
                                        "audio_packet_reordered",
                                        Some(src),
                                        u64::from(seq),
                                    );
                                    continue;
                                }
                                let opus_rate = match sample_rate {
                                    16_000 => OpusRate::Hz16000,
                                    48_000 => OpusRate::Hz48000,
                                    _ => {
                                        packet_logger.record_event(
                                            "unsupported_opus_rate",
                                            Some(src),
                                            u64::from(sample_rate),
                                        );
                                        continue;
                                    }
                                };
                                if decoders
                                    .get(&src)
                                    .is_none_or(|(_, rate)| *rate != sample_rate)
                                {
                                    let Ok(new_decoder) =
                                        Decoder::new(opus_rate, OpusChannels::Mono)
                                    else {
                                        packet_logger.record_event(
                                            "opus_decoder_init_error",
                                            Some(src),
                                            u64::from(seq),
                                        );
                                        continue;
                                    };
                                    decoders.insert(src, (new_decoder, sample_rate));
                                }
                                let Some((decoder, _)) = decoders.get_mut(&src) else {
                                    continue;
                                };
                                // `seq == 0` : l'émetteur a redémarré. Le décodeur
                                // repart d'un état propre et aucun trou n'est comblé.
                                let restarted = seq == 0 && last_seq.is_some_and(|prev| prev != 0);
                                if restarted {
                                    let _ = decoder.reset_state();
                                }
                                // Trou de gigue : le codec comble les trames
                                // manquantes (PLC) au lieu de laisser un blanc.
                                if let Some(prev) = last_seq.filter(|_| !restarted) {
                                    let gap = seq.wrapping_sub(prev);
                                    for _ in 1..gap.min(4) {
                                        if let Ok(n) = decoder.decode(
                                            None::<&[u8]>,
                                            &mut decode_buf[..],
                                            false,
                                        ) {
                                            opus_samples_to_voice_rate(
                                                &decode_buf[..n],
                                                sample_rate,
                                                &mut voice_samples,
                                            );
                                            let written = prod.push_slice(&voice_samples);
                                            udp_state.rx_buffer_dropped.fetch_add(
                                                voice_samples.len().saturating_sub(written) as u64,
                                                Ordering::Relaxed,
                                            );
                                        }
                                    }
                                }
                                last_seq_by_source.insert(src, seq);
                                udp_state
                                    .input_rate
                                    .store(AUDIO_SAMPLE_RATE, Ordering::Relaxed);
                                match decoder.decode(
                                    Some(payload.as_slice()),
                                    &mut decode_buf[..],
                                    false,
                                ) {
                                    Ok(n) => {
                                        opus_samples_to_voice_rate(
                                            &decode_buf[..n],
                                            sample_rate,
                                            &mut voice_samples,
                                        );
                                        let written = prod.push_slice(&voice_samples);
                                        let dropped = voice_samples.len().saturating_sub(written);
                                        udp_state
                                            .rx_buffer_dropped
                                            .fetch_add(dropped as u64, Ordering::Relaxed);
                                        if dropped > 0 {
                                            packet_logger.record_event(
                                                "audio_buffer_overflow",
                                                Some(src),
                                                dropped as u64,
                                            );
                                        }
                                    }
                                    Err(_) => packet_logger.record_event(
                                        "opus_decode_error",
                                        Some(src),
                                        u64::from(seq),
                                    ),
                                }
                            }
                            Packet::Alarm { .. } => {
                                // Les commandes historiques non signées ne
                                // peuvent plus modifier l'état de l'alarme.
                            }
                            Packet::AuthenticatedAlarm {
                                active,
                                command_id,
                                tag,
                            } => {
                                if alarm_key.as_bytes().len() < 16
                                    || !verify_authenticated_alarm(
                                        active,
                                        command_id,
                                        &tag,
                                        alarm_key.as_bytes(),
                                    )
                                {
                                    continue;
                                }
                                // Fenêtre de validité anti-rejeu ; les deux
                                // appareils doivent avoir une horloge réglée.
                                let now = now_millis();
                                let tolerance_ms = 5 * 60 * 1000;
                                if command_id.abs_diff(now) > tolerance_ms {
                                    continue;
                                }
                                let source_ip = src.ip();
                                if last_alarm_command_by_ip
                                    .get(&source_ip)
                                    .is_some_and(|previous| command_id <= *previous)
                                {
                                    continue;
                                }
                                last_alarm_command_by_ip.insert(source_ip, command_id);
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

    let debug_thread = if let Some(socket) = debug_socket {
        let debug_state = Arc::clone(&state);
        let debug_logger = Arc::clone(&state.latency_logger);
        match thread::Builder::new()
            .name("mic-wifi-debug-port".into())
            .spawn(move || {
                let mut buffer = [0u8; 64];
                while debug_state.running.load(Ordering::Relaxed) {
                    match socket.recv_from(&mut buffer) {
                        Ok((len, source)) => {
                            if let Some(Packet::Ping { timestamp_ms }) =
                                decode_packet(&buffer[..len])
                            {
                                debug_logger.record_event(
                                    "diagnostic_ping_received",
                                    Some(source),
                                    timestamp_ms,
                                );
                                let response = encode_packet(&Packet::Pong { timestamp_ms });
                                match socket.send_to(&response, source) {
                                    Ok(sent) => debug_logger.record_event(
                                        "diagnostic_pong_sent",
                                        Some(source),
                                        sent as u64,
                                    ),
                                    Err(_) => debug_logger.record_event(
                                        "diagnostic_pong_send_error",
                                        Some(source),
                                        0,
                                    ),
                                }
                            }
                        }
                        Err(error)
                            if error.kind() == io::ErrorKind::WouldBlock
                                || error.kind() == io::ErrorKind::TimedOut => {}
                        Err(error) => {
                            eprintln!("Erreur port diagnostic UDP: {error}");
                            thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
            }) {
            Ok(handle) => Some(handle),
            Err(error) => {
                state.running.store(false, Ordering::Relaxed);
                let _ = udp_thread.join();
                return Err(format!("Démarrage du port diagnostic impossible : {error}"));
            }
        }
    } else {
        None
    };

    Ok(ReceiverHandle {
        state,
        _stream: stream,
        udp_thread: Some(udp_thread),
        debug_thread,
    })
}
