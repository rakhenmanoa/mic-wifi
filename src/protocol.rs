use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};

pub const MAGIC: [u8; 4] = *b"WMIC";
pub const PROTOCOL_VERSION: u8 = 1;
pub const AUDIO_SAMPLE_RATE: u32 = 16_000;
pub const DEFAULT_UDP_PORT: u16 = 45454;
/// Dedicated UDP port for sender/receiver diagnostic Ping/Pong traffic.
pub const DEFAULT_DEBUG_UDP_PORT: u16 = 45456;
/// 5 ms at 16 kHz. Shorter packets cut the packetisation delay in half (and
/// the receiver's minimum prebuffer follows the same value), at the cost of
/// sending twice as many small datagrams (~1.4 kB/s of headers).
pub const MAX_AUDIO_SAMPLES_PER_PACKET: usize = 80; // 5 ms at 16 kHz

const TYPE_AUDIO: u8 = 1;
const TYPE_ALARM: u8 = 2;
const TYPE_PING: u8 = 3;
const TYPE_PONG: u8 = 4;
const TYPE_OPUS: u8 = 5;
const TYPE_AUTH_ALARM: u8 = 6;
const AUTH_TAG_BYTES: usize = 32;

/// Maximum Opus payload accepted for a 5 ms frame at 16 kHz or 48 kHz.
const MAX_OPUS_PAYLOAD: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    Audio {
        seq: u32,
        sample_rate: u32,
        samples: Vec<i16>,
    },
    /// Voix compressée en Opus (16 ou 48 kHz mono). `sample_rate` annonce le
    /// débit d'entrée de l'encodeur afin que le récepteur choisisse son décodeur.
    OpusAudio {
        seq: u32,
        sample_rate: u32,
        payload: Vec<u8>,
    },
    Alarm {
        active: bool,
    },
    AuthenticatedAlarm {
        active: bool,
        command_id: u64,
        tag: [u8; AUTH_TAG_BYTES],
    },
    Ping {
        timestamp_ms: u64,
    },
    Pong {
        timestamp_ms: u64,
    },
}

