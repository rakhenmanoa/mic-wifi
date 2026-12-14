mod app;
mod audio;
mod bridge;
mod cli;
mod discovery;
mod feedback;
mod protocol;
mod theme;

use cxx_qt_lib::{QQmlApplicationEngine, QUrl};

/// Nom du fichier `.desktop` installé : permet au compositeur (KDE Plasma,
/// Wayland ou X11) d'associer la fenêtre à son icône dans la barre des tâches.
const DESKTOP_FILE_NAME: &str = "mic-wifi";

fn main() {
    let options = match cli::parse(std::env::args()) {
        Ok(cli::ParseResult::Run(options)) => options,
        Ok(cli::ParseResult::Help) => {
            println!("{}", cli::help_text());
            return;
        }
        Ok(cli::ParseResult::Version) => {
            println!("mic-wifi {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(error) => {
            eprintln!("Erreur: {error}\n\n{}", cli::help_text());
            std::process::exit(2);
        }
    };
    cli::install(options);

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
