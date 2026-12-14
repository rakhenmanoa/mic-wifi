mod app;
mod audio;
mod bridge;
mod discovery;
mod feedback;
mod protocol;
mod theme;

use cxx_qt_lib::{QQmlApplicationEngine, QUrl};

/// Nom du fichier `.desktop` installé : permet au compositeur (KDE Plasma,
/// Wayland ou X11) d'associer la fenêtre à son icône dans la barre des tâches.
const DESKTOP_FILE_NAME: &str = "mic-wifi";

fn main() {
    // `QApplication` (et non `QGuiApplication`) : requis par Qt Labs Platform
    // pour l'icône et le menu de la zone de notification.
    app::create(DESKTOP_FILE_NAME);

    let mut engine = QQmlApplicationEngine::new();

    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from(
            "qrc:/qt/qml/com/wirelessmic/alarm/qml/Main.qml",
        ));
    }

    std::process::exit(app::exec());
}
