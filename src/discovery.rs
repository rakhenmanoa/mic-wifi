use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DISCOVERY_PORT: u16 = 45_455;
const MAGIC: [u8; 4] = *b"WMDS";
const VERSION: u8 = 1;
const ANNOUNCE_EVERY: Duration = Duration::from_secs(2);
const PEER_TTL: Duration = Duration::from_secs(7);
const RECEIVE_TIMEOUT: Duration = Duration::from_millis(250);
const FLAG_EMITTER_RUNNING: u8 = 1;
const FLAG_RECEIVER_RUNNING: u8 = 2;
const ANNOUNCEMENT_BYTES: usize = 16;

#[derive(Clone)]
struct Peer {
    ip: Ipv4Addr,
    audio_port: u16,
    roles: u8,
    last_seen: Instant,
}

pub struct DiscoveryState {
    running: AtomicBool,
    emitter_running: AtomicBool,
    receiver_running: AtomicBool,
    audio_port: AtomicU32,
    peers: Mutex<HashMap<Ipv4Addr, Peer>>,
}

impl DiscoveryState {
    pub fn set_status(&self, emitter_running: bool, receiver_running: bool, audio_port: u16) {
        self.emitter_running
            .store(emitter_running, Ordering::Relaxed);
        self.receiver_running
            .store(receiver_running, Ordering::Relaxed);
        self.audio_port
            .store(u32::from(audio_port), Ordering::Relaxed);
    }

