//! Création de l'instance Qt.
//!
//! `Qt.labs.platform` (icône de la zone de notification et son menu) s'appuie
//! sur `QSystemTrayIcon`/`QMenu` de Qt Widgets et refuse de fonctionner avec une
//! simple `QGuiApplication`. On construit donc un `QApplication` ici, ce que
//! `cxx-qt-lib` ne sait pas faire, puis on rend la main à Rust.

use std::ffi::CString;
use std::os::raw::{c_char, c_int};

extern "C" {
    fn mic_wifi_app_create(desktop_file_name: *const c_char);
    fn mic_wifi_app_exec() -> c_int;
}

/// Crée l'instance `QApplication` (à appeler avant toute autre création Qt).
pub fn create(desktop_file_name: &str) {
    let name = CString::new(desktop_file_name).unwrap_or_default();
    unsafe { mic_wifi_app_create(name.as_ptr()) }
}

/// Lance la boucle d'évènements Qt et renvoie le code de sortie.
pub fn exec() -> i32 {
    unsafe { mic_wifi_app_exec() }
}
