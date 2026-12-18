//! Intégrations propres à la plateforme.

/// Android : demande au service de premier plan de suivre l'état du micro et
/// du récepteur (voir `packaging/android/package/src/.../MicWifiService.java`).
///
/// Tant que l'un des deux tourne, le service garde le processus actif écran
/// éteint ou application en arrière-plan, et maintient le Wi-Fi éveillé ; quand
/// les deux sont arrêtés, il est supprimé. Ne fait rien hors Android.
#[cfg(target_os = "android")]
pub fn set_foreground_service(microphone: bool, speaker: bool) {
    extern "C" {
        /// Définie dans `android/main.cpp`.
        fn mic_wifi_android_set_active(microphone: bool, speaker: bool);
    }
    // SAFETY: fonction C++ sans pointeur, appelée depuis le fil Qt.
    unsafe { mic_wifi_android_set_active(microphone, speaker) }
}

/// Voir la version Android : sans effet sur les autres plateformes.
#[cfg(not(target_os = "android"))]
pub fn set_foreground_service(_microphone: bool, _speaker: bool) {}