    pub fn formatted_peers(&self) -> String {
        let Ok(mut peers) = self.peers.lock() else {
            return String::new();
        };
        let now = Instant::now();
        peers.retain(|_, peer| now.duration_since(peer.last_seen) <= PEER_TTL);
        let mut peers: Vec<_> = peers.values().cloned().collect();
        peers.sort_by_key(|peer| peer.ip);
        peers
            .into_iter()
            .map(|peer| {
                let status = match (
                    peer.roles & FLAG_EMITTER_RUNNING != 0,
                    peer.roles & FLAG_RECEIVER_RUNNING != 0,
                ) {
                    (true, true) => "micro + récepteur actifs",
                    (true, false) => "micro actif, récepteur disponible",
                    (false, true) => "récepteur actif",
                    (false, false) => "application disponible",
                };
                format!("{}|{}|{}", peer.ip, peer.audio_port, status)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn role_flags(&self) -> u8 {
        u8::from(self.emitter_running.load(Ordering::Relaxed)) * FLAG_EMITTER_RUNNING
            | u8::from(self.receiver_running.load(Ordering::Relaxed)) * FLAG_RECEIVER_RUNNING
    }
}

pub struct DiscoveryHandle {
    pub state: Arc<DiscoveryState>,
    worker: Option<JoinHandle<()>>,
}

impl DiscoveryHandle {
    pub fn start(audio_port: u16, discovery_port: u16) -> io::Result<Self> {
        let socket = discovery_socket(discovery_port)?;
        let state = Arc::new(DiscoveryState {
            running: AtomicBool::new(true),
            emitter_running: AtomicBool::new(false),
            receiver_running: AtomicBool::new(false),
            audio_port: AtomicU32::new(u32::from(audio_port)),
            peers: Mutex::new(HashMap::new()),
        });
        let worker_state = Arc::clone(&state);
        let instance_id = unique_instance_id();
        let worker = thread::Builder::new()
            .name("mic-wifi-discovery".into())
            .spawn(move || discovery_loop(socket, worker_state, instance_id, discovery_port))?;
        Ok(Self {
            state,
            worker: Some(worker),
        })
    }
}

impl Drop for DiscoveryHandle {
    fn drop(&mut self) {
        self.state.running.store(false, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn discovery_socket(discovery_port: u16) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_broadcast(true)?;
    socket.bind(&SocketAddr::from(([0, 0, 0, 0], discovery_port)).into())?;
    socket.set_read_timeout(Some(RECEIVE_TIMEOUT))?;
    Ok(socket.into())
}

/// Broadcast dirigé d'un réseau domestique en supposant un masque /24 (le cas
/// courant des box et points d'accès Android). Renvoie `None` pour une adresse
/// qui n'est pas un IPv4 privé exploitable (loopback, publique, invalide).
fn directed_broadcast(local_ip: &str) -> Option<Ipv4Addr> {
    let ip: Ipv4Addr = local_ip.parse().ok()?;
    if !ip.is_private() {
        return None;
    }
    let [a, b, c, _] = ip.octets();
    Some(Ipv4Addr::new(a, b, c, 255))
}

fn unique_instance_id() -> u64 {
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or_default();
    epoch ^ (u64::from(std::process::id()) << 32)
}

fn encode_announcement(instance_id: u64, roles: u8, audio_port: u16) -> [u8; ANNOUNCEMENT_BYTES] {
    let mut packet = [0_u8; ANNOUNCEMENT_BYTES];
    packet[..4].copy_from_slice(&MAGIC);
    packet[4] = VERSION;
    packet[5] = roles;
    packet[6..8].copy_from_slice(&audio_port.to_be_bytes());
    packet[8..16].copy_from_slice(&instance_id.to_be_bytes());
    packet
}

fn decode_announcement(packet: &[u8]) -> Option<(u8, u16, u64)> {
    if packet.len() != ANNOUNCEMENT_BYTES || packet[..4] != MAGIC || packet[4] != VERSION {
        return None;
    }
    let roles = packet[5];
    if roles & !(FLAG_EMITTER_RUNNING | FLAG_RECEIVER_RUNNING) != 0 {
        return None;
    }
    let audio_port = u16::from_be_bytes(packet[6..8].try_into().ok()?);
    if audio_port < 1024 {
        return None;
    }
    let instance_id = u64::from_be_bytes(packet[8..16].try_into().ok()?);
    Some((roles, audio_port, instance_id))
}

fn discovery_loop(
    socket: UdpSocket,
    state: Arc<DiscoveryState>,
    instance_id: u64,
    discovery_port: u16,
) {
    let broadcast = SocketAddr::from((Ipv4Addr::BROADCAST, discovery_port));
    let mut next_announcement = Instant::now();
    let mut buffer = [0_u8; 64];

    while state.running.load(Ordering::Relaxed) {
        if Instant::now() >= next_announcement {
            let port = state
                .audio_port
                .load(Ordering::Relaxed)
                .min(u16::MAX as u32) as u16;
            let packet = encode_announcement(instance_id, state.role_flags(), port);
            let _ = socket.send_to(&packet, broadcast);
            // Sur Android (plusieurs interfaces, économie d'énergie Wi-Fi) le
            // broadcast global part parfois sur la mauvaise interface ou est
            // filtré : on double avec le broadcast dirigé du sous-réseau.
            if let Some(directed) = directed_broadcast(&crate::protocol::detect_local_ip()) {
                if directed != Ipv4Addr::BROADCAST {
                    let _ = socket.send_to(&packet, SocketAddr::from((directed, discovery_port)));
                }
            }
            next_announcement = Instant::now() + ANNOUNCE_EVERY;
        }

        match socket.recv_from(&mut buffer) {
            Ok((len, SocketAddr::V4(source))) => {
                let Some((roles, audio_port, peer_id)) = decode_announcement(&buffer[..len]) else {
                    continue;
                };
                if peer_id == instance_id {
                    continue;
                }
                if let Ok(mut peers) = state.peers.lock() {
                    peers.insert(
                        *source.ip(),
                        Peer {
                            ip: *source.ip(),
                            audio_port,
                            roles,
                            last_seen: Instant::now(),
                        },
                    );
                }
            }
            Ok((_, SocketAddr::V6(_))) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if let Ok(mut peers) = state.peers.lock() {
                    peers.retain(|_, peer| peer.last_seen.elapsed() <= PEER_TTL);
                }
            }
            Err(_) => thread::sleep(RECEIVE_TIMEOUT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::directed_broadcast;
    use std::net::Ipv4Addr;

    #[test]
    fn directed_broadcast_follows_private_subnet() {
        assert_eq!(
            directed_broadcast("192.168.43.17"),
            Some(Ipv4Addr::new(192, 168, 43, 255))
        );
        assert_eq!(
            directed_broadcast("10.0.2.16"),
            Some(Ipv4Addr::new(10, 0, 2, 255))
        );
        assert_eq!(directed_broadcast("127.0.0.1"), None);
        assert_eq!(directed_broadcast("8.8.8.8"), None);
        assert_eq!(directed_broadcast("pas une ip"), None);
    }
}
