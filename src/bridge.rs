#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, local_ip)]
        #[qproperty(QString, target_ip)]
        #[qproperty(QString, discovered_peers)]
        #[qproperty(QString, alarm_key)]
        #[qproperty(i32, udp_port)]
        #[qproperty(i32, debug_udp_port)]
        #[qproperty(bool, auto_start_emitter)]
        #[qproperty(bool, auto_start_receiver)]
        #[qproperty(bool, emitter_running)]
        #[qproperty(bool, receiver_running)]
        #[qproperty(bool, push_to_talk_mode)]
        #[qproperty(bool, ptt_pressed)]
        #[qproperty(f32, mic_level)]
        #[qproperty(f32, rx_level)]
        #[qproperty(bool, alarm_active)]
        #[qproperty(bool, remote_alarm_sent)]
        #[qproperty(f32, alarm_volume)]
        #[qproperty(i32, receiver_prebuffer_ms)]
        #[qproperty(bool, latency_test_active)]
        #[qproperty(QString, latency_test_path)]
        #[qproperty(i32, latency_log_dropped)]
        #[qproperty(bool, feedback_suppressor)]
        #[qproperty(bool, threaded_encoder)]
        #[qproperty(bool, opus_48khz)]
        #[qproperty(QString, microphone_list)]
        #[qproperty(i32, microphone_index)]
        #[qproperty(f32, mic_gain)]
        #[qproperty(QString, status_text)]
        #[qproperty(i32, tx_packets)]
        #[qproperty(i32, rx_packets)]
        #[qproperty(i32, rx_buffer_dropped)]
        #[qproperty(bool, ping_in_flight)]
        #[qproperty(i32, ping_ms)]
        #[qproperty(bool, debug_ping_in_flight)]
        #[qproperty(i32, debug_ping_ms)]
        #[qproperty(QString, theme_page)]
        #[qproperty(QString, theme_card)]
        #[qproperty(QString, theme_field)]
        #[qproperty(QString, theme_border)]
        #[qproperty(QString, theme_text)]
        #[qproperty(QString, theme_text_muted)]
        #[qproperty(QString, theme_text_strong)]
        #[qproperty(QString, theme_accent)]
        #[qproperty(QString, theme_accent_text)]
        #[qproperty(QString, theme_positive)]
        #[qproperty(QString, theme_negative)]
        #[qproperty(QString, theme_warning)]
        type WirelessMicController = super::WirelessMicControllerRust;

        #[qinvokable]
        fn toggle_emitter(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn toggle_receiver(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn set_ptt_pressed_state(self: Pin<&mut WirelessMicController>, pressed: bool);

        #[qinvokable]
        fn set_push_to_talk(self: Pin<&mut WirelessMicController>, enabled: bool);

        #[qinvokable]
        fn set_gain(self: Pin<&mut WirelessMicController>, gain: f32);

        #[qinvokable]
        fn set_siren_volume(self: Pin<&mut WirelessMicController>, volume: f32);

        #[qinvokable]
        fn set_receiver_prebuffer(self: Pin<&mut WirelessMicController>, ms: i32);

        #[qinvokable]
        fn toggle_latency_test(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn set_feedback_suppressor_enabled(self: Pin<&mut WirelessMicController>, enabled: bool);

        #[qinvokable]
        fn set_threaded_encoder_enabled(self: Pin<&mut WirelessMicController>, enabled: bool);

        #[qinvokable]
        fn set_opus_48khz_enabled(self: Pin<&mut WirelessMicController>, enabled: bool);

        #[qinvokable]
        fn refresh_microphones(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn set_microphone(self: Pin<&mut WirelessMicController>, index: i32);

        #[qinvokable]
        fn toggle_remote_alarm(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn silence_local_alarm(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn test_local_siren(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn send_ping(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn send_debug_ping(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn refresh_discovered_peers(self: Pin<&mut WirelessMicController>);

        #[qinvokable]
        fn select_discovered_peer(self: Pin<&mut WirelessMicController>, index: i32);
    }

    impl cxx_qt::Threading for WirelessMicController {}
}

use crate::audio::{
    list_input_devices, now_millis, ping_target, send_authenticated_alarm, start_emitter,
    start_receiver_with_debug_port, EmitterHandle, ReceiverHandle,
};
use crate::discovery::DiscoveryHandle;
use crate::protocol::{detect_local_ip, format_target};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long we wait for the peer to answer a Ping.
const PING_TIMEOUT: Duration = Duration::from_millis(800);

/// Délai entre deux tentatives de réouverture d'un flux audio tombé en panne.
const AUDIO_RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Copies supplémentaires d'un paquet d'alarme et délai entre elles.
const ALARM_EXTRA_COPIES: u32 = 2;
const ALARM_COPY_SPACING: Duration = Duration::from_millis(40);
static LAST_ALARM_COMMAND_ID: AtomicU64 = AtomicU64::new(0);

fn next_alarm_command_id() -> u64 {
    let mut next = now_millis();
    loop {
        let previous = LAST_ALARM_COMMAND_ID.load(Ordering::Relaxed);
        next = next.max(previous.saturating_add(1));
        if LAST_ALARM_COMMAND_ID
            .compare_exchange_weak(previous, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return next;
        }
    }
}

/// Renvoie le paquet d'alarme en arrière-plan (jamais sur le fil Qt).
fn send_alarm_repeats(target: String, port: u16, active: bool, command_id: u64, key: String) {
    thread::spawn(move || {
        for _ in 0..ALARM_EXTRA_COPIES {
            thread::sleep(ALARM_COPY_SPACING);
            let _ = send_authenticated_alarm(&target, port, active, command_id, &key);
        }
    });
}

pub struct WirelessMicControllerRust {
    local_ip: QString,
    target_ip: QString,
    discovered_peers: QString,
    alarm_key: QString,
    udp_port: i32,
    debug_udp_port: i32,
    auto_start_emitter: bool,
    auto_start_receiver: bool,
    emitter_running: bool,
    receiver_running: bool,
    push_to_talk_mode: bool,
    ptt_pressed: bool,
    mic_level: f32,
    rx_level: f32,
    alarm_active: bool,
    remote_alarm_sent: bool,
    alarm_volume: f32,
    /// Réserve anti-gigue demandée au récepteur, en millisecondes.
    receiver_prebuffer_ms: i32,
    latency_test_active: bool,
    latency_test_path: QString,
    latency_log_dropped: i32,
    /// Anti-larsen actif sur le micro (coupe les sifflements de réaction).
    feedback_suppressor: bool,
    /// Encodage Opus hors du callback CPAL.
    threaded_encoder: bool,
    /// Utiliser une cadence d'entrée Opus à 48 kHz au lieu de 16 kHz.
    opus_48khz: bool,
    /// Liste des microphones disponibles, séparés par des retours à la ligne.
    microphone_list: QString,
    /// Index du microphone choisi dans `microphone_list`.
    microphone_index: i32,
    mic_gain: f32,
    status_text: QString,
    tx_packets: i32,
    rx_packets: i32,
    rx_buffer_dropped: i32,
    /// Vrai pendant qu'un Ping attend sa réponse (retour visuel dans l'UI).
    ping_in_flight: bool,
    /// Dernier aller-retour mesuré en millisecondes, `-1` si inconnu ou échec.
    ping_ms: i32,
    debug_ping_in_flight: bool,
    debug_ping_ms: i32,

    // Palette lue au démarrage dans le schéma de couleurs KDE Plasma.
    theme_page: QString,
    theme_card: QString,
    theme_field: QString,
    theme_border: QString,
    theme_text: QString,
    theme_text_muted: QString,
    theme_text_strong: QString,
    theme_accent: QString,
    theme_accent_text: QString,
    theme_positive: QString,
    theme_negative: QString,
    theme_warning: QString,

    emitter: Option<EmitterHandle>,
    receiver: Option<ReceiverHandle>,
    discovery: Option<DiscoveryHandle>,
    telemetry_running: Arc<AtomicBool>,
    /// Numéro de génération du fil de télémétrie : un nouveau fil invalide
    /// l'ancien, ce qui évite d'en cumuler deux si on arrête puis relance
    /// l'émetteur en moins de 50 ms.
    telemetry_epoch: Arc<AtomicU32>,
    /// Empêche deux Ping simultanés.
    ping_guard: AtomicBool,
    /// Dernière tentative de réouverture d'un flux audio en panne.
    last_audio_retry: Option<Instant>,
}

impl Default for WirelessMicControllerRust {
    fn default() -> Self {
        let theme = crate::theme::load();

        let ip = detect_local_ip();
        let options = crate::cli::current();
        let discovery = if options.discovery_enabled {
            match DiscoveryHandle::start(options.audio_port, options.discovery_port) {
                Ok(discovery) => Some(discovery),
                Err(error) => {
                    eprintln!("Découverte réseau indisponible : {error}");
                    None
                }
            }
        } else {
            None
        };
        Self {
            local_ip: QString::from(&ip),
            target_ip: QString::from(&options.target),
            discovered_peers: QString::from(""),
            alarm_key: QString::from(""),
            udp_port: i32::from(options.audio_port),
            debug_udp_port: i32::from(options.debug_port),
            auto_start_emitter: options.start_emitter,
            auto_start_receiver: options.start_receiver,
            emitter_running: false,
            receiver_running: false,
            push_to_talk_mode: !options.continuous,
            ptt_pressed: false,
            mic_level: 0.0,
            rx_level: 0.0,
            alarm_active: false,
            remote_alarm_sent: false,
            alarm_volume: 0.75,
            receiver_prebuffer_ms: crate::audio::VOICE_PREBUFFER_MS as i32,
            latency_test_active: false,
            latency_test_path: QString::from(""),
            latency_log_dropped: 0,
            feedback_suppressor: true,
            threaded_encoder: false,
            opus_48khz: false,
            microphone_list: QString::from(&list_input_devices().join("\n")),
            microphone_index: 0,
            mic_gain: 1.2,
            status_text: QString::from("Prêt — choisissez Émetteur, Récepteur, ou les deux."),
            tx_packets: 0,
            rx_packets: 0,
            rx_buffer_dropped: 0,
            ping_in_flight: false,
            ping_ms: -1,
            debug_ping_in_flight: false,
            debug_ping_ms: -1,
            theme_page: QString::from(&theme.page),
            theme_card: QString::from(&theme.card),
            theme_field: QString::from(&theme.field),
            theme_border: QString::from(&theme.border),
            theme_text: QString::from(&theme.text),
            theme_text_muted: QString::from(&theme.text_muted),
            theme_text_strong: QString::from(&theme.text_strong),
            theme_accent: QString::from(&theme.accent),
            theme_accent_text: QString::from(&theme.accent_text),
            theme_positive: QString::from(&theme.positive),
            theme_negative: QString::from(&theme.negative),
            theme_warning: QString::from(&theme.warning),
            emitter: None,
            receiver: None,
            discovery,
            telemetry_running: Arc::new(AtomicBool::new(false)),
            telemetry_epoch: Arc::new(AtomicU32::new(0)),
            ping_guard: AtomicBool::new(false),
            last_audio_retry: None,
        }
    }
}

impl qobject::WirelessMicController {
    pub fn refresh_discovered_peers(mut self: Pin<&mut Self>) {
        let emitter_running = *self.emitter_running();
        let receiver_running = *self.receiver_running();
        let audio_port = (*self.udp_port()).clamp(1024, 65535) as u16;
        let peers = self
            .as_ref()
            .rust()
            .discovery
            .as_ref()
            .map(|discovery| {
                discovery
                    .state
                    .set_status(emitter_running, receiver_running, audio_port);
                discovery.state.formatted_peers()
            })
            .unwrap_or_default();
        if self.discovered_peers().to_string() != peers {
            self.as_mut().set_discovered_peers(QString::from(&peers));
        }
    }

    pub fn select_discovered_peer(mut self: Pin<&mut Self>, index: i32) {
        if index < 0 {
            return;
        }
        let peers = self.discovered_peers().to_string();
        let Some(entry) = peers.lines().nth(index as usize) else {
            return;
        };
        let mut fields = entry.split('|');
        let (Some(ip), Some(port)) = (fields.next(), fields.next()) else {
            return;
        };
        let (Ok(ip), Ok(port)) = (ip.parse::<std::net::Ipv4Addr>(), port.parse::<u16>()) else {
            return;
        };
        self.as_mut().set_target_ip(QString::from(&ip.to_string()));
        self.as_mut().set_udp_port(i32::from(port));
        self.as_mut().set_status_text(QString::from(&format!(
            "Appareil réseau sélectionné : {ip}:{port}"
        )));
    }

    pub fn toggle_emitter(mut self: Pin<&mut Self>) {
        if *self.emitter_running() {
            if let Some(handle) = self.as_mut().rust_mut().emitter.take() {
                handle.stop();
            }
            self.as_mut().set_emitter_running(false);
            self.as_mut().set_ptt_pressed(false);
            self.as_mut().set_mic_level(0.0);
            self.as_mut()
                .set_status_text(QString::from("Émetteur micro arrêté."));
            self.as_mut().maybe_stop_telemetry();
            self.as_mut().sync_foreground_service();
            return;
        }

        let target = self.target_ip().to_string();
        let port = (*self.udp_port()).clamp(1024, 65535) as u16;
        let endpoint = format_target(&target, port);
        let transmitting = !*self.push_to_talk_mode() || *self.ptt_pressed();
        let gain = *self.mic_gain();
        let suppress_feedback = *self.feedback_suppressor();
        let threaded_encoder = *self.threaded_encoder();
        let opus_48khz = *self.opus_48khz();
        let device_name = list_input_devices()
            .get(*self.microphone_index() as usize)
            .cloned();

        match start_emitter(
            &target,
            port,
            transmitting,
            gain,
            suppress_feedback,
            opus_48khz,
            threaded_encoder,
            device_name.as_deref(),
        ) {
            Ok(handle) => {
                self.as_mut().rust_mut().emitter = Some(handle);
                self.as_mut().set_emitter_running(true);
                self.as_mut()
                    .set_status_text(QString::from(&format!("Micro sans fil actif → {endpoint}")));
                self.as_mut().ensure_telemetry_thread();
                self.as_mut().sync_foreground_service();
            }
            Err(err) => {
                self.as_mut().set_status_text(QString::from(&err));
            }
        }
    }

    pub fn toggle_receiver(mut self: Pin<&mut Self>) {
        if *self.receiver_running() {
            if let Some(handle) = self.as_mut().rust_mut().receiver.take() {
                handle.stop();
            }
            self.as_mut().set_receiver_running(false);
            self.as_mut().set_latency_test_active(false);
            self.as_mut().set_latency_test_path(QString::from(""));
            self.as_mut().set_alarm_active(false);
            self.as_mut().set_rx_level(0.0);
            self.as_mut()
                .set_status_text(QString::from("Récepteur arrêté."));
            self.as_mut().maybe_stop_telemetry();
            self.as_mut().sync_foreground_service();
            return;
        }

        let port = (*self.udp_port()).clamp(1024, 65535) as u16;
        match self.as_mut().launch_receiver() {
            Ok(handle) => {
                self.as_mut().rust_mut().receiver = Some(handle);
                self.as_mut().set_receiver_running(true);
                self.as_mut().set_status_text(QString::from(&format!(
                    "Récepteur en écoute sur UDP :{port}"
                )));
                self.as_mut().ensure_telemetry_thread();
                self.as_mut().sync_foreground_service();
            }
            Err(err) => {
                self.as_mut().set_status_text(QString::from(&err));
            }
        }
    }

    pub fn set_ptt_pressed_state(mut self: Pin<&mut Self>, pressed: bool) {
        self.as_mut().set_ptt_pressed(pressed);
        let ptt_mode = *self.push_to_talk_mode();
        if let Some(emitter) = self.as_ref().rust().emitter.as_ref() {
            emitter.state.set_transmitting(!ptt_mode || pressed);
        }
    }

    pub fn set_push_to_talk(mut self: Pin<&mut Self>, enabled: bool) {
        self.as_mut().set_push_to_talk_mode(enabled);
        let pressed = *self.ptt_pressed();
        if let Some(emitter) = self.as_ref().rust().emitter.as_ref() {
            emitter.state.set_transmitting(!enabled || pressed);
        }
    }

    pub fn set_gain(mut self: Pin<&mut Self>, gain: f32) {
        let clamped = gain.clamp(0.0, 4.0);
        self.as_mut().set_mic_gain(clamped);
        if let Some(emitter) = self.as_ref().rust().emitter.as_ref() {
            emitter.state.set_gain(clamped);
        }
    }

    pub fn set_siren_volume(mut self: Pin<&mut Self>, volume: f32) {
        let clamped = volume.clamp(0.0, 1.0);
        self.as_mut().set_alarm_volume(clamped);
        if let Some(receiver) = self.as_ref().rust().receiver.as_ref() {
            receiver.state.set_alarm_volume(clamped);
        }
    }

    pub fn set_feedback_suppressor_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        self.as_mut().set_feedback_suppressor(enabled);
        if let Some(emitter) = self.as_ref().rust().emitter.as_ref() {
            emitter.state.set_feedback_suppressor(enabled);
        }
    }

    pub fn set_threaded_encoder_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        // Ce réglage prend effet au prochain démarrage de l'émetteur.
        if !*self.emitter_running() {
            self.as_mut().set_threaded_encoder(enabled);
        }
    }

    pub fn set_opus_48khz_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        // Le débit d'encodage se configure à la création du flux.
        if !*self.emitter_running() {
            self.as_mut().set_opus_48khz(enabled);
        }
    }

    pub fn refresh_microphones(mut self: Pin<&mut Self>) {
        let devices = list_input_devices();
        let joined = devices.join("\n");
        self.as_mut().set_microphone_list(QString::from(&joined));
        let count = devices.len() as i32;
        if count > 0 {
            let current = *self.microphone_index();
            let clamped = current.clamp(0, count - 1);
            self.as_mut().set_microphone_index(clamped);
        } else {
            self.as_mut().set_microphone_index(0);
        }
    }

    pub fn set_microphone(mut self: Pin<&mut Self>, index: i32) {
        let devices = list_input_devices();
        if devices.is_empty() {
            return;
        }
        let clamped = index.clamp(0, devices.len() as i32 - 1);
        self.as_mut().set_microphone_index(clamped);

        // Si l'émetteur tourne déjà, on le redémarre avec le nouveau micro.
        if *self.emitter_running() {
            if let Some(handle) = self.as_mut().rust_mut().emitter.take() {
                handle.stop();
            }
            self.as_mut().set_emitter_running(false);
            self.as_mut().set_mic_level(0.0);

            let target = self.target_ip().to_string();
            let port = (*self.udp_port()).clamp(1024, 65535) as u16;
            let endpoint = format_target(&target, port);
            let transmitting = !*self.push_to_talk_mode() || *self.ptt_pressed();
            let gain = *self.mic_gain();
            let suppress_feedback = *self.feedback_suppressor();
            let threaded_encoder = *self.threaded_encoder();
            let opus_48khz = *self.opus_48khz();
            let device_name = devices.get(clamped as usize).cloned();

            match start_emitter(
                &target,
                port,
                transmitting,
                gain,
                suppress_feedback,
                opus_48khz,
                threaded_encoder,
                device_name.as_deref(),
            ) {
                Ok(handle) => {
                    self.as_mut().rust_mut().emitter = Some(handle);
                    self.as_mut().set_emitter_running(true);
                    self.as_mut().set_status_text(QString::from(&format!(
                        "Micro sans fil actif → {endpoint}"
                    )));
                }
                Err(err) => {
                    self.as_mut().set_status_text(QString::from(&err));
                    self.as_mut().maybe_stop_telemetry();
                }
            }
            self.as_mut().sync_foreground_service();
        }
    }

    pub fn set_receiver_prebuffer(mut self: Pin<&mut Self>, ms: i32) {
        let clamped = ms.clamp(
            crate::audio::VOICE_PREBUFFER_MIN_MS as i32,
            crate::audio::VOICE_PREBUFFER_MAX_MS as i32,
        );
        self.as_mut().set_receiver_prebuffer_ms(clamped);
        if let Some(receiver) = self.as_ref().rust().receiver.as_ref() {
            receiver.state.set_prebuffer_ms(clamped as u32);
        }
    }

    pub fn toggle_latency_test(mut self: Pin<&mut Self>) {
        let receiver_state = self
            .as_ref()
            .rust()
            .receiver
            .as_ref()
            .map(|receiver| Arc::clone(&receiver.state));
        let Some(receiver_state) = receiver_state else {
            self.as_mut().set_status_text(QString::from(
                "Démarrez le récepteur avant le test de latence.",
            ));
            return;
        };
        if receiver_state.latency_log_active() {
            let path = receiver_state.stop_latency_log();
            self.as_mut().set_latency_test_active(false);
            self.as_mut().set_latency_test_path(QString::from(&path));
            self.as_mut()
                .set_status_text(QString::from("Mesure arrêtée. Journal CSV enregistré."));
        } else {
            match receiver_state.start_latency_log() {
                Ok(path) => {
                    self.as_mut().set_latency_test_active(true);
                    self.as_mut().set_latency_test_path(QString::from(&path));
                    self.as_mut().set_latency_log_dropped(0);
                    self.as_mut()
                        .set_status_text(QString::from("Mesure de latence active côté récepteur."));
                }
                Err(error) => self.as_mut().set_status_text(QString::from(&error)),
            }
        }
    }

    pub fn toggle_remote_alarm(mut self: Pin<&mut Self>) {
        let next = !*self.remote_alarm_sent();
        let target = self.target_ip().to_string();
        let port = (*self.udp_port()).clamp(1024, 65535) as u16;
        let endpoint = format_target(&target, port);
        let key = self.alarm_key().to_string();
        let command_id = next_alarm_command_id();
        match send_authenticated_alarm(&target, port, next, command_id, &key) {
            Ok(()) => {
                // UDP ne garantit rien et le Wi-Fi perd des datagrammes : pour un
                // signal de sécurité, deux copies suivent, très légèrement
                // espacées. Le récepteur ignore les doublons.
                send_alarm_repeats(target.clone(), port, next, command_id, key);
                self.as_mut().set_remote_alarm_sent(next);
                let msg = if next {
                    format!("Signal ALARME envoyé à {endpoint}")
                } else {
                    format!("Signal FIN D'ALARME envoyé à {endpoint}")
                };
                self.as_mut().set_status_text(QString::from(&msg));
            }
            Err(err) => {
                self.as_mut().set_status_text(QString::from(&err));
            }
        }
    }

    pub fn silence_local_alarm(mut self: Pin<&mut Self>) {
        if let Some(receiver) = self.as_ref().rust().receiver.as_ref() {
            receiver.state.set_alarm_active(false);
        }
        self.as_mut().set_alarm_active(false);
        self.as_mut()
            .set_status_text(QString::from("Sirène locale coupée."));
    }

    pub fn test_local_siren(mut self: Pin<&mut Self>) {
        if !*self.receiver_running() {
            self.as_mut().set_status_text(QString::from(
                "Activez d'abord le Récepteur pour tester la sirène.",
            ));
            return;
        }
        let next = !*self.alarm_active();
        if let Some(receiver) = self.as_ref().rust().receiver.as_ref() {
            receiver.state.set_alarm_active(next);
        }
        self.as_mut().set_alarm_active(next);
        let msg = if next {
            "Test sirène locale activé."
        } else {
            "Test sirène locale arrêté."
        };
        self.as_mut().set_status_text(QString::from(msg));
    }

    pub fn send_ping(mut self: Pin<&mut Self>) {
        let target = self.target_ip().to_string();
        let port = (*self.udp_port()).clamp(1024, 65535) as u16;
        let endpoint = format_target(&target, port);

        // Un seul ping à la fois, et jamais sur le fil Qt : l'attente du Pong
        // peut durer jusqu'à PING_TIMEOUT.
        if self.rust().ping_guard.swap(true, Ordering::SeqCst) {
            self.as_mut()
                .set_status_text(QString::from("Ping déjà en cours…"));
            return;
        }

        let qt_thread = self.qt_thread();
        self.as_mut().set_ping_in_flight(true);
        self.as_mut()
            .set_status_text(QString::from(&format!("Ping vers {endpoint}…")));

        thread::spawn(move || {
            let result = ping_target(&target, port, PING_TIMEOUT);
            let _ = qt_thread.queue(move |mut qobj| {
                qobj.as_mut()
                    .rust_mut()
                    .ping_guard
                    .store(false, Ordering::SeqCst);
                let message = match result {
                    Ok(rtt) => {
                        let ms = rtt.as_millis().max(1) as i32;
                        qobj.as_mut().set_ping_ms(ms);
                        format!("Réponse de {endpoint} en {ms} ms")
                    }
                    Err(err) => {
                        qobj.as_mut().set_ping_ms(-1);
                        err
                    }
                };
                qobj.as_mut().set_ping_in_flight(false);
                qobj.as_mut().set_status_text(QString::from(&message));
            });
        });
    }

    pub fn send_debug_ping(mut self: Pin<&mut Self>) {
        let target = self.target_ip().to_string();
        let port = (*self.debug_udp_port()).clamp(1024, 65535) as u16;
        let endpoint = format_target(&target, port);
        if self.rust().ping_guard.swap(true, Ordering::SeqCst) {
            self.as_mut()
                .set_status_text(QString::from("Un test Ping/Pong est déjà en cours…"));
            return;
        }

        let qt_thread = self.qt_thread();
        self.as_mut().set_debug_ping_in_flight(true);
        self.as_mut().set_status_text(QString::from(&format!(
            "Test du port diagnostic {endpoint}…"
        )));

        thread::spawn(move || {
            let result = ping_target(&target, port, PING_TIMEOUT);
            let _ = qt_thread.queue(move |mut qobj| {
                qobj.as_mut()
                    .rust_mut()
                    .ping_guard
                    .store(false, Ordering::SeqCst);
                let message = match result {
                    Ok(rtt) => {
                        let ms = rtt.as_millis().max(1) as i32;
                        qobj.as_mut().set_debug_ping_ms(ms);
                        format!("Réponse du port diagnostic {endpoint} en {ms} ms")
                    }
                    Err(error) => {
                        qobj.as_mut().set_debug_ping_ms(-1);
                        error
                    }
                };
                qobj.as_mut().set_debug_ping_in_flight(false);
                qobj.as_mut().set_status_text(QString::from(&message));
            });
        });
    }

    /// Ouvre le récepteur avec les réglages courants de l'interface.
    fn launch_receiver(self: Pin<&mut Self>) -> Result<ReceiverHandle, String> {
        let port = (*self.udp_port()).clamp(1024, 65535) as u16;
        let debug_port = (*self.debug_udp_port()).clamp(1024, 65535) as u16;
        let alarm_vol = *self.alarm_volume();
        let prebuffer = *self.receiver_prebuffer_ms() as u32;
        let alarm_key = self.alarm_key().to_string();
        let qt_thread = self.qt_thread();

        let handle = start_receiver_with_debug_port(
            port,
            debug_port,
            alarm_vol,
            alarm_key,
            move |active| {
                let _ = qt_thread.queue(move |mut qobj| {
                    qobj.as_mut().set_alarm_active(active);
                    let msg = if active {
                        "ALARME DÉCLENCHÉE À DISTANCE !"
                    } else {
                        "Alarme distante désactivée."
                    };
                    qobj.as_mut().set_status_text(QString::from(msg));
                });
            },
        )?;
        handle.state.set_prebuffer_ms(prebuffer);
        Ok(handle)
    }

    /// Ouvre l'émetteur avec les réglages courants de l'interface.
    fn launch_emitter(self: Pin<&mut Self>) -> Result<EmitterHandle, String> {
        let target = self.target_ip().to_string();
        let port = (*self.udp_port()).clamp(1024, 65535) as u16;
        let transmitting = !*self.push_to_talk_mode() || *self.ptt_pressed();
        let device_name = list_input_devices()
            .get(*self.microphone_index() as usize)
            .cloned();
        start_emitter(
            &target,
            port,
            transmitting,
            *self.mic_gain(),
            *self.feedback_suppressor(),
            *self.opus_48khz(),
            *self.threaded_encoder(),
            device_name.as_deref(),
        )
    }

    /// Rouvre un flux audio tombé en panne (périphérique débranché ou suspendu,
    /// sortie par défaut changée, casque Bluetooth reconnecté…). Sans cela, une
    /// seule erreur ALSA laissait l'application muette jusqu'à son redémarrage.
    /// Si le périphérique est encore absent, on réessaie chaque seconde.
    fn recover_audio(mut self: Pin<&mut Self>) {
        let rx_down = *self.receiver_running()
            && self
                .rust()
                .receiver
                .as_ref()
                .is_none_or(|r| r.state.stream_failed());
        let tx_down = *self.emitter_running()
            && self
                .rust()
                .emitter
                .as_ref()
                .is_none_or(|e| e.state.stream_failed());
        if !rx_down && !tx_down {
            return;
        }

        let now = Instant::now();
        if self
            .rust()
            .last_audio_retry
            .is_some_and(|last| now.duration_since(last) < AUDIO_RETRY_INTERVAL)
        {
            return;
        }
        self.as_mut().rust_mut().last_audio_retry = Some(now);

        if rx_down {
            if let Some(handle) = self.as_mut().rust_mut().receiver.take() {
                handle.stop();
            }
            let alarm = *self.alarm_active();
            match self.as_mut().launch_receiver() {
                Ok(handle) => {
                    // Une sirène en cours ne doit pas s'éteindre à la reconnexion.
                    handle.state.set_alarm_active(alarm);
                    self.as_mut().rust_mut().receiver = Some(handle);
                    self.as_mut()
                        .set_status_text(QString::from("Sortie audio rétablie."));
                }
                Err(_) => {
                    self.as_mut().set_status_text(QString::from(
                        "Sortie audio perdue — nouvelle tentative…",
                    ));
                }
            }
        }

        if tx_down {
            if let Some(handle) = self.as_mut().rust_mut().emitter.take() {
                handle.stop();
            }
            match self.as_mut().launch_emitter() {
                Ok(handle) => {
                    self.as_mut().rust_mut().emitter = Some(handle);
                    self.as_mut()
                        .set_status_text(QString::from("Micro rétabli."));
                }
                Err(_) => {
                    self.as_mut()
                        .set_status_text(QString::from("Micro perdu — nouvelle tentative…"));
                }
            }
        }
    }

    fn ensure_telemetry_thread(self: Pin<&mut Self>) {
        let flag = Arc::clone(&self.rust().telemetry_running);
        let epoch = Arc::clone(&self.rust().telemetry_epoch);
        flag.store(true, Ordering::SeqCst);
        // Nouvelle génération : tout fil de télémétrie plus ancien s'arrête.
        let generation = epoch.fetch_add(1, Ordering::SeqCst).wrapping_add(1);

        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            while flag.load(Ordering::Relaxed) && epoch.load(Ordering::Relaxed) == generation {
                thread::sleep(Duration::from_millis(50));
                if qt_thread
                    .queue(|mut qobj| {
                        let mic_lvl = qobj
                            .as_ref()
                            .rust()
                            .emitter
                            .as_ref()
                            .map(|e| e.state.mic_level())
                            .unwrap_or(0.0);
                        let tx_cnt = qobj
                            .as_ref()
                            .rust()
                            .emitter
                            .as_ref()
                            .map(|e| e.state.tx_packets() as i32)
                            .unwrap_or(0);
                        let rx_lvl = qobj
                            .as_ref()
                            .rust()
                            .receiver
                            .as_ref()
                            .map(|r| r.state.rx_level())
                            .unwrap_or(0.0);
                        let rx_cnt = qobj
                            .as_ref()
                            .rust()
                            .receiver
                            .as_ref()
                            .map(|r| r.state.rx_packets() as i32)
                            .unwrap_or(0);
                        let rx_dropped = qobj
                            .as_ref()
                            .rust()
                            .receiver
                            .as_ref()
                            .map(|r| r.state.rx_buffer_dropped().min(i32::MAX as u64) as i32)
                            .unwrap_or(0);
                        let (latency_active, latency_path, latency_dropped) = qobj
                            .as_ref()
                            .rust()
                            .receiver
                            .as_ref()
                            .map(|r| {
                                (
                                    r.state.latency_log_active(),
                                    r.state.latency_logger.path(),
                                    r.state
                                        .latency_logger
                                        .dropped_records()
                                        .min(i32::MAX as u64)
                                        as i32,
                                )
                            })
                            .unwrap_or((false, String::new(), 0));

                        qobj.as_mut().set_mic_level(mic_lvl);
                        qobj.as_mut().set_tx_packets(tx_cnt);
                        qobj.as_mut().set_rx_level(rx_lvl);
                        qobj.as_mut().set_rx_packets(rx_cnt);
                        qobj.as_mut().set_rx_buffer_dropped(rx_dropped);
                        qobj.as_mut().set_latency_test_active(latency_active);
                        qobj.as_mut()
                            .set_latency_test_path(QString::from(&latency_path));
                        qobj.as_mut().set_latency_log_dropped(latency_dropped);
                        qobj.as_mut().recover_audio();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    /// Android : le service de premier plan suit l'état du micro et du
    /// récepteur (processus gardé actif écran éteint). Sans effet ailleurs.
    fn sync_foreground_service(self: Pin<&mut Self>) {
        crate::platform::set_foreground_service(*self.emitter_running(), *self.receiver_running());
    }

    fn maybe_stop_telemetry(self: Pin<&mut Self>) {
        if !*self.emitter_running() && !*self.receiver_running() {
            self.rust().telemetry_running.store(false, Ordering::SeqCst);
        }
    }
}
