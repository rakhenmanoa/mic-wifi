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
    .files(["src/bridge.rs"])
    .build();
}
