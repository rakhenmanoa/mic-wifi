use crate::protocol::{
    decode_packet, encode_opus_into, encode_packet, is_newer_sequence, Packet, AUDIO_SAMPLE_RATE,
    MAX_AUDIO_SAMPLES_PER_PACKET,
};
use audiopus::coder::{Decoder, Encoder, GenericCtl};
use audiopus::{Application, Bitrate, Channels as OpusChannels, SampleRate as OpusRate};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use std::f32::consts::TAU;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

/// Mode du codec. `LowDelay` (CELT seul, sans le délai de compensation de
/// SILK) retire 4 ms de délai algorithmique par rapport à `Voip` : mesuré à
/// 2,5 ms contre 6,5 ms, soit l'équivalent d'un tampon réseau entier. Les trames
/// de 5 ms imposaient déjà CELT ; on ne perd donc rien en qualité de parole.
const OPUS_APPLICATION: Application = Application::LowDelay;

/// Opus frame size: one packet per 5 ms of voice, so compression does not add
/// packetisation delay on top of the 5 ms transport interval.
const OPUS_FRAME_SAMPLES: usize = MAX_AUDIO_SAMPLES_PER_PACKET;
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

/// Second-order RBJ biquad in transposed direct form II: one multiply-add
/// chain per sample, no allocation, safe to keep inside an audio callback.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn low_pass(rate: f32, cutoff: f32, q: f32) -> Self {
        let (cos_w0, alpha) = Self::design_terms(rate, cutoff, q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos_w0) * 0.5 / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: (1.0 - cos_w0) * 0.5 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn high_pass(rate: f32, cutoff: f32, q: f32) -> Self {
        let (cos_w0, alpha) = Self::design_terms(rate, cutoff, q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cos_w0) * 0.5 / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: (1.0 + cos_w0) * 0.5 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Passe-bande à gain unité au centre (RBJ) : sert à isoler une raie.
    fn band_pass(rate: f32, center: f32, q: f32) -> Self {
        let (cos_w0, alpha) = Self::design_terms(rate, center, q);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            b1: 0.0,
            b2: -alpha / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Coupe-bande à raie fine : la voix reste intacte autour de la fréquence
    /// retirée, contrairement à un simple gain négatif.
    fn notch(rate: f32, center: f32, q: f32) -> Self {
        let (cos_w0, alpha) = Self::design_terms(rate, center, q);
        let a0 = 1.0 + alpha;
        Self {
            b0: 1.0 / a0,
            b1: -2.0 * cos_w0 / a0,
            b2: 1.0 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Angular frequency and bandwidth terms shared by both filter shapes.
    fn design_terms(rate: f32, cutoff: f32, q: f32) -> (f32, f32) {
        let cutoff = cutoff.clamp(10.0, rate * 0.45);
        let w0 = std::f32::consts::TAU * cutoff / rate;
        (w0.cos(), w0.sin() / (2.0 * q))
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Suppresseur de réaction (larsen) du micro.
///
/// Un vrai annuleur d'écho est impossible ici : la référence de ce qui sort du
/// haut-parleur distant arrive par le réseau, avec une latence variable et une
/// autre horloge. En revanche un larsen classique est un sifflement tenu, très
/// étroit en fréquence : on le repère avec une banque de passe-bande, puis on
/// pose un coupe-bande fin sur la raie fautive. La boucle est cassée côté micro,
/// avant la compression, et sans ajouter de latence (contrairement à un AEC qui
/// travaille par blocs).
struct FeedbackSuppressor {
    rate: f32,
    /// Fréquences centrales des bandes d'analyse (1/6 d'octave de 150 Hz à 6,8 kHz).
    centers: Vec<f32>,
    detectors: Vec<Biquad>,
    envelope: Vec<f32>,
    total_env: f32,
    /// Échantillons consécutifs où une bande domine le signal.
    sustain: usize,
    engage_samples: usize,
    notches: Vec<Option<Biquad>>,
    /// Secondes de maintien restantes pour chaque coupe-bande.
    holds: Vec<f32>,
    env_alpha: f32,
    /// Réduction de gain automatique pendant un larsen (1,0 = aucun).
    duck: f32,
    /// Bande suivie par le compteur de passages par zéro.
    crossing_band: usize,
    crossing_prev: f32,
    crossing_first: u32,
    crossing_last: u32,
    crossing_count: u32,
    block_pos: u32,
    measure_samples: u32,
    /// Dernière fréquence mesurée sur la raie (Hz), 0 si pas encore de mesure.
    measured_freq: f32,
}

/// Écart entre deux bandes d'analyse : 1/6 d'octave.
const SUPPRESSOR_BAND_RATIO: f32 = 1.122_462;
const SUPPRESSOR_DETECTOR_Q: f32 = 8.0;
/// Coupe-bande moins étroit (Q 15) : un larsen sur un gros haut-parleur
/// dérive légèrement en fréquence, un notch trop fin le manquerait.
const SUPPRESSOR_NOTCH_Q: f32 = 15.0;
/// Fenêtre de mesure de la fréquence du sifflement (passages par zéro).
const SUPPRESSOR_MEASURE_SECS: f32 = 0.04;
/// Réduction maximale du gain micro pendant un larsen.
const SUPPRESSOR_DUCK_MIN: f32 = 0.35;
/// Temps de retour du gain après la fin du larsen (s). Le coupe-bande, lui,
/// reste en place : le gain n'a pas besoin de rester réduit pour autant.
const SUPPRESSOR_DUCK_RECOVER_SECS: f32 = 1.2;
/// Durée de sifflement continu avant d'engager un coupe-bande : un peu plus que
/// la fenêtre de mesure pour que la fréquence soit connue avant d'agir.
const SUPPRESSOR_ENGAGE_SECS: f32 = 0.05;
/// Maintien d'un coupe-bande après la dernière détection : assez long pour ne
/// pas libérer la raie et la laisser siffler à nouveau toutes les secondes.
const SUPPRESSOR_RELEASE_SECS: f32 = 15.0;
/// Constante de temps des enveloppes (s).
const SUPPRESSOR_ENV_SECS: f32 = 0.02;
/// Part de l'énergie totale qu'une bande doit concentrer : un sifflement en
/// concentre presque tout, la parole et le bruit en répartissent beaucoup moins.
/// Abaissé à 0.4 pour les gros HP dont le larsen se mélange au signal utile.
const SUPPRESSOR_DOMINANCE: f32 = 0.4;
/// Une voix ou un instrument tenu a des harmoniques ; un larsen n'en a presque
/// pas. Si la bande à l'octave supérieure porte plus de cette part de l'énergie
/// de la raie, c'est une note, pas un sifflement : on n'y touche pas. Sans ce
/// garde-fou, une note chantée tenue (fondamentale ≈ 70 % de l'énergie)
/// déclenchait un coupe-bande et la voix perdait 14 dB.
const SUPPRESSOR_HARMONIC_LIMIT: f32 = 0.05;
/// Niveau minimal (-55 dBFS) pour ne pas déclencher sur le souffle.
const SUPPRESSOR_MIN_LEVEL: f32 = 3.0e-6;

impl FeedbackSuppressor {
    fn new(rate: f32) -> Self {
        let mut centers = Vec::new();
        // On descend jusqu'à 60 Hz : les gros haut-parleurs font réagir la pièce
        // sur les modes graves, et un larsen peut démarrer dans les basses.
        let mut freq = 60.0_f32;
        while freq < 6_800.0 && freq < rate * 0.45 {
            centers.push(freq);
            freq *= SUPPRESSOR_BAND_RATIO;
        }
        let detectors = centers
            .iter()
            .map(|&c| Biquad::band_pass(rate, c, SUPPRESSOR_DETECTOR_Q))
            .collect();
        let band_count = centers.len();
        Self {
            rate,
            centers,
            detectors,
            envelope: vec![0.0; band_count],
            total_env: 0.0,
            sustain: 0,
            engage_samples: (SUPPRESSOR_ENGAGE_SECS * rate) as usize,
            notches: vec![None; band_count],
            holds: vec![0.0; band_count],
            env_alpha: 1.0 / (SUPPRESSOR_ENV_SECS * rate),
            duck: 1.0,
            crossing_band: usize::MAX,
            crossing_prev: 0.0,
            crossing_first: 0,
            crossing_last: 0,
            crossing_count: 0,
            block_pos: 0,
            measure_samples: (SUPPRESSOR_MEASURE_SECS * rate) as u32,
            measured_freq: 0.0,
        }
    }

    /// Mesure la fréquence de la raie par comptage de passages par zéro de la
    /// bande gagnante. L'interpolation sur les bandes ne donne que ~1 % de
    /// précision, insuffisant pour un coupe-bande à Q 30 : le sifflement
    /// resterait à côté du trou. Le comptage donne ~0,1 %.
    fn track_crossings(&mut self, band: usize, sample: f32) {
        if band != self.crossing_band {
            self.crossing_band = band;
            self.crossing_prev = sample;
            self.crossing_first = 0;
            self.crossing_last = 0;
            self.crossing_count = 0;
            self.block_pos = 0;
            return;
        }
        let sign_changed = (self.crossing_prev <= 0.0) != (sample <= 0.0);
        self.crossing_prev = sample;
        self.block_pos += 1;
        if sign_changed {
            if self.crossing_count == 0 {
                self.crossing_first = self.block_pos;
            }
            self.crossing_last = self.block_pos;
            self.crossing_count += 1;
        }
        if self.block_pos >= self.measure_samples {
            if self.crossing_count >= 4 && self.crossing_last > self.crossing_first {
                let span = (self.crossing_last - self.crossing_first) as f32;
                self.measured_freq =
                    (self.crossing_count - 1) as f32 * self.rate / (2.0 * span);
            }
            self.block_pos = 0;
            self.crossing_count = 0;
        }
    }

    #[cfg(test)]
    fn active_notches(&self) -> usize {
        self.notches.iter().filter(|n| n.is_some()).count()
    }

    /// Fréquence précise du sifflement : interpolation parabolique des énergies
    /// des bandes voisines en échelle logarithmique. Sans elle, une raie située
    /// entre deux bandes tomberait à côté du coupe-bande, trop étroit pour la
    /// rattraper.
    fn peak_frequency(&self, best: usize) -> f32 {
        if best == 0 || best + 1 >= self.centers.len() {
            return self.centers[best];
        }
        let left = self.envelope[best - 1].max(1e-20).ln();
        let center = self.envelope[best].max(1e-20).ln();
        let right = self.envelope[best + 1].max(1e-20).ln();
        let curvature = left - 2.0 * center + right;
        if curvature.abs() < 1e-9 {
            return self.centers[best];
        }
        let offset = (0.5 * (left - right) / curvature).clamp(-0.5, 0.5);
        self.centers[best] * SUPPRESSOR_BAND_RATIO.powf(offset)
    }

    /// Retire tous les coupe-bandes (bouton désactivé).
    fn clear(&mut self) {
        self.notches.iter_mut().for_each(|n| *n = None);
        self.holds.iter_mut().for_each(|h| *h = 0.0);
        self.sustain = 0;
        self.total_env = 0.0;
        self.envelope.iter_mut().for_each(|e| *e = 0.0);
        self.duck = 1.0;
    }

    /// Niveau de réduction de gain à appliquer pendant un larsen.
    pub fn duck(&self) -> f32 {
        self.duck
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let alpha = self.env_alpha;
        self.total_env += alpha * (x * x - self.total_env);

        let mut best = 0usize;
        let mut best_env = 0.0_f32;
        let mut best_band = 0.0_f32;
        for (index, detector) in self.detectors.iter_mut().enumerate() {
            let band = detector.process(x);
            let energy = band * band;
            self.envelope[index] += alpha * (energy - self.envelope[index]);
            if self.envelope[index] > best_env {
                best_env = self.envelope[index];
                best_band = band;
                best = index;
            }
        }

        // Énergie à l'octave supérieure (6 bandes de 1/6 d'octave plus haut) :
        // forte pour une note chantée, quasi nulle pour un sifflement.
        let octave_up = if best + 7 < self.envelope.len() {
            self.envelope[best + 5..=best + 7]
                .iter()
                .cloned()
                .fold(0.0_f32, f32::max)
        } else {
            0.0
        };
        let tonal = octave_up < SUPPRESSOR_HARMONIC_LIMIT * best_env;
        let dominant = best_env > SUPPRESSOR_MIN_LEVEL
            && tonal
            && best_env > SUPPRESSOR_DOMINANCE * self.total_env;
        if dominant {
            self.track_crossings(best, best_band);
            self.sustain += 1;
            if self.sustain >= self.engage_samples {
                if self.notches[best].is_none() {
                    let band_center = self.centers[best];
                    let measured = self.measured_freq;
                    let frequency = if measured > band_center * 0.9
                        && measured < band_center * 1.111
                    {
                        measured
                    } else {
                        self.peak_frequency(best)
                    };
                    self.notches[best] =
                        Some(Biquad::notch(self.rate, frequency, SUPPRESSOR_NOTCH_Q));
                }
                self.holds[best] = SUPPRESSOR_RELEASE_SECS;
                self.sustain = 0;
                // Réduction de gain pour casser la boucle sur les gros HP.
                self.duck = SUPPRESSOR_DUCK_MIN;
            }
        } else {
            self.sustain = 0;
            self.measured_freq = 0.0;
            self.crossing_band = usize::MAX;
        }

        let tick = 1.0 / self.rate;

        // Retour progressif du gain vers 1,0 quand le larsen s'est tu.
        let recover = 1.0 - SUPPRESSOR_DUCK_MIN;
        self.duck += (1.0 - self.duck) * (tick / SUPPRESSOR_DUCK_RECOVER_SECS) * recover;
        self.duck = self.duck.clamp(SUPPRESSOR_DUCK_MIN, 1.0);
        let mut y = x;
        for index in 0..self.notches.len() {
            if self.holds[index] > 0.0 {
                self.holds[index] -= tick;
                if self.holds[index] <= 0.0 {
                    self.notches[index] = None;
                }
            }
            if let Some(filter) = self.notches[index].as_mut() {
                y = filter.process(y);
            }
        }
        y
    }
}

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
struct UnderrunTracker {
    emptied_at: Option<Instant>,
}

impl UnderrunTracker {
    /// Le tampon vient de se vider en pleine lecture.
    fn buffer_emptied(&mut self, now: Instant) {
        self.emptied_at.get_or_insert(now);
    }

    /// Des échantillons sont à nouveau disponibles : renvoie `true` s'il s'agit
    /// de la reprise d'une vraie sous-urne.
    fn samples_available(&mut self, now: Instant) -> bool {
        match self.emptied_at.take() {
            Some(at) => now.duration_since(at) <= UNDERRUN_RESUME_WINDOW,
            None => false,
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
    /// Sample rate announced by the latest audio packet (Hz), used by the
    /// playback thread so a peer sending a different rate still sounds right.
    pub input_rate: AtomicU32,
    /// Réserve minimale demandée par l'utilisateur, en millisecondes. Un réseau
    /// stable supporte la valeur minimale ; sur Wi-Fi instable, l'augmenter
    /// échange un peu de latence contre beaucoup moins de coupures.
    pub prebuffer_ms: AtomicU32,
    /// Le flux de sortie est tombé en panne : il faut le rouvrir.
    pub stream_failed: Arc<AtomicBool>,
}

impl ReceiverState {
    pub fn new(alarm_volume: f32) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(true),
            alarm_active: AtomicBool::new(false),
            alarm_volume_bits: AtomicU32::new(alarm_volume.clamp(0.0, 1.0).to_bits()),
            rx_level_bits: AtomicU32::new(0.0_f32.to_bits()),
            rx_packets: AtomicU64::new(0),
            input_rate: AtomicU32::new(AUDIO_SAMPLE_RATE),
            prebuffer_ms: AtomicU32::new(VOICE_PREBUFFER_MS),
            stream_failed: Arc::new(AtomicBool::new(false)),
        })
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

    pub fn stream_failed(&self) -> bool {
        self.stream_failed.load(Ordering::Relaxed)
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

/// Marque les datagrammes comme « voix » (DSCP EF) : sur un Wi-Fi WMM ou un
/// routeur qui honore la QoS, ils passent devant le trafic ordinaire au lieu de
/// patienter dans la même file que les téléchargements. Meilleur effort : un
/// refus du système est sans conséquence.
#[cfg(unix)]
fn mark_low_latency(socket: &UdpSocket) {
    use std::os::fd::AsRawFd;
    let tos: libc::c_int = 0xB8;
    // SAFETY: descripteur valide pour la durée de l'appel, pointeur et taille
    // correspondent à un `c_int`.
    unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_TOS,
            (&tos as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

#[cfg(not(unix))]
fn mark_low_latency(_socket: &UdpSocket) {}

/// Sends a one-shot control packet (Alarm or Ping) to `target_ip:port`.
pub fn send_control_packet(target_ip: &str, port: u16, packet: &Packet) -> Result<(), String> {
    let addr: SocketAddr = format!("{}:{}", target_ip.trim(), port)
        .parse()
        .map_err(|e| format!("Adresse cible invalide: {e}"))?;
    let socket =
        UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("Erreur socket UDP: {e}"))?;
    mark_low_latency(&socket);
    let bytes = encode_packet(packet);
    socket
        .send_to(&bytes, addr)
        .map_err(|e| format!("Erreur envoi UDP: {e}"))?;
    Ok(())
}

/// Sends a UDP `Ping` to `target_ip:port` and waits up to `timeout` for the
/// matching `Pong`, returning the measured round-trip time.
///
/// Unlike [`send_control_packet`], this reports whether the peer actually
/// answered instead of assuming the datagram reached it, so the UI can show
/// the latency or a real "no answer" error.
pub fn ping_target(target_ip: &str, port: u16, timeout: Duration) -> Result<Duration, String> {
    let addr: SocketAddr = format!("{}:{}", target_ip.trim(), port)
        .parse()
        .map_err(|e| format!("Adresse cible invalide: {e}"))?;
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("Erreur socket UDP: {e}"))?;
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
    device_name: Option<&str>,
) -> Result<EmitterHandle, String> {
    let target_addr: SocketAddr = format!("{}:{}", target_ip.trim(), port)
        .parse()
        .map_err(|e| format!("Adresse cible invalide: {e}"))?;

    let socket = UdpSocket::bind("0.0.0.0:0")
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
        return Err(format!("Format audio micro non supporté: {sample_format:?}"));
    }

    let state = EmitterState::new(initial_gain);
    state.set_transmitting(initial_transmitting);
    state.set_feedback_suppressor(suppress_feedback);


    let state_cb = Arc::clone(&state);
    let mut seq: u32 = 0;
    let mut phase: f64 = 0.0;
    let mut pending_samples: Vec<i16> = Vec::with_capacity(MAX_AUDIO_SAMPLES_PER_PACKET * 2);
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

    // Voix compressée en Opus (32 kbps mono au lieu de 256 kbps de PCM16) :
    // dix fois moins d'airtime Wi-Fi, donc moins de gigue, avec trames de
    // 5 ms pour ne rien ajouter à la latence de paquétisation. La FEC et
    // l'estimation de pertes rendent les coupures isolées quasi inaudibles.
    let mut encoder = Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, OPUS_APPLICATION)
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
            filtered.extend(
                mono.iter()
                    .map(|&s| suppressor.process(anti_alias.process(dc_block.process(s))) * gain * duck),
            );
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

        // Resample from device rate to 16 kHz mono and convert to i16.
        let step = in_rate as f64 / AUDIO_SAMPLE_RATE as f64;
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
        while pending_samples.len() >= OPUS_FRAME_SAMPLES {
            let Ok(len) = encoder.encode(&pending_samples[..OPUS_FRAME_SAMPLES], &mut opus_packet)
            else {
                // Refus du codec (trame invalide) : on jette la trame pour
                // éviter de bloquer le flux.
                pending_samples.drain(..OPUS_FRAME_SAMPLES);
                continue;
            };
            encode_opus_into(seq, AUDIO_SAMPLE_RATE, &opus_packet[..len], &mut udp_buf);
            if socket.send_to(&udp_buf, target_addr).is_ok() {
                state_cb.tx_packets.fetch_add(1, Ordering::Relaxed);
            }
            pending_samples.drain(..OPUS_FRAME_SAMPLES);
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
    let supported_config = preferred_output_config(&device)?;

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
        if out_filter
            .as_ref()
            .is_none_or(|(rate, _)| *rate != in_rate)
        {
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
        while cons.occupied_len() > VOICE_MAX_BUFFER_SAMPLES {
            let _ = cons.try_pop();
        }
        // Asservissement de la réserve : elle doit revenir vers la cible, sinon
        // chaque rafale Wi-Fi laisse sa durée en retard permanent (le curseur
        // « Tampon » ne pouvait alors plus rien changer).
        let occupied = cons.occupied_len();
        if occupied > prebuffer_target + VOICE_DRAIN_COARSE_SAMPLES {
            // Une trame de 5 ms par remplissage : la réserve fond en quelques
            // dizaines de millisecondes, sans coupure longue.
            for _ in 0..VOICE_PREBUFFER_STEP {
                let _ = cons.try_pop();
            }
        } else if occupied > prebuffer_target + VOICE_DRAIN_DEADBAND_SAMPLES {
            // Zone fine : on consomme très légèrement plus vite jusqu'à la
            // cible, sans jamais sauter d'échantillon.
            step *= 1.0 + VOICE_DRAIN_RATIO;
        }
        if buffer_started && cons.occupied_len() == 0 {
            // Tampon vide : on ré-arme. On ne sait pas encore s'il s'agit de
            // gigue ou d'une fin de parole (PTT relâché) : la réserve ne sera
            // élargie que si les paquets reprennent tout de suite.
            buffer_started = false;
            underruns.buffer_emptied(now);
        } else if !buffer_started && cons.occupied_len() > 0 && underruns.samples_available(now) {
            // Reprise rapide : vraie sous-urne, on élargit la réserve (5 ms).
            prebuffer_target =
                (prebuffer_target + VOICE_PREBUFFER_STEP).min(VOICE_MAX_PREBUFFER_SAMPLES);
            last_underrun = Some(now);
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
        out_state
            .rx_level_bits
            .store((rms * 2.2).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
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
                        (*fill.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))(frames, &mut scratch_mono);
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
                        (*fill.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))(frames, &mut scratch_mono);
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
                        (*fill.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))(frames, &mut scratch_mono);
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
    let mut decoder = Decoder::new(OpusRate::Hz16000, OpusChannels::Mono)
        .map_err(|e| format!("Initialisation du décodeur Opus impossible: {e}"))?;

    let udp_state = Arc::clone(&state);
    let udp_thread = thread::spawn(move || {
        let mut buf = [0u8; 2048];
        // 120 ms à 48 kHz : large pour n'importe quelle trame Opus acceptée.
        let mut decode_buf = vec![0i16; 5_760];
        // Dernier numéro de séquence audio accepté : un paquet retardé ou
        // dupliqué (réseau Wi-Fi) est ignoré pour ne pas casser la voix.
        // `seq == 0` marque un redémarrage de l'émetteur.
        let mut last_seq: Option<u32> = None;
        while udp_state.running.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    if let Some(pkt) = decode_packet(&buf[..len]) {
                        udp_state.rx_packets.fetch_add(1, Ordering::Relaxed);
                        match pkt {
                            Packet::Audio {
                                seq,
                                sample_rate,
                                samples,
                            } => {
                                let fresh = last_seq
                                    .is_none_or(|prev| seq == 0 || is_newer_sequence(seq, prev));
                                if !fresh {
                                    continue;
                                }
                                last_seq = Some(seq);
                                if (8_000..=96_000).contains(&sample_rate) {
                                    udp_state.input_rate.store(sample_rate, Ordering::Relaxed);
                                }
                                // Le fil de lecture gère lui-même la gigue
                                // (pré-tampon + écrêtage au-delà de 80 ms).
                                let _ = prod.push_slice(&samples);
                            }
                            Packet::OpusAudio {
                                seq,
                                sample_rate,
                                payload,
                            } => {
                                let fresh = last_seq
                                    .is_none_or(|prev| seq == 0 || is_newer_sequence(seq, prev));
                                if !fresh {
                                    continue;
                                }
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
                                            let _ = prod.push_slice(&decode_buf[..n]);
                                        }
                                    }
                                }
                                last_seq = Some(seq);
                                if (8_000..=96_000).contains(&sample_rate) {
                                    udp_state.input_rate.store(sample_rate, Ordering::Relaxed);
                                }
                                if let Ok(n) = decoder.decode(
                                    Some(payload.as_slice()),
                                    &mut decode_buf[..],
                                    false,
                                ) {
                                    let _ = prod.push_slice(&decode_buf[..n]);
                                }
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
mod tests {
    use super::*;
    use crate::protocol::encode_audio_into;

    fn opus_tone_roundtrip() -> (usize, f32) {
        let mut encoder = Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, OPUS_APPLICATION)
            .expect("encodeur Opus");
        encoder
            .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
            .expect("débit Opus");
        let mut decoder =
            Decoder::new(OpusRate::Hz16000, OpusChannels::Mono).expect("décodeur Opus");

        let mut packet = vec![0u8; 512];
        let mut decoded = vec![0i16; 5_760];
        let mut total = 0usize;
        let mut peak = 0.0_f32;
        for frame in 0..40 {
            let samples: Vec<i16> = (0..OPUS_FRAME_SAMPLES)
                .map(|i| {
                    let n = frame * OPUS_FRAME_SAMPLES + i;
                    let t = n as f32 / AUDIO_SAMPLE_RATE as f32;
                    let s = (TAU * 700.0 * t).sin() * 0.5;
                    (soft_clip(s) * i16::MAX as f32) as i16
                })
                .collect();
            let len = encoder.encode(&samples, &mut packet).expect("encodage Opus");
            total += len;
            let n = decoder
                .decode(Some(&packet[..len]), &mut decoded[..], false)
                .expect("décodage Opus");
            // Les premières trames chauffent le codec : on ignore le début.
            if frame >= 10 {
                for &s in &decoded[..n] {
                    peak = peak.max((s as f32 / i16::MAX as f32).abs());
                }
            }
        }
        (total, peak)
    }

    #[test]
    fn opus_roundtrip_keeps_the_voice_audible_and_shrinks_the_stream() {
        let (bytes, peak) = opus_tone_roundtrip();
        let raw_bytes = 40 * OPUS_FRAME_SAMPLES * 2;
        assert!(peak > 0.2, "tone trop atténué après l'aller-retour Opus: {peak:.3}");
        assert!(
            bytes * 4 < raw_bytes,
            "compression insuffisante: {bytes} octets pour {raw_bytes} en PCM16"
        );
    }

    #[test]
    fn ping_reports_round_trip_time() {
        let responder = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = responder.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let mut buf = [0u8; 64];
            let (len, src) = responder.recv_from(&mut buf).unwrap();
            let Some(Packet::Ping { timestamp_ms }) = decode_packet(&buf[..len]) else {
                panic!("expected a Ping packet");
            };
            let pong = encode_packet(&Packet::Pong { timestamp_ms });
            responder.send_to(&pong, src).unwrap();
        });

        let rtt = ping_target("127.0.0.1", port, Duration::from_millis(500)).unwrap();
        assert!(rtt < Duration::from_millis(500), "rtt trop élevé: {rtt:?}");
        handle.join().unwrap();
    }

    #[test]
    #[ignore = "mesure manuelle : nécessite un périphérique de capture audio"]
    fn measure_packet_cadence() {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let port = sock.local_addr().unwrap().port();
        let handle = start_emitter("127.0.0.1", port, true, 1.0, true, None).expect("micro indisponible");

        let mut arrivals = Vec::new();
        let mut payload_bytes = 0usize;
        let start = Instant::now();
        let mut buf = [0u8; 2048];
        while start.elapsed() < Duration::from_millis(1500) {
            if let Ok((len, _)) = sock.recv_from(&mut buf) {
                arrivals.push(start.elapsed());
                payload_bytes += len.saturating_sub(14);
            }
        }
        handle.stop();

        let gaps: Vec<f64> = arrivals
            .windows(2)
            .map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0)
            .collect();
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        println!(
            "{} paquets, intervalle moyen {:.2} ms, min {:.2} ms, max {:.2} ms, {:.0} octets utiles/paquet",
            arrivals.len(),
            mean,
            gaps.iter().cloned().fold(f64::MAX, f64::min),
            gaps.iter().cloned().fold(0.0, f64::max),
            payload_bytes as f64 / arrivals.len().max(1) as f64
        );
        assert!(!arrivals.is_empty(), "aucun paquet audio reçu");
    }

    fn tone_peak(filter: &mut BandFilter, rate: f32, hz: f32) -> f32 {
        let mut peak = 0.0_f32;
        let settle = (rate * 0.05) as usize;
        for i in 0..(rate * 0.2) as usize {
            let t = i as f32 / rate;
            let y = filter.process((std::f32::consts::TAU * hz * t).sin());
            if i > settle {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn anti_alias_filter_rejects_content_above_the_voice_band() {
        // 12 kHz capturé à 48 kHz : au-delà de la bande 0-8 kHz de la voix.
        let mut lp = BandFilter::low_pass(48_000.0, VOICE_BAND_EDGE_HZ);
        let peak = tone_peak(&mut lp, 48_000.0, 12_000.0);
        assert!(peak < 0.1, "12 kHz insuffisamment atténué: {peak:.3}");
    }

    #[test]
    fn anti_alias_filter_keeps_the_speech_band_intact() {
        let mut lp = BandFilter::low_pass(48_000.0, VOICE_BAND_EDGE_HZ);
        for hz in [300.0, 1_000.0, 3_000.0] {
            let peak = tone_peak(&mut lp, 48_000.0, hz);
            assert!(peak > 0.95, "{hz} Hz trop atténué: {peak:.3}");
        }
    }

    #[test]
    fn dc_block_removes_a_constant_offset() {
        let mut hp = BandFilter::high_pass(48_000.0, 90.0);
        let mut y = 1.0;
        for _ in 0..48_000 {
            y = hp.process(1.0);
        }
        assert!(y.abs() < 0.01, "offset DC restant: {y:.4}");
    }

    /// Amplitude d'une sinusoide a `freq` apres passage dans le suppresseur.
    fn suppressed_peak(suppressor: &mut FeedbackSuppressor, rate: f32, freq: f32) -> f32 {
        let mut peak = 0.0_f32;
        let warmup = (rate * 0.4) as usize;
        let measured = (rate * 0.1) as usize;
        for i in 0..warmup + measured {
            let t = i as f32 / rate;
            let y = suppressor.process((TAU * freq * t).sin() * 0.3);
            if i >= warmup {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn feedback_suppressor_notches_the_howling_tone_and_spares_the_voice() {
        let rate = 16_000.0;

        // Référence : même tonalité, mais suppresseur désactivé (`clear()` à
        // chaque échantillon impossible, on mesure le signal d'entrée brut).
        let clean_peak = 0.3_f32;

        let mut howling = FeedbackSuppressor::new(rate);
        let peak = suppressed_peak(&mut howling, rate, 1_000.0);
        assert!(
            howling.active_notches() >= 1,
            "le sifflement n'a pas engagé de coupe-bande"
        );
        assert!(
            peak < clean_peak * 0.1,
            "sifflement insuffisamment atténué: {peak:.4} contre {clean_peak:.4}"
        );
    }

    #[test]
    fn feedback_suppressor_ignores_broadband_noise() {
        let rate = 16_000.0;
        let mut suppressor = FeedbackSuppressor::new(rate);
        // Bruit pseudo-aléatoire à spectre large : la parole ressemble à ça du
        // point de vue du détecteur, rien ne doit être coupé.
        let mut noise = 0.123_456_7_f32;
        for _ in 0..(rate as usize) {
            noise = (noise * 1.618_034).fract();
            let sample = (noise * 2.0 - 1.0) * 0.2;
            suppressor.process(sample);
        }
        assert_eq!(
            suppressor.active_notches(),
            0,
            "le suppresseur a coupé une bande sur du bruit large"
        );
    }

    #[test]
    fn soft_clip_stays_transparent_below_the_knee_and_bounded_above() {
        for input in [0.2_f32, 0.5, 0.8] {
            assert!((soft_clip(input) - input).abs() < 1e-6);
        }
        for input in [0.9_f32, 1.5, 4.0, -2.0] {
            let y = soft_clip(input);
            assert!(y.abs() < 1.0, "sortie hors échelle: {y}");
            assert_eq!(y.signum(), input.signum());
        }
    }

    #[test]
    #[ignore = "mesure manuelle : nécessite une sortie audio"]
    fn receiver_decodes_and_plays_a_streamed_tone() {
        let port = 45_620;
        let handle = start_receiver(port, 0.0, |_| {}).expect("sortie audio indisponible");
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();

        let mut buf = Vec::new();
        let mut seq = 0u32;
        let mut peak = 0.0_f32;
        for _ in 0..200 {
            let samples: Vec<i16> = (0..MAX_AUDIO_SAMPLES_PER_PACKET)
                .map(|i| {
                    let n = seq as usize * MAX_AUDIO_SAMPLES_PER_PACKET + i;
                    let t = n as f32 / AUDIO_SAMPLE_RATE as f32;
                    ((std::f32::consts::TAU * 1_000.0 * t).sin() * 0.5 * i16::MAX as f32) as i16
                })
                .collect();
            encode_audio_into(seq, AUDIO_SAMPLE_RATE, &samples, &mut buf);
            sender.send_to(&buf, ("127.0.0.1", port)).unwrap();
            seq += 1;
            peak = peak.max(handle.state.rx_level());
            thread::sleep(Duration::from_millis(5));
        }
        // Laisse le tampon de lecture se vider pour capter la fin du flux.
        for _ in 0..100 {
            peak = peak.max(handle.state.rx_level());
            thread::sleep(Duration::from_millis(5));
        }
        let packets = handle.state.rx_packets();
        handle.stop();

        assert_eq!(packets, 200, "paquets audio non tous décodés: {packets}");
        assert!(peak > 0.02, "le flux reçu n'a produit aucun niveau audible: {peak:.3}");
    }

    /// Envoie un flux Opus de 1 kHz à `port` en temps réel et renvoie le délai
    /// entre la première émission et le premier niveau audible en sortie.
    fn measure_receiver_latency(port: u16, prebuffer_ms: u32) -> Duration {
        let handle = start_receiver(port, 0.0, |_| {}).expect("sortie audio indisponible");
        handle.state.set_prebuffer_ms(prebuffer_ms);
        thread::sleep(Duration::from_millis(200));

        let mut encoder = Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, Application::Voip)
            .expect("encodeur Opus");
        encoder
            .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
            .unwrap();
        let mut packet = vec![0u8; 512];
        let mut datagrams: Vec<Vec<u8>> = Vec::new();
        for frame in 0..300u32 {
            let samples: Vec<i16> = (0..OPUS_FRAME_SAMPLES)
                .map(|i| {
                    let n = frame as usize * OPUS_FRAME_SAMPLES + i;
                    let t = n as f32 / AUDIO_SAMPLE_RATE as f32;
                    ((TAU * 1_000.0 * t).sin() * 0.6 * i16::MAX as f32) as i16
                })
                .collect();
            let len = encoder.encode(&samples, &mut packet).expect("encodage Opus");
            let mut datagram = Vec::new();
            encode_opus_into(frame, AUDIO_SAMPLE_RATE, &packet[..len], &mut datagram);
            datagrams.push(datagram);
        }

        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        let frame_period = Duration::from_micros(5_000);
        let start = Instant::now();
        let mut onset = None;
        for (idx, datagram) in datagrams.iter().enumerate() {
            let due = start + frame_period * idx as u32;
            let wait = due.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
            sender.send_to(datagram, ("127.0.0.1", port)).unwrap();
            // Sondage au milliseconde près jusqu'à la trame suivante.
            while Instant::now() < due + frame_period {
                if handle.state.rx_level() > 0.05 {
                    onset = Some(Instant::now().duration_since(start));
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
            if onset.is_some() {
                break;
            }
        }
        handle.stop();
        onset.expect("aucun niveau audible détecté côté récepteur")
    }

    #[test]
    #[ignore = "mesure manuelle : nécessite une sortie audio"]
    fn measure_receiver_latency_against_the_prebuffer_setting() {
        let minimal = measure_receiver_latency(45_731, VOICE_PREBUFFER_MIN_MS);
        let buffered = measure_receiver_latency(45_732, 60);
        println!(
            "latence récepteur mesurée en localhost : {:.1} ms avec {} ms de tampon, {:.1} ms avec 60 ms",
            minimal.as_secs_f64() * 1000.0,
            VOICE_PREBUFFER_MIN_MS,
            buffered.as_secs_f64() * 1000.0
        );
        assert!(
            buffered >= minimal + Duration::from_millis(20),
            "elargir le tampon n'a pas ajoute la latence attendue: {minimal:?} puis {buffered:?}"
        );
    }

    /// Son résiduel après l'arrêt du flux : il mesure directement ce que le
    /// tampon de gigue garde en réserve au moment de l'arrêt.
    fn measure_tail_latency(port: u16, bursty: bool) -> Duration {
        let handle = start_receiver(port, 0.0, |_| {}).expect("sortie audio indisponible");
        handle.state.set_prebuffer_ms(VOICE_PREBUFFER_MIN_MS);
        thread::sleep(Duration::from_millis(200));

        let mut encoder = Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, Application::Voip)
            .expect("encodeur Opus");
        encoder
            .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
            .unwrap();
        let mut packet = vec![0u8; 512];
        let mut datagrams: Vec<Vec<u8>> = Vec::new();
        for frame in 0..1200u32 {
            let samples: Vec<i16> = (0..OPUS_FRAME_SAMPLES)
                .map(|i| {
                    let n = frame as usize * OPUS_FRAME_SAMPLES + i;
                    let t = n as f32 / AUDIO_SAMPLE_RATE as f32;
                    ((TAU * 1_000.0 * t).sin() * 0.6 * i16::MAX as f32) as i16
                })
                .collect();
            let len = encoder
                .encode(&samples, &mut packet)
                .expect("encodage Opus");
            let mut datagram = Vec::new();
            encode_opus_into(frame, AUDIO_SAMPLE_RATE, &packet[..len], &mut datagram);
            datagrams.push(datagram);
        }

        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        let step = Duration::from_micros(5_000);
        let start = Instant::now();
        let push = |sock: &UdpSocket, idx: usize| {
            let due = start + step * idx as u32;
            let wait = due.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
            sock.send_to(&datagrams[idx], ("127.0.0.1", port)).unwrap();
        };

        // 1 s de flux propre.
        let mut sent = 0usize;
        for _ in 0..200 {
            push(&sender, sent);
            sent += 1;
        }
        if bursty {
            // Trous de 200 ms puis 200 ms de trames délivrées d'un coup : ce que
            // fait une radio Wi-Fi qui se rendort entre deux rafales.
            for _ in 0..4 {
                thread::sleep(Duration::from_millis(200));
                for _ in 0..40 {
                    sender
                        .send_to(&datagrams[sent], ("127.0.0.1", port))
                        .unwrap();
                    sent += 1;
                }
            }
            // 3 s de flux redevenu propre : la réserve doit se résorber.
            for _ in 0..600 {
                push(&sender, sent);
                sent += 1;
            }
        }

        let stopped = Instant::now();
        thread::sleep(Duration::from_millis(5));
        while handle.state.rx_level() > 0.05 {
            thread::sleep(Duration::from_millis(1));
        }
        let tail = Instant::now().duration_since(stopped);
        handle.stop();
        tail
    }

    #[test]
    #[ignore = "mesure manuelle : nécessite une sortie audio"]
    fn measure_jitter_buffer_recovery_after_a_wifi_burst() {
        let clean = measure_tail_latency(45_741, false);
        let bursty = measure_tail_latency(45_742, true);
        println!(
            "son résiduel après arrêt du flux : {:.1} ms sur lien propre, {:.1} ms après rafales puis 3 s de flux propre",
            clean.as_secs_f64() * 1000.0,
            bursty.as_secs_f64() * 1000.0
        );
        assert!(
            bursty < clean + Duration::from_millis(40),
            "la rafale Wi-Fi laisse une latence permanente: {clean:?} puis {bursty:?}"
        );
    }

    #[test]
    #[ignore = "mesure manuelle : nécessite une sortie audio"]
    fn report_output_audio_config() {
        let device = cpal::default_host()
            .default_output_device()
            .expect("sortie audio");
        let config = preferred_output_config(&device).expect("configuration sortie");
        println!(
            "sortie retenue : {} Hz, {} canaux, {:?}",
            config.sample_rate().0,
            config.channels(),
            config.sample_format()
        );
    }

    #[test]
    fn ping_times_out_when_peer_does_not_answer() {
        // Socket lié mais silencieux : le datagramme est accepté, aucun Pong.
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let err = ping_target("127.0.0.1", port, Duration::from_millis(100)).unwrap_err();
        assert!(err.contains("Aucune réponse"), "message inattendu: {err}");
    }

    // ------------------------------------------------------------------
    // Mesures : latence algorithmique du codec, boucle de réaction simulée
    // ------------------------------------------------------------------

    /// Bruit blanc déterministe dans [-1, 1].
    fn white_noise(state: &mut u32) -> f32 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// Délai (en échantillons à 16 kHz) entre l'entrée et la sortie d'un
    /// aller-retour Opus, mesuré par intercorrélation sur du bruit.
    fn opus_delay_samples(application: Application) -> (usize, u32) {
        let mut encoder = Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, application)
            .expect("encodeur Opus");
        encoder
            .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
            .expect("débit Opus");
        let lookahead = encoder.lookahead().unwrap_or(0);
        let mut decoder =
            Decoder::new(OpusRate::Hz16000, OpusChannels::Mono).expect("décodeur Opus");

        let mut seed = 7u32;
        let mut input: Vec<f32> = Vec::new();
        let mut output: Vec<f32> = Vec::new();
        let mut packet = vec![0u8; 512];
        let mut decoded = vec![0i16; 5_760];
        for _ in 0..200 {
            let frame: Vec<i16> = (0..OPUS_FRAME_SAMPLES)
                .map(|_| (white_noise(&mut seed) * 0.4 * i16::MAX as f32) as i16)
                .collect();
            input.extend(frame.iter().map(|&s| s as f32));
            let len = encoder.encode(&frame, &mut packet).expect("encodage");
            let n = decoder
                .decode(Some(&packet[..len]), &mut decoded[..], false)
                .expect("décodage");
            output.extend(decoded[..n].iter().map(|&s| s as f32));
        }

        let window = 8_000;
        let start = 2_000;
        let mut best = (0usize, f32::MIN);
        for lag in 0..400 {
            let mut acc = 0.0_f32;
            for i in start..start + window {
                acc += input[i] * output[i + lag];
            }
            if acc > best.1 {
                best = (lag, acc);
            }
        }
        (best.0, lookahead)
    }

    #[test]
    fn low_delay_codec_saves_at_least_3_ms_over_voip() {
        let (voip, _) = opus_delay_samples(Application::Voip);
        let (low, _) = opus_delay_samples(Application::LowDelay);
        println!(
            "délai Opus : Voip {:.2} ms, LowDelay {:.2} ms",
            voip as f32 / 16.0,
            low as f32 / 16.0
        );
        assert!(
            low + 48 <= voip,
            "gain attendu d'au moins 3 ms: Voip {voip} éch., LowDelay {low} éch."
        );
        // Le codec réellement utilisé par l'émetteur est le plus rapide.
        let (used, _) = opus_delay_samples(OPUS_APPLICATION);
        assert_eq!(used, low);
    }

    /// Résultat d'une simulation de boucle micro → haut-parleur → micro.
    #[derive(Debug)]
    struct LoopReport {
        /// Instant (ms) à partir duquel le niveau de sortie reste sous 0,03.
        silenced_after_ms: Option<f32>,
        /// Niveau RMS maximal atteint (le sifflement non maîtrisé sature à ~0,7).
        peak_rms: f32,
        /// Nombre de coupe-bandes engagés en fin de simulation.
        notches: usize,
        /// Réduction de gain moyenne appliquée (1,0 = aucune).
        mean_duck: f32,
        /// RMS de la voix en sortie sur la dernière seconde (voix seule).
        tail_rms: f32,
        /// Niveau RMS de sortie par fenêtre de 100 ms.
        windows: Vec<f32>,
        /// Durée (ms) pendant laquelle la sortie a dépassé 0,03 RMS (audible).
        loud_ms: f32,
    }

    /// Boucle fermée à 48 kHz, blocs de 5 ms : la sortie du suppresseur passe
    /// par un « haut-parleur + pièce » (retard 20 ms, résonance à 1,8 kHz de
    /// gain de boucle 1,6, fuite large de 0,15) et revient dans le micro.
    /// `voice_hz` ajoute une voix chantée tenue (fondamentale + 4 harmoniques).
    fn simulate_loop(
        use_suppressor: bool,
        voice_hz: Option<f32>,
        seconds: f32,
        loop_gain: f32,
        kick: bool,
    ) -> LoopReport {
        let rate = 48_000.0_f32;
        let block = 240usize;
        let delay = 960usize;
        let mut dc = BandFilter::high_pass(rate, 90.0);
        let mut aa = BandFilter::low_pass(rate, VOICE_BAND_EDGE_HZ);
        let mut suppressor = FeedbackSuppressor::new(rate);
        // Résonance de la pièce : passe-bande à gain unité au centre.
        let mut room = Biquad::band_pass(rate, 1_800.0, 40.0);
        let gain = 1.2_f32;

        let mut line = vec![0.0_f32; delay];
        let mut pos = 0usize;
        let mut seed = 99u32;
        let total_blocks = (seconds * rate) as usize / block;
        let mut rms_hist: Vec<f32> = Vec::new();
        let mut duck_sum = 0.0_f32;
        let mut duck_n = 0usize;
        let mut n = 0usize;

        for _ in 0..total_blocks {
            let duck = suppressor.duck();
            let mut sum_sq = 0.0_f64;
            for _ in 0..block {
                let t = n as f32 / rate;
                let mut mic = white_noise(&mut seed) * 0.002;
                // Coup sec / début de parole à 0,3 s qui amorce le larsen.
                if kick && (0.3..0.4).contains(&t) {
                    mic += white_noise(&mut seed) * 0.1;
                }
                if let Some(f0) = voice_hz {
                    for h in 1..=4 {
                        mic += (TAU * f0 * h as f32 * t).sin() * 0.12 / h as f32;
                    }
                }
                let echo = line[pos];
                mic += echo;
                let cleaned = aa.process(dc.process(mic));
                let processed = if use_suppressor {
                    suppressor.process(cleaned) * gain * duck
                } else {
                    cleaned * gain
                };
                let speaker = soft_clip(processed);
                sum_sq += (speaker as f64) * (speaker as f64);
                // Haut-parleur + pièce : résonance fortement amplifiée + fuite.
                line[pos] = room.process(speaker) * loop_gain + speaker * 0.15;
                pos = (pos + 1) % delay;
                n += 1;
            }
            rms_hist.push((sum_sq / block as f64).sqrt() as f32);
            duck_sum += duck;
            duck_n += 1;
        }

        let per_100ms = 20usize; // 20 blocs de 5 ms
        let windows: Vec<f32> = rms_hist
            .chunks(per_100ms)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect();
        let peak_rms = windows.iter().cloned().fold(0.0, f32::max);
        let mut silenced = None;
        if voice_hz.is_none() {
            for (i, _) in windows.iter().enumerate() {
                if windows[i..].iter().all(|&w| w < 0.03) && peak_rms > 0.03 {
                    silenced = Some(i as f32 * 100.0);
                    break;
                }
            }
        }
        let loud_ms = rms_hist.iter().filter(|&&r| r > 0.03).count() as f32 * 5.0;
        let tail = &rms_hist[rms_hist.len().saturating_sub(200)..];
        LoopReport {
            silenced_after_ms: silenced,
            peak_rms,
            notches: suppressor.active_notches(),
            mean_duck: duck_sum / duck_n as f32,
            tail_rms: tail.iter().sum::<f32>() / tail.len() as f32,
            windows,
            loud_ms,
        }
    }

    #[test]
    fn feedback_loop_is_silenced_quickly_without_lasting_gain_loss() {
        for gain in [1.6_f32, 3.0] {
            let off = simulate_loop(false, None, 6.0, gain, true);
            let on = simulate_loop(true, None, 6.0, gain, true);
            println!(
                "gain de boucle {gain}: sans = pic {:.3}, audible {} ms | avec = pic {:.3}, audible {} ms, coupe-bandes {}, gain moyen {:.2}",
                off.peak_rms, off.loud_ms, on.peak_rms, on.loud_ms, on.notches, on.mean_duck
            );
            assert!(off.peak_rms > 0.5, "la simulation doit larsener sans suppresseur");
            assert!(on.peak_rms < 0.1, "pic de larsen trop fort: {:.3}", on.peak_rms);
            assert!(on.loud_ms <= 60.0, "larsen audible {} ms", on.loud_ms);
            assert!(on.tail_rms < 0.005, "larsen résiduel: {:.4}", on.tail_rms);
            // Le gain revient après la détection (le coupe-bande suffit) : avant,
            // il restait réduit à ~0,6 pendant 15 s.
            assert!(on.mean_duck > 0.65, "gain micro trop réduit: {:.2}", on.mean_duck);
        }
    }

    #[test]
    fn a_held_sung_note_is_left_alone() {
        for f0 in [220.0_f32, 330.0, 440.0] {
            // Sans haut-parleur (gain de boucle nul) : tout coupe-bande serait
            // un faux positif sur la voix.
            let sung = simulate_loop(true, Some(f0), 4.0, 0.0, false);
            println!(
                "voix tenue {f0} Hz: coupe-bandes {}, gain moyen {:.2}, voix en sortie {:.4}",
                sung.notches, sung.mean_duck, sung.tail_rms
            );
            assert_eq!(sung.notches, 0, "{f0} Hz : note tenue prise pour un larsen");
            assert!(sung.mean_duck > 0.99, "{f0} Hz : gain réduit à {:.2}", sung.mean_duck);
            assert!(sung.tail_rms > 0.09, "{f0} Hz : voix atténuée à {:.4}", sung.tail_rms);
        }
    }

    #[test]
    fn a_stream_error_is_remembered_so_the_stream_can_be_reopened() {
        let failed = Arc::new(AtomicBool::new(false));
        let mut handler = stream_error_handler(Arc::clone(&failed), "sortie");
        assert!(!failed.load(Ordering::Relaxed));
        handler(cpal::StreamError::DeviceNotAvailable);
        assert!(failed.load(Ordering::Relaxed));
        // Les erreurs répétées (une par cycle audio) restent sans effet de bord.
        handler(cpal::StreamError::DeviceNotAvailable);
        assert!(failed.load(Ordering::Relaxed));
    }

    #[cfg(unix)]
    #[test]
    fn voice_datagrams_are_marked_for_low_latency() {
        use std::os::fd::AsRawFd;
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        mark_low_latency(&socket);
        let mut tos: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_TOS,
                (&mut tos as *mut libc::c_int).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        assert_eq!(tos & 0xFC, 0xB8, "DSCP EF attendu, obtenu {tos:#x}");
    }

    #[test]
    fn push_to_talk_release_is_not_counted_as_an_underrun() {
        let t0 = Instant::now();
        let mut tracker = UnderrunTracker::default();
        // Le tampon se vide quand la touche est relâchée…
        tracker.buffer_emptied(t0);
        // …et les paquets ne reviennent que 3 s plus tard (nouvelle phrase).
        assert!(!tracker.samples_available(t0 + Duration::from_secs(3)));
    }

    #[test]
    fn quick_resume_after_an_empty_buffer_is_a_real_underrun() {
        let t0 = Instant::now();
        let mut tracker = UnderrunTracker::default();
        tracker.buffer_emptied(t0);
        assert!(tracker.samples_available(t0 + Duration::from_millis(40)));
        // L'incident est consommé : pas de double comptage.
        assert!(!tracker.samples_available(t0 + Duration::from_millis(50)));
    }

    #[test]
    fn samples_without_a_prior_empty_buffer_are_not_an_underrun() {
        let mut tracker = UnderrunTracker::default();
        assert!(!tracker.samples_available(Instant::now()));
    }
}
