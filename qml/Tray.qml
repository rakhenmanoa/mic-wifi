import QtQuick
import Qt.labs.platform as Platform

// Zone de notification de bureau. Ce fichier n'est chargé que hors Android
// (voir le Loader dans Main.qml) : Qt.labs.platform/QSystemTrayIcon n'existe
// pas sur mobile.
Item {
    id: root

    visible: false

    readonly property bool available: tray.available
    property string statusText: ""
    property bool emitterRunning: false
    property bool receiverRunning: false
    property bool alarmActive: false
    property bool windowVisible: true

    signal toggleWindowRequested()
    signal toggleEmitterRequested()
    signal toggleReceiverRequested()
    signal silenceAlarmRequested()
    signal quitRequested()

    Platform.SystemTrayIcon {
        id: tray
        visible: true
        icon.source: "qrc:/mic-wifi.svg"
        tooltip: "mic-wifi — " + root.statusText

        onActivated: function (reason) {
            if (reason === Platform.SystemTrayIcon.Trigger || reason === Platform.SystemTrayIcon.DoubleClick)
                root.toggleWindowRequested()
        }

        menu: Platform.Menu {
            Platform.MenuItem {
                text: root.windowVisible ? "Masquer la fenêtre" : "Afficher la fenêtre"
                onTriggered: root.toggleWindowRequested()
            }

            Platform.MenuSeparator {}

            Platform.MenuItem {
                text: "Micro (émission)"
                checkable: true
                checked: root.emitterRunning
                onTriggered: root.toggleEmitterRequested()
            }

            Platform.MenuItem {
                text: "Haut-parleur (réception)"
                checkable: true
                checked: root.receiverRunning
                onTriggered: root.toggleReceiverRequested()
            }

            Platform.MenuItem {
                text: "Couper la sirène"
                visible: root.alarmActive
                enabled: root.alarmActive
                onTriggered: root.silenceAlarmRequested()
            }

            Platform.MenuSeparator {}

            Platform.MenuItem {
                text: "Quitter"
                onTriggered: root.quitRequested()
            }
        }
    }
}
