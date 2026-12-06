import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import com.wirelessmic.alarm 1.0

ApplicationWindow {
    id: root
    width: 860
    height: 620
    minimumWidth: 720
    minimumHeight: 540
    visible: true
    title: "Micro Sans Fil & Alarme UDP — Rust + Qt6 QML"
    color: "#0f172a"

    WirelessMicController {
        id: ctrl
    }

    // Visual pulse timer when alarm is active on the receiver
    property bool alarmFlash: false
    Timer {
        interval: 350
        running: ctrl.alarm_active
        repeat: true
        onTriggered: root.alarmFlash = !root.alarmFlash
        onRunningChanged: if (!running) root.alarmFlash = false
    }

    // Keyboard Spacebar shortcut for Push-to-Talk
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
        anchors.margins: 20
        spacing: 16

        // Header bar
        Rectangle {
            Layout.fillWidth: true
            height: 70
            radius: 12
            color: "#1e293b"
            border.color: "#334155"
            border.width: 1

            RowLayout {
                anchors.fill: parent
                anchors.margins: 14
                spacing: 16

                ColumnLayout {
                    spacing: 2
                    Label {
                        text: "Micro Sans Fil & Alarme Réseau"
                        font.pixelSize: 20
                        font.bold: true
                        color: "#f8fafc"
                    }
                    Label {
                        text: "IP locale : " + ctrl.local_ip + "   •   Protocole UDP temps réel (16 kHz PCM)"
                        font.pixelSize: 12
                        color: "#94a3b8"
                    }
                }

                Item { Layout.fillWidth: true }

                Label {
                    text: "Port UDP :"
                    color: "#cbd5e1"
                    font.pixelSize: 13
                }

                TextField {
                    id: portField
                    implicitWidth: 90
                    text: ctrl.udp_port.toString()
                    enabled: !ctrl.emitter_running && !ctrl.receiver_running
                    color: "#f8fafc"
                    horizontalAlignment: TextInput.AlignHCenter
                    validator: IntValidator { bottom: 1024; top: 65535 }
                    background: Rectangle {
                        radius: 6
                        color: "#0f172a"
                        border.color: portField.activeFocus ? "#38bdf8" : "#475569"
                    }
                    onEditingFinished: {
                        const val = parseInt(text)
                        if (!isNaN(val)) ctrl.udp_port = val
                    }
                }
            }
        }

        // Active Alarm Banner (visible when receiver alarm is triggered)
        Rectangle {
            Layout.fillWidth: true
            visible: ctrl.alarm_active
            height: visible ? 64 : 0
            radius: 10
            color: root.alarmFlash ? "#dc2626" : "#7f1d1d"
            border.color: "#fca5a5"
            border.width: 2

            RowLayout {
                anchors.fill: parent
                anchors.margins: 14
                spacing: 12

                Label {
                    text: "ALARME ACTIVE SUR LE RÉCEPTEUR !"
                    font.pixelSize: 18
                    font.bold: true
                    color: "#ffffff"
                    Layout.fillWidth: true
                }

                Button {
                    text: "COUPER LA SIRÈNE"
                    font.bold: true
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

        // Main two-column area: Emitter (left) & Receiver (right)
        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 16

            // LEFT PANEL: EMITTER (WIRELESS MIC)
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
                            text: "ÉMETTEUR (Micro sans fil)"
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
                            id: targetIpField
                            Layout.fillWidth: true
                            text: ctrl.target_ip
                            enabled: !ctrl.emitter_running
                            placeholderText: "ex: 192.168.1.50"
                            color: "#f8fafc"
                            background: Rectangle {
                                radius: 6
                                color: "#0f172a"
                                border.color: targetIpField.activeFocus ? "#38bdf8" : "#475569"
                            }
                            onTextChanged: ctrl.target_ip = text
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
                        text: "Mode Push-to-Talk (maintenir pour parler / Espace)"
                        onToggled: ctrl.set_push_to_talk(checked)
                        contentItem: Label {
                            text: parent.text
                            color: "#e2e8f0"
                            leftPadding: parent.indicator.width + parent.spacing
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    // Push-to-Talk button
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
                                if (!ctrl.push_to_talk_mode) return "DIFFUSION CONTINUE EN COURS"
                                return ctrl.ptt_pressed ? "VOUS PARLEZ EN DIRECT..." : "MAINTENIR POUR PARLER"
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

                    // Mic VU meter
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

                    // Mic Gain slider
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

                    // Remote Alarm Trigger Button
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

            // RIGHT PANEL: RECEIVER (SPEAKER + SIREN)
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

                    // Receiver VU meter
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

                    // Siren Volume slider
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

                    // Packet stats box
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

        // Bottom Status Bar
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
