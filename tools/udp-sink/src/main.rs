//! Récepteur de test sans carte son ni Qt : écoute le port audio, décode les
//! paquets Opus du protocole mic-wifi et vérifie qu'ils sont cohérents. Sert au
//! test de bout en bout de la CI (émulateur Android -> ce programme).
//!
//! Usage : udp-sink [port] [durée_s] [paquets_min]
//! Affiche `E2E-OK` (code 0) si au moins `paquets_min` paquets Opus valides
//! arrivent et se décodent sans erreur, sinon `E2E-FAIL` (code 1).

use audiopus::coder::Decoder;
use audiopus::{Channels, SampleRate};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

// Entête du protocole (src/protocol.rs) : "WMIC", version, type, seq u32 LE,
// fréquence u32 LE, puis la charge utile.
const MAGIC: [u8; 4] = *b"WMIC";
const VERSION: u8 = 1;
const TYPE_OPUS: u8 = 5;
const HEADER: usize = 14;
const MAX_OPUS_PAYLOAD: usize = 256;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(45454);
    let seconds: u64 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(60);
    let minimum: u64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(50);

    let socket = UdpSocket::bind(("0.0.0.0", port)).expect("bind UDP");
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    println!("udp-sink: écoute sur 0.0.0.0:{port} pendant {seconds} s au plus");

    let mut decoder_16k = Decoder::new(SampleRate::Hz16000, Channels::Mono).unwrap();
    let mut decoder_48k = Decoder::new(SampleRate::Hz48000, Channels::Mono).unwrap();
    let mut pcm = vec![0_i16; 5760];
    let (mut opus, mut decoded, mut decode_errors, mut other, mut malformed) =
        (0_u64, 0_u64, 0_u64, 0_u64, 0_u64);
    let (mut first_seq, mut last_seq, mut out_of_order) = (None::<u32>, 0_u32, 0_u64);
    let mut peak = 0_i16;
    let mut rates = std::collections::BTreeSet::new();
    let mut sources = std::collections::BTreeSet::new();
    let mut buffer = [0_u8; 2048];
    let end = Instant::now() + Duration::from_secs(seconds);

    while Instant::now() < end && opus < minimum * 4 {
        let Ok((len, source)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let data = &buffer[..len];
        sources.insert(source.ip().to_string());
        if len < 6 || data[0..4] != MAGIC || data[4] != VERSION {
            malformed += 1;
            continue;
        }
        if data[5] != TYPE_OPUS {
            other += 1;
            continue;
        }
        if len <= HEADER || len - HEADER > MAX_OPUS_PAYLOAD {
            malformed += 1;
            continue;
        }
        let seq = u32::from_le_bytes(data[6..10].try_into().unwrap());
        let rate = u32::from_le_bytes(data[10..14].try_into().unwrap());
        rates.insert(rate);
        opus += 1;
        first_seq.get_or_insert(seq);
        let delta = seq.wrapping_sub(last_seq);
        if opus > 1 && (delta == 0 || delta >= u32::MAX / 2) {
            out_of_order += 1;
        }
        last_seq = seq;
        let decoder = if rate == 48_000 {
            &mut decoder_48k
        } else {
            &mut decoder_16k
        };
        match decoder.decode(Some(&data[HEADER..]), &mut pcm[..], false) {
            Ok(samples) if samples > 0 => {
                decoded += 1;
                let frame_peak = pcm[..samples]
                    .iter()
                    .map(|s| s.saturating_abs())
                    .max()
                    .unwrap_or(0);
                peak = peak.max(frame_peak);
            }
            _ => decode_errors += 1,
        }
    }

    println!(
        "udp-sink: opus={opus} décodés={decoded} erreurs_opus={decode_errors} \
         autres={other} invalides={malformed} hors_ordre={out_of_order} crête={peak} \
         fréquences={rates:?} sources={sources:?} seq={first_seq:?}..{last_seq}"
    );
    if opus >= minimum && decoded > 0 && decode_errors == 0 && malformed == 0 {
        println!("E2E-OK");
    } else {
        println!("E2E-FAIL");
        std::process::exit(1);
    }
}
