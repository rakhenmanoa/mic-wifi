use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(
        QmlModule::new("com.wirelessmic.alarm")
            .version(1, 0)
            .qml_file("qml/Main.qml"),
    )
    .qt_module("Qml")
    .qt_module("Quick")
    .qt_module("QuickControls2")
    // Widgets : nécessaire à l'icône/menu de la zone de notification
    // (Qt.labs.platform s'appuie sur QSystemTrayIcon et QMenu).
    .qt_module("Widgets")
    .cpp_file("src/app.cpp")
    // Icône embarquée dans le binaire : l'icône de la zone de notification doit
    // être disponible même quand l'application n'est pas installée.
    .qrc("assets/assets.qrc")
    .files(["src/bridge.rs"])
    .build();
}