/// Encodes an audio frame into `buf` without extra heap allocations after warmup.
pub fn encode_audio_into(seq: u32, sample_rate: u32, samples: &[i16], buf: &mut Vec<u8>) {
    buf.clear();
    buf.reserve(14 + samples.len() * 2);
    buf.extend_from_slice(&MAGIC);
    buf.push(PROTOCOL_VERSION);
    buf.push(TYPE_AUDIO);
    buf.extend_from_slice(&seq.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    for &sample in samples {
        buf.extend_from_slice(&sample.to_le_bytes());
    }
}

/// Encodes a compressed voice frame into `buf` without extra heap allocations
/// after warmup.
pub fn encode_opus_into(seq: u32, sample_rate: u32, payload: &[u8], buf: &mut Vec<u8>) {
    buf.clear();
    buf.reserve(14 + payload.len());
    buf.extend_from_slice(&MAGIC);
    buf.push(PROTOCOL_VERSION);
    buf.push(TYPE_OPUS);
    buf.extend_from_slice(&seq.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(payload);
}

/// Encodes any control or audio packet into a freshly allocated byte vector.
pub fn encode_packet(packet: &Packet) -> Vec<u8> {
    let mut buf = Vec::new();
    match packet {
        Packet::Audio {
            seq,
            sample_rate,
            samples,
        } => encode_audio_into(*seq, *sample_rate, samples, &mut buf),
        Packet::OpusAudio {
            seq,
            sample_rate,
            payload,
        } => encode_opus_into(*seq, *sample_rate, payload, &mut buf),
        Packet::Alarm { active } => {
            buf.extend_from_slice(&MAGIC);
            buf.push(PROTOCOL_VERSION);
            buf.push(TYPE_ALARM);
            buf.push(u8::from(*active));
        }
        Packet::AuthenticatedAlarm {
            active,
            command_id,
            tag,
        } => {
            buf.extend_from_slice(&MAGIC);
            buf.push(PROTOCOL_VERSION);
            buf.push(TYPE_AUTH_ALARM);
            buf.extend_from_slice(&command_id.to_le_bytes());
            buf.push(u8::from(*active));
            buf.extend_from_slice(tag);
        }
        Packet::Ping { timestamp_ms } => {
            buf.extend_from_slice(&MAGIC);
            buf.push(PROTOCOL_VERSION);
            buf.push(TYPE_PING);
            buf.extend_from_slice(&timestamp_ms.to_le_bytes());
        }
        Packet::Pong { timestamp_ms } => {
            buf.extend_from_slice(&MAGIC);
            buf.push(PROTOCOL_VERSION);
            buf.push(TYPE_PONG);
            buf.extend_from_slice(&timestamp_ms.to_le_bytes());
        }
    }
    buf
}

/// Decodes a UDP datagram into a `Packet`, returning `None` for malformed packets.
pub fn decode_packet(data: &[u8]) -> Option<Packet> {
    if data.len() < 6 || data[0..4] != MAGIC || data[4] != PROTOCOL_VERSION {
        return None;
    }

    match data[5] {
        TYPE_AUDIO => {
            if data.len() < 14 {
                return None;
            }
            let seq = u32::from_le_bytes(data[6..10].try_into().ok()?);
            let sample_rate = u32::from_le_bytes(data[10..14].try_into().ok()?);
            let payload = &data[14..];
            if payload.len() % 2 != 0 {
                return None;
            }
            let mut samples = Vec::with_capacity(payload.len() / 2);
            for chunk in payload.chunks_exact(2) {
                samples.push(i16::from_le_bytes([chunk[0], chunk[1]]));
            }
            Some(Packet::Audio {
                seq,
                sample_rate,
                samples,
            })
        }
        TYPE_OPUS => {
            if data.len() < 15 {
                return None;
            }
            let seq = u32::from_le_bytes(data[6..10].try_into().ok()?);
            let sample_rate = u32::from_le_bytes(data[10..14].try_into().ok()?);
            let payload = &data[14..];
            if payload.len() > MAX_OPUS_PAYLOAD {
                return None;
            }
            Some(Packet::OpusAudio {
                seq,
                sample_rate,
                payload: payload.to_vec(),
            })
        }
        TYPE_ALARM => {
            if data.len() < 7 {
                return None;
            }
            Some(Packet::Alarm {
                active: data[6] != 0,
            })
        }
        TYPE_AUTH_ALARM => {
            if data.len() != 15 + AUTH_TAG_BYTES {
                return None;
            }
            let command_id = u64::from_le_bytes(data[6..14].try_into().ok()?);
            let mut tag = [0u8; AUTH_TAG_BYTES];
            tag.copy_from_slice(&data[15..]);
            Some(Packet::AuthenticatedAlarm {
                active: data[14] != 0,
                command_id,
                tag,
            })
        }
        TYPE_PING => {
            if data.len() < 14 {
                return None;
            }
            let timestamp_ms = u64::from_le_bytes(data[6..14].try_into().ok()?);
            Some(Packet::Ping { timestamp_ms })
        }
        TYPE_PONG => {
            if data.len() < 14 {
                return None;
            }
            let timestamp_ms = u64::from_le_bytes(data[6..14].try_into().ok()?);
            Some(Packet::Pong { timestamp_ms })
        }
        _ => None,
    }
}

/// Encodes an alarm command with an HMAC-SHA256 tag. `command_id` must increase
/// for each new command; retransmissions should reuse the same id and packet.
pub fn encode_authenticated_alarm(
    active: bool,
    command_id: u64,
    key: &[u8],
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(15 + AUTH_TAG_BYTES);
    bytes.extend_from_slice(&MAGIC);
    bytes.push(PROTOCOL_VERSION);
    bytes.push(TYPE_AUTH_ALARM);
    bytes.extend_from_slice(&command_id.to_le_bytes());
    bytes.push(u8::from(active));

    let mut mac =
        Hmac::<Sha256>::new_from_slice(key).map_err(|_| "Clé d'alarme invalide.".to_string())?;
    mac.update(&bytes);
    bytes.extend_from_slice(&mac.finalize().into_bytes());
    Ok(bytes)
}

pub fn verify_authenticated_alarm(
    active: bool,
    command_id: u64,
    tag: &[u8; AUTH_TAG_BYTES],
    key: &[u8],
) -> bool {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else {
        return false;
    };
    let mut signed = Vec::with_capacity(15);
    signed.extend_from_slice(&MAGIC);
    signed.push(PROTOCOL_VERSION);
    signed.push(TYPE_AUTH_ALARM);
    signed.extend_from_slice(&command_id.to_le_bytes());
    signed.push(u8::from(active));
    mac.update(&signed);
    mac.verify_slice(tag).is_ok()
}

/// Resolves IPv4, IPv6 literals (bracketed or plain), and hostnames.
pub fn resolve_target(host: &str, port: u16) -> Result<SocketAddr, String> {
    let host = host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    if host.is_empty() {
        return Err("Adresse cible vide.".to_string());
    }
    (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("Adresse cible invalide « {host}:{port} »: {e}"))?
        .next()
        .ok_or_else(|| format!("Aucune adresse trouvée pour {host}"))
}

pub fn format_target(host: &str, port: u16) -> String {
    let host = host.trim();
    if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Returns `true` when `candidate` is a newer audio sequence number than
/// `previous`. The comparison is wraparound-aware (`u32` wraps after ~74 h at
/// 50 packets/s) and treats the old or duplicate sequence numbers as stale.
pub fn is_newer_sequence(candidate: u32, previous: u32) -> bool {
    let delta = candidate.wrapping_sub(previous);
    delta != 0 && delta < u32::MAX / 2
}

/// Best-effort local LAN IP discovery without transmitting any network traffic.
pub fn detect_local_ip() -> String {
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("192.0.2.1:80").is_ok() {
            if let Ok(addr) = socket.local_addr() {
                return addr.ip().to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_audio_packet() {
        let pkt = Packet::Audio {
            seq: 42,
            sample_rate: AUDIO_SAMPLE_RATE,
            samples: vec![-32768, -100, 0, 1234, 32767],
        };
        let encoded = encode_packet(&pkt);
        assert_eq!(decode_packet(&encoded), Some(pkt));
    }

    #[test]
    fn roundtrip_alarm_and_ping() {
        for active in [false, true] {
            let pkt = Packet::Alarm { active };
            assert_eq!(decode_packet(&encode_packet(&pkt)), Some(pkt));
        }
        let ping = Packet::Ping {
            timestamp_ms: 987654321,
        };
        assert_eq!(decode_packet(&encode_packet(&ping)), Some(ping));
        let pong = Packet::Pong {
            timestamp_ms: 987654321,
        };
        assert_eq!(decode_packet(&encode_packet(&pong)), Some(pong));
    }

    #[test]
    fn sequence_ordering_ignores_stale_and_duplicate_frames() {
        assert!(is_newer_sequence(1, 0));
        assert!(is_newer_sequence(42, 41));
        assert!(!is_newer_sequence(41, 41));
        assert!(!is_newer_sequence(40, 41));
        // Wraparound: 0 follows u32::MAX.
        assert!(is_newer_sequence(0, u32::MAX));
        assert!(is_newer_sequence(2, u32::MAX - 1));
        assert!(!is_newer_sequence(u32::MAX - 1, 2));
    }

    #[test]
    fn roundtrip_opus_packet() {
        let pkt = Packet::OpusAudio {
            seq: 7,
            sample_rate: AUDIO_SAMPLE_RATE,
            payload: vec![0x01, 0x02, 0x03, 0x04],
        };
        assert_eq!(decode_packet(&encode_packet(&pkt)), Some(pkt));
    }

    #[test]
    fn rejects_invalid_packets() {
        assert_eq!(decode_packet(b"BAD"), None);
        assert_eq!(decode_packet(b"WMIC\x99\x01"), None);
        assert_eq!(decode_packet(b"WMIC\x01\x01\x00\x00"), None);
    }
}
