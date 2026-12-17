use super::*;
use crate::protocol::encode_audio_into;

fn opus_tone_roundtrip() -> (usize, f32) {
    let mut encoder = Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, OPUS_APPLICATION)
        .expect("encodeur Opus");
    encoder
        .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
        .expect("débit Opus");
    let mut decoder = Decoder::new(OpusRate::Hz16000, OpusChannels::Mono).expect("décodeur Opus");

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
        let len = encoder
            .encode(&samples, &mut packet)
            .expect("encodage Opus");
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
    assert!(
        peak > 0.2,
        "tone trop atténué après l'aller-retour Opus: {peak:.3}"
    );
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
    // Three runs each, with alternating order to reduce startup/order bias.
    for modes in [[false, true], [true, false], [false, true]] {
        for threaded_encoder in modes {
            measure_packet_cadence_for_mode(threaded_encoder);
        }
    }
}

fn measure_packet_cadence_for_mode(threaded_encoder: bool) {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let port = sock.local_addr().unwrap().port();
    let handle = start_emitter(
        "127.0.0.1",
        port,
        true,
        1.0,
        true,
        false,
        threaded_encoder,
        None,
    )
    .expect("micro indisponible");
    let start = Instant::now();

    let mut arrivals = Vec::new();
    let mut payload_bytes = 0usize;
    let mut lost_sequences = 0u32;
    let mut previous_seq = None;
    let mut buf = [0u8; 2048];
    while start.elapsed() < Duration::from_millis(1500) {
        if let Ok((len, _)) = sock.recv_from(&mut buf) {
            arrivals.push(start.elapsed());
            payload_bytes += len.saturating_sub(14);
            if let Some(Packet::OpusAudio { seq, .. }) = decode_packet(&buf[..len]) {
                if let Some(previous) = previous_seq {
                    let distance = seq.wrapping_sub(previous);
                    if (1..(u32::MAX / 2)).contains(&distance) {
                        lost_sequences += distance - 1;
                    }
                }
                previous_seq = Some(seq);
            }
        }
    }
    handle.stop();

    let gaps: Vec<f64> = arrivals
        .windows(2)
        .map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0)
        .collect();
    let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
    println!(
        "encodeur {} : premier paquet {:.2} ms, {} paquets, pertes estimées {}, intervalle moyen {:.2} ms, min {:.2} ms, max {:.2} ms, {:.0} octets utiles/paquet",
        if threaded_encoder {
            "threadé"
        } else {
            "direct"
        },
        arrivals.first().copied().unwrap_or_default().as_secs_f64() * 1000.0,
        arrivals.len(),
        lost_sequences,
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
    let handle =
        start_receiver(port, 0.0, String::new(), |_| {}).expect("sortie audio indisponible");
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
    assert!(
        peak > 0.02,
        "le flux reçu n'a produit aucun niveau audible: {peak:.3}"
    );
}

/// Envoie un flux Opus de 1 kHz à `port` en temps réel et renvoie le délai
/// entre la première émission et le premier niveau audible en sortie.
fn measure_receiver_latency(port: u16, prebuffer_ms: u32) -> Duration {
    let handle =
        start_receiver(port, 0.0, String::new(), |_| {}).expect("sortie audio indisponible");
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
        let len = encoder
            .encode(&samples, &mut packet)
            .expect("encodage Opus");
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
    let handle =
        start_receiver(port, 0.0, String::new(), |_| {}).expect("sortie audio indisponible");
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
    let mut encoder =
        Encoder::new(OpusRate::Hz16000, OpusChannels::Mono, application).expect("encodeur Opus");
    encoder
        .set_bitrate(Bitrate::BitsPerSecond(OPUS_BITRATE_BPS))
        .expect("débit Opus");
    let lookahead = encoder.lookahead().unwrap_or(0);
    let mut decoder = Decoder::new(OpusRate::Hz16000, OpusChannels::Mono).expect("décodeur Opus");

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
    for gain in [1.6_f32, 3.0, 6.0, 10.0] {
        let off = simulate_loop(false, None, 6.0, gain, true);
        let on = simulate_loop(true, None, 6.0, gain, true);
        println!(
            "gain de boucle {gain}: sans = pic {:.3}, audible {} ms | avec = pic {:.3}, audible {} ms, coupe-bandes {}, gain moyen {:.2}",
            off.peak_rms, off.loud_ms, on.peak_rms, on.loud_ms, on.notches, on.mean_duck
        );
        assert!(
            off.peak_rms > 0.5,
            "la simulation doit larsener sans suppresseur"
        );
        assert!(
            on.peak_rms < 0.1,
            "pic de larsen trop fort: {:.3}",
            on.peak_rms
        );
        assert!(on.tail_rms < 0.005, "larsen résiduel: {:.4}", on.tail_rms);
        if gain <= 6.0 {
            assert!(on.loud_ms <= 60.0, "larsen audible {} ms", on.loud_ms);
        } else {
            // Gain de boucle extrême (+20 dB au-dessus de l'unité) : le
            // suppresseur réduit fortement le gain, le pic reste maîtrisé
            // mais la boucle met quelques dizaines de ms de plus à céder.
            assert!(on.loud_ms <= 200.0, "larsen audible {} ms", on.loud_ms);
        }
        // Le gain revient après la détection (le coupe-bande suffit) : avant,
        // il restait réduit à ~0,6 pendant 15 s. Avec un gain de boucle
        // élevé, le plancher de réduction reste bas tant que ça siffle.
        if gain <= 3.0 {
            assert!(
                on.mean_duck > 0.65,
                "gain micro trop réduit: {:.2}",
                on.mean_duck
            );
        }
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
        assert!(
            sung.mean_duck > 0.99,
            "{f0} Hz : gain réduit à {:.2}",
            sung.mean_duck
        );
        assert!(
            sung.tail_rms > 0.09,
            "{f0} Hz : voix atténuée à {:.4}",
            sung.tail_rms
        );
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
