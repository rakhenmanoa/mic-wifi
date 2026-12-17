/// Second-order RBJ biquad in transposed direct form II: one multiply-add
/// chain per sample, no allocation, safe to keep inside an audio callback.
#[derive(Clone, Copy, Default)]
pub(crate) struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    pub(crate) fn low_pass(rate: f32, cutoff: f32, q: f32) -> Self {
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

    pub(crate) fn high_pass(rate: f32, cutoff: f32, q: f32) -> Self {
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
    pub(crate) fn band_pass(rate: f32, center: f32, q: f32) -> Self {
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
    pub(crate) fn notch(rate: f32, center: f32, q: f32) -> Self {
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
    pub(crate) fn process(&mut self, x: f32) -> f32 {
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
pub(crate) struct FeedbackSuppressor {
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
    /// Fréquence accordée de chaque coupe-bande (Hz).
    notch_freqs: Vec<f32>,
    /// Secondes de maintien restantes pour chaque coupe-bande.
    holds: Vec<f32>,
    env_alpha: f32,
    /// Réduction de gain automatique pendant un larsen (1,0 = aucun).
    duck: f32,
    /// Plancher de la réduction de gain : abaissé quand le larsen revient
    /// malgré le coupe-bande (gros haut-parleur : gain de boucle très élevé).
    duck_limit: f32,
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
const SUPPRESSOR_MEASURE_SECS: f32 = 0.035;
/// Réduction maximale du gain micro pendant un larsen.
const SUPPRESSOR_DUCK_MIN: f32 = 0.35;
/// Temps de retour du gain après la fin du larsen (s). Le coupe-bande, lui,
/// reste en place : le gain n'a pas besoin de rester réduit pour autant.
const SUPPRESSOR_DUCK_RECOVER_SECS: f32 = 1.2;
/// Plancher absolu de la réduction de gain quand le larsen s'acharne.
const SUPPRESSOR_DUCK_FLOOR_MIN: f32 = 0.05;
/// Énergie au-delà de laquelle un larsen déjà coupé est jugé encore audible
/// (≈ -33 dBFS) : seul un sifflement fort fait baisser le plancher de gain.
const SUPPRESSOR_RETRIGGER_LEVEL: f32 = 5.0e-4;
/// Temps de remontée du plancher vers sa valeur nominale (s).
const SUPPRESSOR_DUCK_LIMIT_RECOVER_SECS: f32 = 8.0;
/// Durée de sifflement continu avant d'engager un coupe-bande : un peu plus que
/// la fenêtre de mesure pour que la fréquence soit connue avant d'agir.
const SUPPRESSOR_ENGAGE_SECS: f32 = 0.035;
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
    pub(crate) fn new(rate: f32) -> Self {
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
            notch_freqs: vec![0.0; band_count],
            holds: vec![0.0; band_count],
            env_alpha: 1.0 / (SUPPRESSOR_ENV_SECS * rate),
            duck: 1.0,
            duck_limit: SUPPRESSOR_DUCK_MIN,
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
                self.measured_freq = (self.crossing_count - 1) as f32 * self.rate / (2.0 * span);
            }
            self.block_pos = 0;
            self.crossing_count = 0;
        }
    }

    #[cfg(test)]
    pub(crate) fn active_notches(&self) -> usize {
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
    pub(crate) fn clear(&mut self) {
        self.notches.iter_mut().for_each(|n| *n = None);
        self.holds.iter_mut().for_each(|h| *h = 0.0);
        self.sustain = 0;
        self.total_env = 0.0;
        self.envelope.iter_mut().for_each(|e| *e = 0.0);
        self.duck = 1.0;
        self.duck_limit = SUPPRESSOR_DUCK_MIN;
        self.notch_freqs.iter_mut().for_each(|f| *f = 0.0);
    }

    /// Niveau de réduction de gain à appliquer pendant un larsen.
    pub(crate) fn duck(&self) -> f32 {
        self.duck
    }

    #[inline]
    pub(crate) fn process(&mut self, x: f32) -> f32 {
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
            // Réaction immédiate : dès qu'un sifflement audible se concentre
            // dans une bande, on baisse le gain sans attendre la confirmation
            // (un gros haut-parleur à fort gain de boucle monte très vite).
            if best_env > SUPPRESSOR_RETRIGGER_LEVEL {
                self.duck = self.duck.min(SUPPRESSOR_DUCK_MIN);
            }
            self.track_crossings(best, best_band);
            self.sustain += 1;
            if self.sustain >= self.engage_samples {
                let band_center = self.centers[best];
                let measured = self.measured_freq;
                let frequency = if measured > band_center * 0.9 && measured < band_center * 1.111 {
                    measured
                } else {
                    self.peak_frequency(best)
                };
                let already_notched = self.notches[best].is_some();
                // Si le sifflement a dérivé (autre raie de la pièce, température,
                // déplacement), on réaccorde le coupe-bande au lieu de le laisser
                // à côté de la nouvelle fréquence.
                let retuned = already_notched
                    && (self.notch_freqs[best] - frequency).abs() > self.notch_freqs[best] * 0.003;
                if !already_notched || retuned {
                    self.notches[best] =
                        Some(Biquad::notch(self.rate, frequency, SUPPRESSOR_NOTCH_Q));
                    self.notch_freqs[best] = frequency;
                }
                self.holds[best] = SUPPRESSOR_RELEASE_SECS;
                self.sustain = 0;
                // Réduction de gain pour casser la boucle sur les gros HP.
                // Si le larsen revient fort sur une fréquence déjà coupée,
                // c'est que le gain de boucle est trop fort pour un seul
                // coupe-bande : on abaisse encore le plancher. Un résidu
                // faible laissé par le coupe-bande ne touche pas au gain.
                if already_notched && !retuned {
                    if best_env > SUPPRESSOR_RETRIGGER_LEVEL {
                        self.duck_limit = (self.duck_limit * 0.25).max(SUPPRESSOR_DUCK_FLOOR_MIN);
                        self.duck = self.duck.min(self.duck_limit);
                    }
                } else {
                    self.duck = self.duck.min(self.duck_limit);
                }
            }
        } else {
            self.sustain = 0;
            self.measured_freq = 0.0;
            self.crossing_band = usize::MAX;
        }

        let tick = 1.0 / self.rate;

        // Le plancher remonte lentement quand plus rien ne siffle.
        self.duck_limit +=
            (SUPPRESSOR_DUCK_MIN - self.duck_limit) * (tick / SUPPRESSOR_DUCK_LIMIT_RECOVER_SECS);
        self.duck_limit = self
            .duck_limit
            .clamp(SUPPRESSOR_DUCK_FLOOR_MIN, SUPPRESSOR_DUCK_MIN);
        // Retour progressif du gain vers 1,0 quand le larsen s'est tu.
        let recover = 1.0 - SUPPRESSOR_DUCK_MIN;
        self.duck += (1.0 - self.duck) * (tick / SUPPRESSOR_DUCK_RECOVER_SECS) * recover;
        self.duck = self.duck.clamp(self.duck_limit, 1.0);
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
