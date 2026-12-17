mod app;

use cxx_qt_lib::{QQmlApplicationEngine, QUrl};

/// Nom du fichier `.desktop` installé : permet au compositeur (KDE Plasma,
/// Wayland ou X11) d'associer la fenêtre à son icône dans la barre des tâches.
const DESKTOP_FILE_NAME: &str = "mic-wifi";

fn main() {
    let options = match mic_wifi::cli::parse(std::env::args()) {
        Ok(mic_wifi::cli::ParseResult::Run(options)) => options,
        Ok(mic_wifi::cli::ParseResult::Help) => {
            println!("{}", mic_wifi::cli::help_text());
            return;
        }
        Ok(mic_wifi::cli::ParseResult::Version) => {
            println!("mic-wifi {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(error) => {
            eprintln!("Erreur: {error}\n\n{}", mic_wifi::cli::help_text());
            std::process::exit(2);
        }
    };
    mic_wifi::cli::install(options);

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
