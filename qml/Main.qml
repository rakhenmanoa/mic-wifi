import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import com.wirelessmic.alarm 1.0

ApplicationWindow {
    id: root
    width: 880
    height: 640
    minimumWidth: 340
    minimumHeight: 480
    visible: true
    title: "Micro Karaoké Sans Fil & Alarme — Qt6 QML"
    color: "#0f172a"

    WirelessMicController {
        id: ctrl
    }

    // Option interface mobile : manuelle ou automatique si l'écran est étroit (téléphone)
    property bool manualMobileMode: false
    readonly property bool isMobile: manualMobileMode || root.width < 540
    property int mobileTab: 0 // 0 = Micro Karaoké, 1 = Haut-parleur, 2 = Réseau

    function toggleInterfaceMode() {
        manualMobileMode = !manualMobileMode
        if (manualMobileMode && root.width >= 660) {
            root.width = 410
            root.height = 760
        } else if (!manualMobileMode && root.width < 540) {
            root.width = 880
            root.height = 640
        }
    }

    // Clignotement visuel quand l'alarme sonne sur le récepteur
    property bool alarmFlash: false
    Timer {
        interval: 350
        running: ctrl.alarm_active
        repeat: true
        onTriggered: root.alarmFlash = !root.alarmFlash
        onRunningChanged: if (!running) root.alarmFlash = false
    }

    // Raccourci barre Espace pour Push-to-Talk
    Item {
        anchors.fill: parent
        focus: true
        Keys.onPressed: (event) => {
            if (event.key === Qt.Key_Space && !event.isAutoRepeat && ctrl.emitter_running && ctrl.push_to_talk_mode) {
                ctrl.set_ptt_pressed_state(true)
                event.accepted = true
            }
        }
        Keys.onReleased: (event) => {
            if (event.key === Qt.Key_Space && !event.isAutoRepeat && ctrl.emitter_running && ctrl.push_to_talk_mode) {
                ctrl.set_ptt_pressed_state(false)
                event.accepted = true
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: root.isMobile ? 12 : 20
        spacing: root.isMobile ? 10 : 16

        // Barre d'en-tête
        Rectangle {
            Layout.fillWidth: true
            height: root.isMobile ? 62 : 70
            radius: 12
            color: "#1e293b"
            border.color: "#334155"
            border.width: 1

            RowLayout {
                anchors.fill: parent
                anchors.margins: root.isMobile ? 10 : 14
                spacing: 10

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Label {
                        text: root.isMobile ? "Micro Karaoké" : "Micro Karaoké Sans Fil & Alarme"
                        font.pixelSize: root.isMobile ? 17 : 20
                        font.bold: true
                        color: "#f8fafc"
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }
                    Label {
                        text: "IP : " + ctrl.local_ip + (root.isMobile ? " :" + ctrl.udp_port : "   •   UDP 16 kHz PCM")
                        font.pixelSize: 12
                        color: "#94a3b8"
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }
                }

                Label {
                    visible: !root.isMobile
                    text: "Port UDP :"
                    color: "#cbd5e1"
                    font.pixelSize: 13
                }

                TextField {
                    id: desktopPortField
                    visible: !root.isMobile
                    implicitWidth: 86
                    text: ctrl.udp_port.toString()
                    enabled: !ctrl.emitter_running && !ctrl.receiver_running
                    color: "#f8fafc"
                    horizontalAlignment: TextInput.AlignHCenter
                    validator: IntValidator { bottom: 1024; top: 65535 }
                    background: Rectangle {
                        radius: 6
                        color: "#0f172a"
                        border.color: desktopPortField.activeFocus ? "#38bdf8" : "#475569"
                    }
                    onEditingFinished: {
                        const val = parseInt(text)
                        if (!isNaN(val)) ctrl.udp_port = val
                    }
                }

                // Bouton bascule Interface Mobile / Bureau
                Button {
                    text: root.isMobile ? "Vue Bureau" : "Vue Mobile"
                    onClicked: root.toggleInterfaceMode()
                    background: Rectangle {
                        radius: 8
                        color: root.manualMobileMode ? "#7c3aed" : (parent.down ? "#334155" : "#0f172a")
                        border.color: root.manualMobileMode ? "#c4b5fd" : "#475569"
                        border.width: 1
                    }
                    contentItem: Label {
                        text: parent.text
                        color: "#f8fafc"
                        font.bold: true
                        font.pixelSize: 12
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        leftPadding: 10
                        rightPadding: 10
                        topPadding: 6
                        bottomPadding: 6
                    }
                }
            }
        }

        // Bandeau d'alarme active (commun Bureau & Mobile)
        Rectangle {
            Layout.fillWidth: true
            visible: ctrl.alarm_active
            height: visible ? (root.isMobile ? 58 : 64) : 0
            radius: 10
            color: root.alarmFlash ? "#dc2626" : "#7f1d1d"
            border.color: "#fca5a5"
            border.width: 2

            RowLayout {
                anchors.fill: parent
                anchors.margins: 10
                spacing: 10

                Label {
                    text: root.isMobile ? "ALARME ACTIVE !" : "ALARME ACTIVE SUR LE RÉCEPTEUR !"
                    font.pixelSize: root.isMobile ? 15 : 18
                    font.bold: true
                    color: "#ffffff"
                    Layout.fillWidth: true
                }

                Button {
                    text: "COUPER"
                    onClicked: ctrl.silence_local_alarm()
                    background: Rectangle {
                        radius: 8
                        color: parent.down ? "#e2e8f0" : "#ffffff"
                    }
                    contentItem: Label {
                        text: parent.text
                        color: "#991b1b"
                        font.bold: true
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        padding: 8
                    }
                }
            }
        }

        // ====================================================================
        // VUE BUREAU (2 colonnes : Émetteur + Récepteur)
        // ====================================================================
        RowLayout {
            visible: !root.isMobile
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 16

            // PANNEAU GAUCHE : ÉMETTEUR (MICRO KARAOKÉ)
            Rectangle {
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 12
                color: "#1e293b"
                border.color: ctrl.emitter_running ? "#38bdf8" : "#334155"
                border.width: ctrl.emitter_running ? 2 : 1

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 18
                    spacing: 14

                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "ÉMETTEUR (Micro Karaoké)"
                            font.pixelSize: 16
                            font.bold: true
                            color: "#38bdf8"
                        }
                        Item { Layout.fillWidth: true }
                        Rectangle {
                            width: 10
                            height: 10
                            radius: 5
                            color: ctrl.emitter_running ? "#22c55e" : "#64748b"
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        Label {
                            text: "IP cible :"
                            color: "#cbd5e1"
                        }
                        TextField {
                            id: desktopTargetIpField
                            Layout.fillWidth: true
                            text: ctrl.target_ip
                            enabled: !ctrl.emitter_running
                            placeholderText: "ex: 192.168.1.50"
                            color: "#f8fafc"
                            background: Rectangle {
                                radius: 6
                                color: "#0f172a"
                                border.color: desktopTargetIpField.activeFocus ? "#38bdf8" : "#475569"
                            }
                            onTextEdited: ctrl.target_ip = text
                        }
                        Button {
                            text: "Ping"
                            onClicked: ctrl.send_ping()
                        }
                    }

                    Button {
                        Layout.fillWidth: true
                        height: 42
                        text: ctrl.emitter_running ? "Arrêter le Micro" : "Démarrer le Micro"
                        onClicked: ctrl.toggle_emitter()
                        background: Rectangle {
                            radius: 8
                            color: ctrl.emitter_running
                                   ? (parent.down ? "#b91c1c" : "#ef4444")
                                   : (parent.down ? "#0284c7" : "#0ea5e9")
                        }
                        contentItem: Label {
                            text: parent.text
                            color: "#ffffff"
                            font.bold: true
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    CheckBox {
                        checked: ctrl.push_to_talk_mode
                        text: "Mode Push-to-Talk (maintenir pour chanter / Espace)"
                        onToggled: ctrl.set_push_to_talk(checked)
                        contentItem: Label {
                            text: parent.text
                            color: "#e2e8f0"
                            leftPadding: parent.indicator.width + parent.spacing
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    // Bouton Push-to-Talk
                    Rectangle {
                        Layout.fillWidth: true
                        height: 68
                        radius: 10
                        opacity: ctrl.emitter_running ? 1.0 : 0.45
                        color: {
                            if (!ctrl.emitter_running) return "#334155"
                            if (!ctrl.push_to_talk_mode || ctrl.ptt_pressed) return "#16a34a"
                            return "#2563eb"
                        }
                        border.color: (ctrl.emitter_running && (!ctrl.push_to_talk_mode || ctrl.ptt_pressed))
                                      ? "#86efac" : "#60a5fa"
                        border.width: 2

                        Label {
                            anchors.centerIn: parent
                            text: {
                                if (!ctrl.emitter_running) return "Démarrez le micro ci-dessus"
                                if (!ctrl.push_to_talk_mode) return "MICRO KARAOKÉ EN DIRECT"
                                return ctrl.ptt_pressed ? "VOUS CHANTEZ EN DIRECT..." : "MAINTENIR POUR CHANTER"
                            }
                            color: "#ffffff"
                            font.bold: true
                            font.pixelSize: 14
                        }

                        MouseArea {
                            anchors.fill: parent
                            enabled: ctrl.emitter_running && ctrl.push_to_talk_mode
                            onPressed: ctrl.set_ptt_pressed_state(true)
                            onReleased: ctrl.set_ptt_pressed_state(false)
                            onCanceled: ctrl.set_ptt_pressed_state(false)
                        }
                    }

                    // VU-mètre micro
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Label {
                            text: "Niveau micro :"
                            color: "#cbd5e1"
                            font.pixelSize: 12
                        }
                        Rectangle {
                            Layout.fillWidth: true
                            height: 14
                            radius: 7
                            color: "#0f172a"
                            border.color: "#334155"
                            Rectangle {
                                width: Math.max(0, Math.min(1, ctrl.mic_level)) * parent.width
                                height: parent.height
                                radius: 7
                                color: ctrl.mic_level > 0.8 ? "#ef4444"
                                     : ctrl.mic_level > 0.5 ? "#eab308" : "#22c55e"
                            }
                        }
                    }

                    // Gain micro
                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Gain : " + ctrl.mic_gain.toFixed(1) + "x"
                            color: "#cbd5e1"
                            font.pixelSize: 12
                            Layout.preferredWidth: 80
                        }
                        Slider {
                            Layout.fillWidth: true
                            from: 0.2
                            to: 3.0
                            stepSize: 0.1
                            value: ctrl.mic_gain
                            onMoved: ctrl.set_gain(value)
                        }
                    }

                    Item { Layout.fillHeight: true }

                    // Bouton alarme distante
                    Button {
                        Layout.fillWidth: true
                        height: 52
                        text: ctrl.remote_alarm_sent
                              ? "COUPER L'ALARME DISTANTE"
                              : "DÉCLENCHER L'ALARME DISTANTE"
                        onClicked: ctrl.toggle_remote_alarm()
                        background: Rectangle {
                            radius: 10
                            color: ctrl.remote_alarm_sent
                                   ? (parent.down ? "#991b1b" : "#dc2626")
                                   : (parent.down ? "#b45309" : "#d97706")
                            border.color: "#fde68a"
                            border.width: ctrl.remote_alarm_sent ? 2 : 0
                        }
                        contentItem: Label {
                            text: parent.text
                            color: "#ffffff"
                            font.bold: true
                            font.pixelSize: 14
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }
                }
            }

            // PANNEAU DROIT : RÉCEPTEUR (HAUT-PARLEUR & SIRÈNE)
            Rectangle {
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 12
                color: "#1e293b"
                border.color: ctrl.receiver_running ? "#22c55e" : "#334155"
                border.width: ctrl.receiver_running ? 2 : 1

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 18
                    spacing: 14

                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "RÉCEPTEUR (Haut-parleur & Sirène)"
                            font.pixelSize: 16
                            font.bold: true
                            color: "#4ade80"
                        }
                        Item { Layout.fillWidth: true }
                        Rectangle {
                            width: 10
                            height: 10
                            radius: 5
                            color: ctrl.receiver_running ? "#22c55e" : "#64748b"
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        color: "#94a3b8"
                        font.pixelSize: 12
                        text: "Écoute les paquets audio UDP sur le port " + ctrl.udp_port + " et déclenche la sirène si un émetteur active l'alarme."
                    }

                    Button {
                        Layout.fillWidth: true
                        height: 42
                        text: ctrl.receiver_running ? "Arrêter l'Écoute" : "Démarrer l'Écoute"
                        onClicked: ctrl.toggle_receiver()
                        background: Rectangle {
                            radius: 8
                            color: ctrl.receiver_running
                                   ? (parent.down ? "#b91c1c" : "#ef4444")
                                   : (parent.down ? "#15803d" : "#16a34a")
                        }
                        contentItem: Label {
                            text: parent.text
                            color: "#ffffff"
                            font.bold: true
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Label {
                            text: "Niveau audio reçu / sortie :"
                            color: "#cbd5e1"
                            font.pixelSize: 12
                        }
                        Rectangle {
                            Layout.fillWidth: true
                            height: 14
                            radius: 7
                            color: "#0f172a"
                            border.color: "#334155"
                            Rectangle {
                                width: Math.max(0, Math.min(1, ctrl.rx_level)) * parent.width
                                height: parent.height
                                radius: 7
                                color: ctrl.alarm_active ? "#ef4444" : "#38bdf8"
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Sirène : " + Math.round(ctrl.alarm_volume * 100) + "%"
                            color: "#cbd5e1"
                            font.pixelSize: 12
                            Layout.preferredWidth: 85
                        }
                        Slider {
                            Layout.fillWidth: true
                            from: 0.0
                            to: 1.0
                            stepSize: 0.05
                            value: ctrl.alarm_volume
                            onMoved: ctrl.set_siren_volume(value)
                        }
                    }

                    Button {
                        Layout.fillWidth: true
                        height: 40
                        text: ctrl.alarm_active ? "Couper la sirène locale" : "Tester la sirène locale"
                        enabled: ctrl.receiver_running
                        onClicked: ctrl.test_local_siren()
                    }

                    Item { Layout.fillHeight: true }

                    Rectangle {
                        Layout.fillWidth: true
                        height: 72
                        radius: 8
                        color: "#0f172a"
                        border.color: "#334155"

                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: 10
                            spacing: 4
                            Label {
                                text: "Télémétrie UDP"
                                color: "#94a3b8"
                                font.bold: true
                                font.pixelSize: 12
                            }
                            Label {
                                text: "Paquets envoyés (TX) : " + ctrl.tx_packets + "   |   Paquets reçus (RX) : " + ctrl.rx_packets
                                color: "#e2e8f0"
                                font.pixelSize: 12
                            }
                        }
                    }
                }
            }
        }

        // ====================================================================
        // VUE MOBILE / TÉLÉPHONE (interface tactile portrait à onglets)
        // ====================================================================
        ColumnLayout {
            visible: root.isMobile
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 12

            // Barre d'onglets tactiles
            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Repeater {
                    model: ["Micro Karaoké", "Haut-parleur", "Réseau"]
                    Button {
                        required property int index
                        required property string modelData
                        Layout.fillWidth: true
                        height: 44
                        text: modelData
                        onClicked: root.mobileTab = index
                        background: Rectangle {
                            radius: 10
                            color: root.mobileTab === index ? "#0ea5e9" : "#1e293b"
                            border.color: root.mobileTab === index ? "#7dd3fc" : "#334155"
                            border.width: 1
                        }
                        contentItem: Label {
                            text: parent.text
                            color: "#ffffff"
                            font.bold: root.mobileTab === index
                            font.pixelSize: 13
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }
                }
            }

            // ONGLET 0 : MICRO KARAOKÉ MOBILE
            Rectangle {
                visible: root.mobileTab === 0
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 14
                color: "#1e293b"
                border.color: ctrl.emitter_running ? "#38bdf8" : "#334155"
                border.width: ctrl.emitter_running ? 2 : 1

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 14

                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Cible : " + ctrl.target_ip + ":" + ctrl.udp_port
                            color: "#94a3b8"
                            font.pixelSize: 13
                            Layout.fillWidth: true
                        }
                        Button {
                            text: "Config"
                            onClicked: root.mobileTab = 2
                            background: Rectangle {
                                radius: 6
                                color: "#0f172a"
                                border.color: "#475569"
                            }
                            contentItem: Label {
                                text: parent.text
                                color: "#cbd5e1"
                                font.pixelSize: 12
                                padding: 6
                            }
                        }
                    }

                    // Activation micro + mode continu / PTT
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        Button {
                            Layout.fillWidth: true
                            height: 50
                            text: ctrl.emitter_running ? "Couper Micro" : "Activer Micro"
                            onClicked: ctrl.toggle_emitter()
                            background: Rectangle {
                                radius: 10
                                color: ctrl.emitter_running
                                       ? (parent.down ? "#b91c1c" : "#ef4444")
                                       : (parent.down ? "#0284c7" : "#0ea5e9")
                            }
                            contentItem: Label {
                                text: parent.text
                                color: "#ffffff"
                                font.bold: true
                                font.pixelSize: 14
                                horizontalAlignment: Text.AlignHCenter
                                verticalAlignment: Text.AlignVCenter
                            }
                        }

                        Button {
                            Layout.fillWidth: true
                            height: 50
                            text: ctrl.push_to_talk_mode ? "Mode : Push-to-Talk" : "Mode : Continu"
                            onClicked: ctrl.set_push_to_talk(!ctrl.push_to_talk_mode)
                            background: Rectangle {
                                radius: 10
                                color: ctrl.push_to_talk_mode ? "#1d4ed8" : "#15803d"
                            }
                            contentItem: Label {
                                text: parent.text
                                color: "#ffffff"
                                font.bold: true
                                font.pixelSize: 13
                                horizontalAlignment: Text.AlignHCenter
                                verticalAlignment: Text.AlignVCenter
                            }
                        }
                    }

                    // Grand bouton tactile central de micro Karaoké
                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 160

                        Rectangle {
                            id: micPad
                            anchors.centerIn: parent
                            width: Math.min(parent.width, parent.height) * 0.88
                            height: width
                            radius: width / 2
                            opacity: ctrl.emitter_running ? 1.0 : 0.45
                            color: {
                                if (!ctrl.emitter_running) return "#334155"
                                if (!ctrl.push_to_talk_mode || ctrl.ptt_pressed) return "#16a34a"
                                return "#2563eb"
                            }
                            border.color: (ctrl.emitter_running && (!ctrl.push_to_talk_mode || ctrl.ptt_pressed))
                                          ? "#86efac" : "#60a5fa"
                            border.width: 4 + ctrl.mic_level * 8

                            ColumnLayout {
                                anchors.centerIn: parent
                                width: parent.width * 0.78
                                spacing: 6

                                Label {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignHCenter
                                    wrapMode: Text.WordWrap
                                    text: {
                                        if (!ctrl.emitter_running) return "MICRO ARRÊTÉ"
                                        if (!ctrl.push_to_talk_mode) return "CHANT EN DIRECT"
                                        return ctrl.ptt_pressed ? "EN ÉMISSION..." : "MAINTENIR POUR CHANTER"
                                    }
                                    color: "#ffffff"
                                    font.bold: true
                                    font.pixelSize: 17
                                }

                                Label {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignHCenter
                                    text: ctrl.emitter_running
                                          ? (ctrl.push_to_talk_mode ? "Appuyez et maintenez" : "Micro ouvert en continu")
                                          : "Appuyez sur Activer Micro"
                                    color: "#e2e8f0"
                                    font.pixelSize: 12
                                }
                            }

                            MouseArea {
                                anchors.fill: parent
                                enabled: ctrl.emitter_running && ctrl.push_to_talk_mode
                                onPressed: ctrl.set_ptt_pressed_state(true)
                                onReleased: ctrl.set_ptt_pressed_state(false)
                                onCanceled: ctrl.set_ptt_pressed_state(false)
                            }
                        }
                    }

                    // VU-mètre large tactile
                    Rectangle {
                        Layout.fillWidth: true
                        height: 18
                        radius: 9
                        color: "#0f172a"
                        border.color: "#334155"
                        Rectangle {
                            width: Math.max(0, Math.min(1, ctrl.mic_level)) * parent.width
                            height: parent.height
                            radius: 9
                            color: ctrl.mic_level > 0.8 ? "#ef4444"
                                 : ctrl.mic_level > 0.5 ? "#eab308" : "#22c55e"
                        }
                    }

                    // Gain micro tactile
                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Gain " + ctrl.mic_gain.toFixed(1) + "x"
                            color: "#cbd5e1"
                            font.pixelSize: 13
                            Layout.preferredWidth: 78
                        }
                        Slider {
                            Layout.fillWidth: true
                            from: 0.2
                            to: 3.0
                            stepSize: 0.1
                            value: ctrl.mic_gain
                            onMoved: ctrl.set_gain(value)
                        }
                    }

                    // Gros bouton Alarme / Sirène
                    Button {
                        Layout.fillWidth: true
                        height: 54
                        text: ctrl.remote_alarm_sent
                              ? "COUPER L'ALARME DISTANTE"
                              : "SIRÈNE / ALARME DISTANTE"
                        onClicked: ctrl.toggle_remote_alarm()
                        background: Rectangle {
                            radius: 12
                            color: ctrl.remote_alarm_sent
                                   ? (parent.down ? "#991b1b" : "#dc2626")
                                   : (parent.down ? "#b45309" : "#d97706")
                            border.color: "#fde68a"
                            border.width: ctrl.remote_alarm_sent ? 2 : 0
                        }
                        contentItem: Label {
                            text: parent.text
                            color: "#ffffff"
                            font.bold: true
                            font.pixelSize: 15
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }
                }
            }

            // ONGLET 1 : RÉCEPTEUR / HAUT-PARLEUR MOBILE
            Rectangle {
                visible: root.mobileTab === 1
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 14
                color: "#1e293b"
                border.color: ctrl.receiver_running ? "#22c55e" : "#334155"
                border.width: ctrl.receiver_running ? 2 : 1

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 16

                    Label {
                        text: "Récepteur Audio & Sirène"
                        font.pixelSize: 18
                        font.bold: true
                        color: "#4ade80"
                    }

                    Label {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        color: "#94a3b8"
                        font.pixelSize: 13
                        text: "Activez ce mode si cet appareil sert d'enceinte / récepteur sur le port UDP " + ctrl.udp_port + "."
                    }

                    Button {
                        Layout.fillWidth: true
                        height: 54
                        text: ctrl.receiver_running ? "Arrêter l'Écoute" : "Démarrer l'Écoute"
                        onClicked: ctrl.toggle_receiver()
                        background: Rectangle {
                            radius: 12
                            color: ctrl.receiver_running
                                   ? (parent.down ? "#b91c1c" : "#ef4444")
                                   : (parent.down ? "#15803d" : "#16a34a")
                        }
                        contentItem: Label {
                            text: parent.text
                            color: "#ffffff"
                            font.bold: true
                            font.pixelSize: 15
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Label {
                            text: "Niveau audio sortie :"
                            color: "#cbd5e1"
                            font.pixelSize: 13
                        }
                        Rectangle {
                            Layout.fillWidth: true
                            height: 18
                            radius: 9
                            color: "#0f172a"
                            border.color: "#334155"
                            Rectangle {
                                width: Math.max(0, Math.min(1, ctrl.rx_level)) * parent.width
                                height: parent.height
                                radius: 9
                                color: ctrl.alarm_active ? "#ef4444" : "#38bdf8"
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Sirène " + Math.round(ctrl.alarm_volume * 100) + "%"
                            color: "#cbd5e1"
                            font.pixelSize: 13
                            Layout.preferredWidth: 85
                        }
                        Slider {
                            Layout.fillWidth: true
                            from: 0.0
                            to: 1.0
                            stepSize: 0.05
                            value: ctrl.alarm_volume
                            onMoved: ctrl.set_siren_volume(value)
                        }
                    }

                    Button {
                        Layout.fillWidth: true
                        height: 48
                        text: ctrl.alarm_active ? "Couper la sirène locale" : "Tester la sirène locale"
                        enabled: ctrl.receiver_running
                        onClicked: ctrl.test_local_siren()
                    }

                    Item { Layout.fillHeight: true }
                }
            }

            // ONGLET 2 : RÉSEAU & RÉGLAGES MOBILE
            Rectangle {
                visible: root.mobileTab === 2
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 14
                color: "#1e293b"
                border.color: "#334155"
                border.width: 1

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 14

                    Label {
                        text: "Connexion Réseau Wi-Fi / UDP"
                        font.pixelSize: 18
                        font.bold: true
                        color: "#f8fafc"
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        height: 54
                        radius: 10
                        color: "#0f172a"
                        border.color: "#334155"
                        RowLayout {
                            anchors.fill: parent
                            anchors.margins: 12
                            Label {
                                text: "Mon IP locale :"
                                color: "#94a3b8"
                                font.pixelSize: 13
                            }
                            Item { Layout.fillWidth: true }
                            Label {
                                text: ctrl.local_ip
                                color: "#38bdf8"
                                font.bold: true
                                font.pixelSize: 14
                            }
                        }
                    }

                    Label {
                        text: "Adresse IP du récepteur (PC / enceinte) :"
                        color: "#cbd5e1"
                        font.pixelSize: 13
                    }

                    TextField {
                        id: mobileTargetIpField
                        Layout.fillWidth: true
                        height: 46
                        text: ctrl.target_ip
                        enabled: !ctrl.emitter_running
                        placeholderText: "ex: 192.168.1.50"
                        color: "#f8fafc"
                        font.pixelSize: 15
                        background: Rectangle {
                            radius: 8
                            color: "#0f172a"
                            border.color: mobileTargetIpField.activeFocus ? "#38bdf8" : "#475569"
                        }
                        onTextEdited: ctrl.target_ip = text
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10
                        Label {
                            text: "Port UDP :"
                            color: "#cbd5e1"
                            font.pixelSize: 13
                        }
                        TextField {
                            id: mobilePortField
                            Layout.fillWidth: true
                            height: 44
                            text: ctrl.udp_port.toString()
                            enabled: !ctrl.emitter_running && !ctrl.receiver_running
                            color: "#f8fafc"
                            font.pixelSize: 15
                            horizontalAlignment: TextInput.AlignHCenter
                            validator: IntValidator { bottom: 1024; top: 65535 }
                            background: Rectangle {
                                radius: 8
                                color: "#0f172a"
                                border.color: mobilePortField.activeFocus ? "#38bdf8" : "#475569"
                            }
                            onEditingFinished: {
                                const val = parseInt(text)
                                if (!isNaN(val)) ctrl.udp_port = val
                            }
                        }
                    }

                    Button {
                        Layout.fillWidth: true
                        height: 46
                        text: "Tester la connexion (Ping UDP)"
                        onClicked: ctrl.send_ping()
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        height: 70
                        radius: 10
                        color: "#0f172a"
                        border.color: "#334155"
                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: 12
                            spacing: 4
                            Label {
                                text: "Télémétrie UDP"
                                color: "#94a3b8"
                                font.bold: true
                                font.pixelSize: 12
                            }
                            Label {
                                text: "TX : " + ctrl.tx_packets + " paquets   |   RX : " + ctrl.rx_packets + " paquets"
                                color: "#e2e8f0"
                                font.pixelSize: 13
                            }
                        }
                    }

                    Item { Layout.fillHeight: true }
                }
            }
        }

        // Barre de statut en bas
        Rectangle {
            Layout.fillWidth: true
            height: 36
            radius: 8
            color: "#1e293b"
            border.color: "#334155"

            Label {
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.right: parent.right
                anchors.rightMargin: 12
                elide: Text.ElideRight
                text: "Statut : " + ctrl.status_text
                color: "#cbd5e1"
                font.pixelSize: 12
            }
        }
    }
}
