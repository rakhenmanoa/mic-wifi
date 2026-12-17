use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    let mut builder = CxxQtBuilder::new_qml_module(
        QmlModule::new("com.wirelessmic.alarm")
            .version(1, 0)
            .qml_file("qml/Main.qml")
            .qml_file("qml/Tray.qml"),
    )
    .qt_module("Qml")
    .qt_module("Quick")
    .qt_module("QuickControls2");

    // Bureau : QApplication + Widgets pour Qt Labs Platform (zone de
    // notification). Android n'a pas de barre d'état système et n'embarque pas
    // Qt Widgets dans ce portage : le menu est chargé via Tray.qml uniquement
    // sur les plateformes de bureau.
    if target_os != "android" {
        builder = builder.qt_module("Widgets").cpp_file("src/app.cpp");
    }

    builder
        // Icône embarquée dans le binaire : l'icône de la zone de notification
        // doit être disponible même quand l'application n'est pas installée.
        .qrc("assets/assets.qrc")
        .files(["src/bridge.rs"])
        .build();
}
