import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Qt.labs.platform as Platform
import com.wirelessmic.alarm 1.0

ApplicationWindow {
    id: root
    width: 900
    height: 660
    minimumWidth: 340
    minimumHeight: 480
    visible: true
    title: "Micro Karaoké Sans Fil & Alarme — Qt6 QML"
    color: theme.page

    WirelessMicController {
        id: ctrl
    }

    // ------------------------------------------------------------------
    // Thème : couleurs reprises du schéma KDE Plasma de l'utilisateur
    // (accent compris), les nuances d'état étant dérivées de la palette.
    // ------------------------------------------------------------------
    QtObject {
        id: theme

        readonly property color page: ctrl.theme_page
        readonly property color card: ctrl.theme_card
        readonly property color field: ctrl.theme_field
        readonly property color border: ctrl.theme_border
        readonly property color text: ctrl.theme_text
        readonly property color textMuted: ctrl.theme_text_muted
        readonly property color textStrong: ctrl.theme_text_strong

        readonly property color accent: ctrl.theme_accent
        readonly property color accentHover: Qt.lighter(accent, 1.18)
        readonly property color accentDown: Qt.darker(accent, 1.18)
        readonly property color accentSoft: Qt.lighter(accent, 1.55)
        readonly property color onAccent: ctrl.theme_accent_text

        readonly property color positive: ctrl.theme_positive
        readonly property color positiveHover: Qt.lighter(positive, 1.15)
        readonly property color positiveDown: Qt.darker(positive, 1.2)
        readonly property color positiveSoft: Qt.lighter(positive, 1.45)

        readonly property color negative: ctrl.theme_negative
        readonly property color negativeHover: Qt.lighter(negative, 1.15)
        readonly property color negativeDown: Qt.darker(negative, 1.25)
        readonly property color negativeSoft: Qt.lighter(negative, 1.45)

        readonly property color warning: ctrl.theme_warning
        readonly property color warningHover: Qt.lighter(warning, 1.15)
        readonly property color warningDown: Qt.darker(warning, 1.2)

        readonly property color ghost: field
        readonly property color ghostHover: card
        readonly property color ghostDown: page

        // Noir ou blanc, selon ce qui se lit le mieux sur un aplat donné.
        function on(color) {
            return (0.299 * color.r + 0.587 * color.g + 0.114 * color.b) > 0.55 ? "#1c1c1c" : "#ffffff"
        }
    }

    // ------------------------------------------------------------------
    // Zone de notification : icône de barre d'état avec un menu d'accès
    // rapide au micro, au haut-parleur et à la sirène, fenêtre masquée.
    // ------------------------------------------------------------------
    // Fermer la fenêtre la masque : l'application reste joignable par la
    // zone de notification, et « Quitter » la termine vraiment.
    Component.onCompleted: Qt.quitOnLastWindowClosed = false

    function showWindow() {
        root.show()
        root.raise()
        root.requestActivate()
    }

    function toggleWindow() {
        if (root.visible)
            root.hide()
        else
            showWindow()
    }

    Platform.SystemTrayIcon {
        id: tray
        visible: true
        icon.source: "qrc:/mic-wifi.svg"
        tooltip: "mic-wifi — " + ctrl.status_text

        onActivated: function (reason) {
            if (reason === Platform.SystemTrayIcon.Trigger || reason === Platform.SystemTrayIcon.DoubleClick)
                toggleWindow()
        }

        menu: Platform.Menu {
            Platform.MenuItem {
                text: root.visible ? "Masquer la fenêtre" : "Afficher la fenêtre"
                onTriggered: toggleWindow()
            }

            Platform.MenuSeparator {}

            Platform.MenuItem {
                text: "Micro (émission)"
                checkable: true
                checked: ctrl.emitter_running
                onTriggered: ctrl.toggle_emitter()
            }

            Platform.MenuItem {
                text: "Haut-parleur (réception)"
                checkable: true
                checked: ctrl.receiver_running
                onTriggered: ctrl.toggle_receiver()
            }

            Platform.MenuItem {
                text: "Couper la sirène"
                visible: ctrl.alarm_active
                enabled: ctrl.alarm_active
                onTriggered: ctrl.silence_local_alarm()
            }

            Platform.MenuSeparator {}

            Platform.MenuItem {
                text: "Quitter"
                onTriggered: Qt.quit()
            }
        }
    }

    // ------------------------------------------------------------------
    // Composants d'interface partagés
    // ------------------------------------------------------------------

    // Carte arrondie avec titre implicite : les enfants vont dans la colonne
    component Card: Rectangle {
        id: card
        property bool active: false
        property color accent: theme.accent
        property int padding: 18
        property int spacing: 14
        default property alias contentData: col.data

        radius: 14
        color: theme.card
        border.color: card.active ? card.accent : theme.border
        border.width: card.active ? 2 : 1
        implicitHeight: col.implicitHeight + card.padding * 2
        implicitWidth: col.implicitWidth + card.padding * 2

        Behavior on border.color { ColorAnimation { duration: 150 } }

        ColumnLayout {
            id: col
            anchors.fill: parent
            anchors.margins: card.padding
            spacing: card.spacing
        }
    }

    // Pastille d'état compacte
    component Chip: Rectangle {
        id: chip
        property string label: ""
        property color tone: theme.textMuted

        implicitWidth: chipLabel.implicitWidth + 18
        implicitHeight: 24
        radius: 12
        color: Qt.rgba(chip.tone.r, chip.tone.g, chip.tone.b, 0.16)
        border.color: Qt.rgba(chip.tone.r, chip.tone.g, chip.tone.b, 0.5)
        border.width: 1

        Label {
            id: chipLabel
            anchors.centerIn: parent
            text: chip.label
            color: chip.tone
            font.pixelSize: 11
            font.bold: true
            font.letterSpacing: 0.6
        }
    }

    // Bouton teinté par variante, avec états survol / pressé / désactivé
    component VButton: Button {
        id: control
        property string variant: "primary"
        property int fontSize: 13

        function tone(v) {
            switch (v) {
            case "primary": return [theme.accent, theme.accentDown, theme.accentHover]
            case "success": return [theme.positive, theme.positiveDown, theme.positiveHover]
            case "danger":  return [theme.negative, theme.negativeDown, theme.negativeHover]
            case "warning": return [theme.warning, theme.warningDown, theme.warningHover]
            case "ghost":   return [theme.ghost, theme.ghostDown, theme.ghostHover]
            default:        return [theme.card, theme.page, theme.border]
            }
        }

        implicitHeight: 42
        hoverEnabled: true
        focusPolicy: Qt.TabFocus
        leftPadding: 12
        rightPadding: 12

        background: Rectangle {
            readonly property var tones: control.tone(control.variant)
            readonly property bool ghost: control.variant === "ghost"

            radius: 9
            color: control.enabled
                   ? (control.down ? tones[1] : control.hovered ? tones[2] : tones[0])
                   : theme.card
            opacity: control.enabled ? 1.0 : 0.45
            border.width: control.activeFocus ? 2 : (ghost ? 1 : 0)
            border.color: control.activeFocus
                          ? theme.accentSoft
                          : ghost ? (control.hovered ? theme.textMuted : theme.border) : "transparent"

            Behavior on color { ColorAnimation { duration: 90 } }
        }

        contentItem: Label {
            text: control.text
            color: theme.on(control.tone(control.variant)[0])
            font.pixelSize: control.fontSize
            font.bold: true
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
        }
    }

    // Champ de saisie sombre, visuellement verrouillé quand désactivé
    component VField: TextField {
        id: field
        height: 38
        color: theme.textStrong
        placeholderTextColor: theme.textMuted
        selectionColor: theme.accent
        selectedTextColor: theme.onAccent
        font.pixelSize: 14
        leftPadding: 10
        rightPadding: 10
        opacity: field.enabled ? 1.0 : 0.55

        background: Rectangle {
            radius: 8
            color: theme.field
            border.color: field.activeFocus ? theme.accent : theme.border
            border.width: field.activeFocus ? 2 : 1

            Behavior on border.color { ColorAnimation { duration: 120 } }
        }
    }

    // Case à cocher alignée sur le thème sombre
    component VCheckBox: CheckBox {
        id: cb
        spacing: 10

        contentItem: Label {
            text: cb.text
            color: cb.enabled ? theme.text : theme.textMuted
            font.pixelSize: 13
            leftPadding: cb.indicator.width + cb.spacing
            verticalAlignment: Text.AlignVCenter
            wrapMode: Text.WordWrap
        }

        indicator: Rectangle {
            implicitWidth: 20
            implicitHeight: 20
            x: cb.leftPadding
            y: cb.topPadding + (cb.availableHeight - height) / 2
            radius: 5
            color: cb.checked ? theme.accent : theme.field
            border.color: cb.checked ? theme.accentSoft : theme.border
            border.width: 1

            Label {
                anchors.centerIn: parent
                text: "✓"
                visible: cb.checked
                color: theme.on(theme.accent)
                font.bold: true
                font.pixelSize: 13
            }
        }
    }

    // Curseur sombre
    component VSlider: Slider {
        id: s
        implicitHeight: 30
        hoverEnabled: true

        background: Rectangle {
            x: s.leftPadding
            y: s.topPadding + s.availableHeight / 2 - height / 2
            width: s.availableWidth
            height: 6
            radius: 3
            color: theme.field
            border.color: theme.border
            border.width: 1

            Rectangle {
                width: Math.max(0, s.visualPosition * parent.width)
                height: parent.height
                radius: 3
                color: theme.accent
            }
        }

        handle: Rectangle {
            x: s.leftPadding + s.visualPosition * (s.availableWidth - width)
            y: s.topPadding + s.availableHeight / 2 - height / 2
            width: 20
            height: 20
            radius: 10
            color: s.pressed ? theme.accent : theme.textStrong
            border.color: theme.accent
            border.width: 2
        }
    }

    // VU-mètre avec graduations et transition douce
    component LevelMeter: Rectangle {
        id: meter
        property real level: 0
        property color barColor: theme.positive

        readonly property real clamped: Math.max(0, Math.min(1, meter.level))

        height: 14
        radius: height / 2
        color: theme.field
        border.color: theme.border
        border.width: 1
        clip: true

        Rectangle {
            width: Math.round(meter.width * meter.clamped)
            height: meter.height
            radius: meter.radius
            color: meter.barColor

            Behavior on width { NumberAnimation { duration: 70; easing.type: Easing.OutQuad } }
            Behavior on color { ColorAnimation { duration: 120 } }
        }

        Row {
            anchors.fill: parent
            Repeater {
                model: 4
                Item {
                    required property int index
                    width: meter.width / 4
                    height: meter.height
                    Rectangle {
                        anchors.right: parent.right
                        width: 1
                        height: parent.height
                        color: theme.card
                        opacity: 0.7
                    }
                }
            }
        }
    }

    function micColor(level) {
        return level > 0.8 ? theme.negative : level > 0.5 ? theme.warning : theme.positive
    }

    function pingTone(ms) {
        if (ms < 0) return theme.textMuted
        if (ms < 80) return theme.positive
        if (ms < 200) return theme.warning
        return theme.negative
    }

    // Option interface mobile : manuelle ou automatique si l'écran est étroit (téléphone)
    property bool manualMobileMode: false
    readonly property bool isMobile: manualMobileMode || root.width < 620
    property int mobileTab: 0 // 0 = Micro Karaoké, 1 = Haut-parleur, 2 = Réseau

    function toggleInterfaceMode() {
        manualMobileMode = !manualMobileMode
        if (manualMobileMode && root.width >= 660) {
            root.width = 410
            root.height = 760
        } else if (!manualMobileMode && root.width < 640) {
            root.width = 900
            root.height = 660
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

        // ================================================================
        // EN-TÊTE
        // ================================================================
        Rectangle {
            Layout.fillWidth: true
            height: root.isMobile ? 62 : 74
            radius: 14
            color: theme.card
            border.color: theme.border
            border.width: 1

            RowLayout {
                anchors.fill: parent
                anchors.margins: root.isMobile ? 12 : 16
                spacing: 12

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 3

                    Label {
                        text: root.isMobile ? "Micro Karaoké" : "Micro Karaoké Sans Fil & Alarme"
                        font.pixelSize: root.isMobile ? 18 : 21
                        font.bold: true
                        color: theme.textStrong
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }

                    Label {
                        text: root.isMobile
                              ? ctrl.local_ip + " · UDP " + ctrl.udp_port
                              : "IP locale " + ctrl.local_ip + "   ·   UDP 16 kHz PCM mono"
                        font.pixelSize: 12
                        color: theme.textMuted
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }
                }

                RowLayout {
                    visible: !root.isMobile
                    spacing: 6
                    Chip {
                        label: "MIC ON"
                        tone: ctrl.emitter_running ? theme.accent : theme.textMuted
                    }
                    Chip {
                        label: "RX ON"
                        tone: ctrl.receiver_running ? theme.positive : theme.textMuted
                    }
                }

                RowLayout {
                    visible: !root.isMobile
                    spacing: 8
                    Label {
                        text: "Port UDP"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    VField {
                        id: desktopPortField
                        implicitWidth: 92
                        text: ctrl.udp_port.toString()
                        enabled: !ctrl.emitter_running && !ctrl.receiver_running
                        horizontalAlignment: TextInput.AlignHCenter
                        validator: IntValidator { bottom: 1024; top: 65535 }
                        onEditingFinished: {
                            const val = parseInt(text)
                            if (!isNaN(val) && val >= 1024 && val <= 65535) {
                                ctrl.udp_port = val
                                text = val.toString()
                            } else {
                                text = ctrl.udp_port.toString()
                            }
                        }
                    }
                }

                VButton {
                    variant: "ghost"
                    fontSize: 12
                    implicitHeight: 36
                    text: root.isMobile ? "Vue Bureau" : "Vue Mobile"
                    onClicked: root.toggleInterfaceMode()
                }
            }
        }

        // Bandeau d'alarme active (commun Bureau & Mobile)
        Rectangle {
            Layout.fillWidth: true
            visible: ctrl.alarm_active
            height: visible ? (root.isMobile ? 58 : 62) : 0
            radius: 12
            color: root.alarmFlash ? theme.negative : theme.negativeDown
            border.color: theme.negativeSoft
            border.width: 2

            RowLayout {
                anchors.fill: parent
                anchors.margins: 10
                spacing: 10

                Label {
                    text: root.isMobile ? "⚠  ALARME ACTIVE !" : "⚠  ALARME ACTIVE SUR LE RÉCEPTEUR !"
                    font.pixelSize: root.isMobile ? 15 : 17
                    font.bold: true
                    color: theme.on(theme.negative)
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                }

                VButton {
                    variant: "neutral"
                    implicitHeight: 36
                    implicitWidth: 96
                    text: "COUPER"
                    onClicked: ctrl.silence_local_alarm()
                }
            }
        }

        // ================================================================
        // VUE BUREAU (2 colonnes : Émetteur + Récepteur)
        // ================================================================
        RowLayout {
            visible: !root.isMobile
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 16

            // PANNEAU GAUCHE : ÉMETTEUR (MICRO KARAOKÉ)
            Card {
                Layout.fillWidth: true
                Layout.fillHeight: true
                active: ctrl.emitter_running
                accent: theme.accent

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Label {
                        text: "ÉMETTEUR"
                        font.pixelSize: 15
                        font.bold: true
                        font.letterSpacing: 1.2
                        color: theme.accent
                    }
                    Item { Layout.fillWidth: true }
                    Chip {
                        label: ctrl.emitter_running ? "EN DIRECT" : "ARRÊTÉ"
                        tone: ctrl.emitter_running ? theme.positive : theme.textMuted
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Label {
                        text: "Cible"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    VField {
                        id: desktopTargetIpField
                        Layout.fillWidth: true
                        text: ctrl.target_ip
                        enabled: !ctrl.emitter_running
                        placeholderText: "ex : 192.168.1.50"
                        onTextEdited: ctrl.target_ip = text
                    }
                    VButton {
                        variant: "ghost"
                        fontSize: 12
                        implicitHeight: 38
                        implicitWidth: 64
                        text: ctrl.ping_in_flight ? "…" : "Ping"
                        enabled: !ctrl.ping_in_flight
                        onClicked: ctrl.send_ping()
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    implicitHeight: 22
                    Label {
                        text: "Latence"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    Chip {
                        label: ctrl.ping_in_flight
                               ? "MESURE…"
                               : (ctrl.ping_ms >= 0 ? ctrl.ping_ms + " ms" : "INCONNUE")
                        tone: ctrl.ping_in_flight ? theme.accent : root.pingTone(ctrl.ping_ms)
                    }
                    Item { Layout.fillWidth: true }
                }

                VButton {
                    Layout.fillWidth: true
                    implicitHeight: 46
                    fontSize: 14
                    variant: ctrl.emitter_running ? "danger" : "primary"
                    text: ctrl.emitter_running ? "Arrêter le Micro" : "Démarrer le Micro"
                    onClicked: ctrl.toggle_emitter()
                }

                VCheckBox {
                    Layout.fillWidth: true
                    checked: ctrl.push_to_talk_mode
                    text: "Push-to-Talk (maintenir pour chanter · barre Espace)"
                    onToggled: ctrl.set_push_to_talk(checked)
                }

                VCheckBox {
                    Layout.fillWidth: true
                    checked: ctrl.feedback_suppressor
                    text: "Anti-larsen (coupe les sifflements de réaction)"
                    onToggled: ctrl.set_feedback_suppressor_enabled(checked)
                }

                // Bouton Push-to-Talk
                Rectangle {
                    id: deskPtt
                    Layout.fillWidth: true
                    implicitHeight: 78
                    radius: 12
                    opacity: ctrl.emitter_running ? 1.0 : 0.4
                    color: {
                        if (!ctrl.emitter_running) return theme.border
                        if (!ctrl.push_to_talk_mode || ctrl.ptt_pressed) return theme.positive
                        return theme.accent
                    }
                    border.color: (ctrl.emitter_running && (!ctrl.push_to_talk_mode || ctrl.ptt_pressed))
                                  ? theme.positiveSoft : theme.accentSoft
                    border.width: 2

                    Behavior on color { ColorAnimation { duration: 100 } }
                    Behavior on border.width { NumberAnimation { duration: 100 } }

                    ColumnLayout {
                        anchors.centerIn: parent
                        width: parent.width * 0.88
                        spacing: 3

                        Label {
                            Layout.fillWidth: true
                            horizontalAlignment: Text.AlignHCenter
                            text: {
                                if (!ctrl.emitter_running) return "DÉMARREZ LE MICRO CI-DESSUS"
                                if (!ctrl.push_to_talk_mode) return "MICRO OUVERT EN CONTINU"
                                return ctrl.ptt_pressed ? "VOUS CHANTEZ EN DIRECT…" : "MAINTENIR POUR CHANTER"
                            }
                            color: theme.on(deskPtt.color)
                            font.bold: true
                            font.pixelSize: 14
                            elide: Text.ElideRight
                        }

                        Label {
                            Layout.fillWidth: true
                            horizontalAlignment: Text.AlignHCenter
                            visible: ctrl.emitter_running && ctrl.push_to_talk_mode
                            text: ctrl.ptt_pressed ? "relâchez pour couper" : "ou appuyez sur Espace"
                            color: theme.text
                            font.pixelSize: 11
                            opacity: 0.85
                        }
                    }

                    MouseArea {
                        anchors.fill: parent
                        enabled: ctrl.emitter_running && ctrl.push_to_talk_mode
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onPressed: ctrl.set_ptt_pressed_state(true)
                        onReleased: ctrl.set_ptt_pressed_state(false)
                        onCanceled: ctrl.set_ptt_pressed_state(false)
                    }
                }

                // VU-mètre micro
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 5
                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Niveau micro"
                            color: theme.textMuted
                            font.pixelSize: 12
                        }
                        Item { Layout.fillWidth: true }
                        Label {
                            text: Math.round(Math.min(1, ctrl.mic_level) * 100) + " %"
                            color: theme.text
                            font.pixelSize: 11
                        }
                    }
                    LevelMeter {
                        Layout.fillWidth: true
                        level: ctrl.mic_level
                        barColor: root.micColor(ctrl.mic_level)
                    }
                }

                // Gain micro
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Label {
                        text: "Gain"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    VSlider {
                        Layout.fillWidth: true
                        from: 0.2
                        to: 3.0
                        stepSize: 0.1
                        value: ctrl.mic_gain
                        onMoved: ctrl.set_gain(value)
                    }
                    Label {
                        text: ctrl.mic_gain.toFixed(1) + "×"
                        color: theme.text
                        font.pixelSize: 12
                        horizontalAlignment: Text.AlignRight
                        Layout.preferredWidth: 34
                    }
                }

                // Choix du microphone
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Label {
                        text: "Micro"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    ComboBox {
                        id: deskMicCombo
                        Layout.fillWidth: true
                        model: ctrl.microphone_list.length > 0 ? ctrl.microphone_list.split("\n") : ["(aucun)"]
                        currentIndex: ctrl.microphone_index
                        onActivated: ctrl.set_microphone(currentIndex)
                    }
                    VButton {
                        implicitWidth: 70
                        implicitHeight: 32
                        fontSize: 11
                        text: "Rafraîchir"
                        onClicked: ctrl.refresh_microphones()
                    }
                }

                Item { Layout.fillHeight: true }

                // Bouton alarme distante
                VButton {
                    Layout.fillWidth: true
                    implicitHeight: 52
                    fontSize: 14
                    variant: ctrl.remote_alarm_sent ? "danger" : "warning"
                    text: ctrl.remote_alarm_sent
                          ? "COUPER L'ALARME DISTANTE"
                          : "DÉCLENCHER L'ALARME DISTANTE"
                    onClicked: ctrl.toggle_remote_alarm()
                }
            }

            // PANNEAU DROIT : RÉCEPTEUR (HAUT-PARLEUR & SIRÈNE)
            Card {
                Layout.fillWidth: true
                Layout.fillHeight: true
                active: ctrl.receiver_running
                accent: theme.positive

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Label {
                        text: "RÉCEPTEUR"
                        font.pixelSize: 15
                        font.bold: true
                        font.letterSpacing: 1.2
                        color: theme.positiveSoft
                    }
                    Item { Layout.fillWidth: true }
                    Chip {
                        label: ctrl.receiver_running ? "À L'ÉCOUTE" : "ARRÊTÉ"
                        tone: ctrl.receiver_running ? theme.positive : theme.textMuted
                    }
                }

                Label {
                    Layout.fillWidth: true
                    wrapMode: Text.WordWrap
                    color: theme.textMuted
                    font.pixelSize: 12
                    lineHeight: 1.25
                    text: "Écoute les paquets audio UDP sur le port " + ctrl.udp_port
                          + " et déclenche la sirène si un émetteur active l'alarme."
                }

                VButton {
                    Layout.fillWidth: true
                    implicitHeight: 46
                    fontSize: 14
                    variant: ctrl.receiver_running ? "danger" : "success"
                    text: ctrl.receiver_running ? "Arrêter l'Écoute" : "Démarrer l'Écoute"
                    onClicked: ctrl.toggle_receiver()
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 5
                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            text: "Niveau de sortie"
                            color: theme.textMuted
                            font.pixelSize: 12
                        }
                        Item { Layout.fillWidth: true }
                        Label {
                            text: Math.round(Math.min(1, ctrl.rx_level) * 100) + " %"
                            color: theme.text
                            font.pixelSize: 11
                        }
                    }
                    LevelMeter {
                        Layout.fillWidth: true
                        level: ctrl.rx_level
                        barColor: ctrl.alarm_active ? theme.negative : theme.accent
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Label {
                        text: "Sirène"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    VSlider {
                        Layout.fillWidth: true
                        from: 0.0
                        to: 1.0
                        stepSize: 0.05
                        value: ctrl.alarm_volume
                        onMoved: ctrl.set_siren_volume(value)
                    }
                    Label {
                        text: Math.round(ctrl.alarm_volume * 100) + " %"
                        color: theme.text
                        font.pixelSize: 12
                        horizontalAlignment: Text.AlignRight
                        Layout.preferredWidth: 38
                    }
                }

                // Réserve anti-gigue : plus elle est grande, moins il y a de
                // coupures sur un Wi-Fi instable, au prix de la latence.
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Label {
                        text: "Tampon"
                        color: theme.textMuted
                        font.pixelSize: 12
                    }
                    VSlider {
                        Layout.fillWidth: true
                        from: 5
                        to: 80
                        stepSize: 5
                        value: ctrl.receiver_prebuffer_ms
                        onMoved: ctrl.set_receiver_prebuffer(Math.round(value))
                    }
                    Label {
                        text: ctrl.receiver_prebuffer_ms + " ms"
                        color: theme.text
                        font.pixelSize: 12
                        horizontalAlignment: Text.AlignRight
                        Layout.preferredWidth: 46
                    }
                }

                VButton {
                    Layout.fillWidth: true
                    implicitHeight: 40
                    variant: ctrl.alarm_active ? "danger" : "neutral"
                    text: ctrl.alarm_active ? "Couper la sirène locale" : "Tester la sirène locale"
                    enabled: ctrl.receiver_running
                    onClicked: ctrl.test_local_siren()
                }

                Item { Layout.fillHeight: true }

                // Télémétrie
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: 82
                    radius: 10
                    color: theme.field
                    border.color: theme.border

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 6

                        RowLayout {
                            Layout.fillWidth: true
                            Label {
                                text: "TÉLÉMÉTRIE UDP"
                                color: theme.textMuted
                                font.bold: true
                                font.pixelSize: 11
                                font.letterSpacing: 0.8
                            }
                            Item { Layout.fillWidth: true }
                            Chip {
                                label: ctrl.ping_ms >= 0 ? "PING " + ctrl.ping_ms + " ms" : "PING —"
                                tone: root.pingTone(ctrl.ping_ms)
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            Label {
                                text: "TX " + ctrl.tx_packets + " paquets"
                                color: theme.text
                                font.pixelSize: 12
                            }
                            Item { Layout.fillWidth: true }
                            Label {
                                text: "RX " + ctrl.rx_packets + " paquets"
                                color: theme.text
                                font.pixelSize: 12
                            }
                        }
                    }
                }
            }
        }

        // ================================================================
        // VUE MOBILE / TÉLÉPHONE (interface tactile portrait à onglets)
        // ================================================================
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
                    model: ["Micro", "Enceinte", "Réseau"]
                    VButton {
                        required property int index
                        required property string modelData
                        Layout.fillWidth: true
                        implicitHeight: 46
                        fontSize: 13
                        variant: root.mobileTab === index ? "primary" : "ghost"
                        text: modelData
                        onClicked: root.mobileTab = index

                        // Pastille d'activité de l'onglet
                        Rectangle {
                            anchors.top: parent.top
                            anchors.right: parent.right
                            anchors.topMargin: 6
                            anchors.rightMargin: 8
                            width: 7
                            height: 7
                            radius: 3.5
                            visible: index === 0 ? ctrl.emitter_running
                                   : index === 1 ? ctrl.receiver_running
                                   : false
                            color: index === 0 ? theme.accent : theme.positive
                        }
                    }
                }
            }

            // Zone défilante : sur un téléphone le contenu dépasse souvent la
            // hauteur visible, donc chaque onglet défile indépendamment.
            Flickable {
                id: mobileFlick
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: width
                contentHeight: mobileStack.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                flickableDirection: Flickable.VerticalFlick

                ColumnLayout {
                    id: mobileStack
                    width: mobileFlick.width
                    spacing: 12

                    // ONGLET 0 : MICRO KARAOKÉ MOBILE
                    Card {
                        visible: root.mobileTab === 0
                        Layout.fillWidth: true
                        Layout.preferredHeight: Math.max(implicitHeight, mobileFlick.height)
                        padding: 16
                        spacing: 14
                        active: ctrl.emitter_running
                        accent: theme.accent

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            Label {
                                text: ctrl.target_ip + ":" + ctrl.udp_port
                                color: theme.textMuted
                                font.pixelSize: 13
                                elide: Text.ElideMiddle
                                Layout.fillWidth: true
                            }
                            Chip {
                                label: ctrl.ping_in_flight ? "…" : (ctrl.ping_ms >= 0 ? ctrl.ping_ms + " ms" : "—")
                                tone: root.pingTone(ctrl.ping_ms)
                            }
                            VButton {
                                variant: "ghost"
                                fontSize: 12
                                implicitHeight: 34
                                text: "Config"
                                onClicked: root.mobileTab = 2
                            }
                        }

                        // Activation micro + mode continu / PTT
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10

                            VButton {
                                Layout.fillWidth: true
                                implicitHeight: 50
                                fontSize: 14
                                variant: ctrl.emitter_running ? "danger" : "primary"
                                text: ctrl.emitter_running ? "Couper Micro" : "Activer Micro"
                                onClicked: ctrl.toggle_emitter()
                            }

                            VButton {
                                Layout.fillWidth: true
                                implicitHeight: 50
                                fontSize: 12
                                variant: ctrl.push_to_talk_mode ? "primary" : "success"
                                text: ctrl.push_to_talk_mode ? "Push-to-Talk" : "Continu"
                                onClicked: ctrl.set_push_to_talk(!ctrl.push_to_talk_mode)
                            }
                        }

                        VCheckBox {
                            Layout.fillWidth: true
                            checked: ctrl.feedback_suppressor
                            text: "Anti-larsen"
                            onToggled: ctrl.set_feedback_suppressor_enabled(checked)
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            ComboBox {
                                Layout.fillWidth: true
                                model: ctrl.microphone_list.length > 0 ? ctrl.microphone_list.split("\n") : ["(aucun)"]
                                currentIndex: ctrl.microphone_index
                                onActivated: ctrl.set_microphone(currentIndex)
                            }
                            VButton {
                                implicitWidth: 64
                                implicitHeight: 32
                                fontSize: 10
                                text: "Rafraîchir"
                                onClicked: ctrl.refresh_microphones()
                            }
                        }

                        // Grand bouton tactile central de micro Karaoké
                        Item {
                            Layout.fillWidth: true
                            implicitHeight: 210
                            Layout.minimumHeight: 150

                            Rectangle {
                                id: micPad
                                anchors.centerIn: parent
                                width: Math.min(parent.width, parent.height) * 0.9
                                height: width
                                radius: width / 2
                                opacity: ctrl.emitter_running ? 1.0 : 0.4
                                color: {
                                    if (!ctrl.emitter_running) return theme.border
                                    if (!ctrl.push_to_talk_mode || ctrl.ptt_pressed) return theme.positive
                                    return theme.accent
                                }
                                border.color: (ctrl.emitter_running && (!ctrl.push_to_talk_mode || ctrl.ptt_pressed))
                                              ? theme.positiveSoft : theme.accentSoft
                                border.width: 4 + Math.min(1, ctrl.mic_level) * 10

                                Behavior on color { ColorAnimation { duration: 100 } }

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
                                            return ctrl.ptt_pressed ? "EN ÉMISSION…" : "MAINTENIR POUR CHANTER"
                                        }
                                        color: theme.on(micPad.color)
                                        font.bold: true
                                        font.pixelSize: 17
                                    }

                                    Label {
                                        Layout.fillWidth: true
                                        horizontalAlignment: Text.AlignHCenter
                                        text: ctrl.emitter_running
                                              ? (ctrl.push_to_talk_mode ? "Appuyez et maintenez" : "Micro ouvert en continu")
                                              : "Appuyez sur Activer Micro"
                                        color: theme.text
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
                        LevelMeter {
                            Layout.fillWidth: true
                            height: 18
                            level: ctrl.mic_level
                            barColor: root.micColor(ctrl.mic_level)
                        }

                        // Gain micro tactile
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10
                            Label {
                                text: "Gain"
                                color: theme.textMuted
                                font.pixelSize: 13
                            }
                            VSlider {
                                Layout.fillWidth: true
                                from: 0.2
                                to: 3.0
                                stepSize: 0.1
                                value: ctrl.mic_gain
                                onMoved: ctrl.set_gain(value)
                            }
                            Label {
                                text: ctrl.mic_gain.toFixed(1) + "×"
                                color: theme.text
                                font.pixelSize: 13
                                horizontalAlignment: Text.AlignRight
                                Layout.preferredWidth: 36
                            }
                        }

                        // Gros bouton Alarme / Sirène
                        VButton {
                            Layout.fillWidth: true
                            implicitHeight: 54
                            fontSize: 14
                            variant: ctrl.remote_alarm_sent ? "danger" : "warning"
                            text: ctrl.remote_alarm_sent
                                  ? "COUPER L'ALARME DISTANTE"
                                  : "SIRÈNE / ALARME DISTANTE"
                            onClicked: ctrl.toggle_remote_alarm()
                        }
                    }

                    // ONGLET 1 : RÉCEPTEUR / HAUT-PARLEUR MOBILE
                    Card {
                        visible: root.mobileTab === 1
                        Layout.fillWidth: true
                        Layout.preferredHeight: Math.max(implicitHeight, mobileFlick.height)
                        padding: 16
                        spacing: 16
                        active: ctrl.receiver_running
                        accent: theme.positive

                        Label {
                            text: "Récepteur audio & sirène"
                            font.pixelSize: 17
                            font.bold: true
                            color: theme.positiveSoft
                        }

                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.WordWrap
                            color: theme.textMuted
                            font.pixelSize: 13
                            lineHeight: 1.25
                            text: "Activez ce mode si cet appareil sert d'enceinte / récepteur sur le port UDP "
                                  + ctrl.udp_port + "."
                        }

                        VButton {
                            Layout.fillWidth: true
                            implicitHeight: 54
                            fontSize: 15
                            variant: ctrl.receiver_running ? "danger" : "success"
                            text: ctrl.receiver_running ? "Arrêter l'Écoute" : "Démarrer l'Écoute"
                            onClicked: ctrl.toggle_receiver()
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            RowLayout {
                                Layout.fillWidth: true
                                Label {
                                    text: "Niveau de sortie"
                                    color: theme.textMuted
                                    font.pixelSize: 13
                                }
                                Item { Layout.fillWidth: true }
                                Label {
                                    text: Math.round(Math.min(1, ctrl.rx_level) * 100) + " %"
                                    color: theme.text
                                    font.pixelSize: 12
                                }
                            }
                            LevelMeter {
                                Layout.fillWidth: true
                                height: 18
                                level: ctrl.rx_level
                                barColor: ctrl.alarm_active ? theme.negative : theme.accent
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10
                            Label {
                                text: "Sirène"
                                color: theme.textMuted
                                font.pixelSize: 13
                            }
                            VSlider {
                                Layout.fillWidth: true
                                from: 0.0
                                to: 1.0
                                stepSize: 0.05
                                value: ctrl.alarm_volume
                                onMoved: ctrl.set_siren_volume(value)
                            }
                            Label {
                                text: Math.round(ctrl.alarm_volume * 100) + " %"
                                color: theme.text
                                font.pixelSize: 13
                                horizontalAlignment: Text.AlignRight
                                Layout.preferredWidth: 40
                            }
                        }

                        // Réserve anti-gigue réglable (5 à 80 ms).
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10
                            Label {
                                text: "Tampon"
                                color: theme.textMuted
                                font.pixelSize: 13
                            }
                            VSlider {
                                Layout.fillWidth: true
                                from: 5
                                to: 80
                                stepSize: 5
                                value: ctrl.receiver_prebuffer_ms
                                onMoved: ctrl.set_receiver_prebuffer(Math.round(value))
                            }
                            Label {
                                text: ctrl.receiver_prebuffer_ms + " ms"
                                color: theme.text
                                font.pixelSize: 13
                                horizontalAlignment: Text.AlignRight
                                Layout.preferredWidth: 50
                            }
                        }

                        VButton {
                            Layout.fillWidth: true
                            implicitHeight: 48
                            variant: ctrl.alarm_active ? "danger" : "neutral"
                            text: ctrl.alarm_active ? "Couper la sirène locale" : "Tester la sirène locale"
                            enabled: ctrl.receiver_running
                            onClicked: ctrl.test_local_siren()
                        }
                    }

                    // ONGLET 2 : RÉSEAU & RÉGLAGES MOBILE
                    Card {
                        visible: root.mobileTab === 2
                        Layout.fillWidth: true
                        Layout.preferredHeight: Math.max(implicitHeight, mobileFlick.height)
                        padding: 16
                        spacing: 14

                        Label {
                            text: "Connexion réseau Wi-Fi / UDP"
                            font.pixelSize: 17
                            font.bold: true
                            color: theme.textStrong
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            height: 52
                            radius: 10
                            color: theme.field
                            border.color: theme.border

                            RowLayout {
                                anchors.fill: parent
                                anchors.margins: 12
                                Label {
                                    text: "Mon IP locale"
                                    color: theme.textMuted
                                    font.pixelSize: 13
                                }
                                Item { Layout.fillWidth: true }
                                Label {
                                    text: ctrl.local_ip
                                    color: theme.accent
                                    font.bold: true
                                    font.pixelSize: 14
                                }
                            }
                        }

                        Label {
                            text: "Adresse IP du récepteur (PC / enceinte)"
                            color: theme.textMuted
                            font.pixelSize: 13
                        }

                        VField {
                            id: mobileTargetIpField
                            Layout.fillWidth: true
                            height: 46
                            font.pixelSize: 15
                            text: ctrl.target_ip
                            enabled: !ctrl.emitter_running
                            placeholderText: "ex : 192.168.1.50"
                            onTextEdited: ctrl.target_ip = text
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10
                            Label {
                                text: "Port UDP"
                                color: theme.textMuted
                                font.pixelSize: 13
                            }
                            VField {
                                id: mobilePortField
                                Layout.fillWidth: true
                                height: 46
                                font.pixelSize: 15
                                text: ctrl.udp_port.toString()
                                enabled: !ctrl.emitter_running && !ctrl.receiver_running
                                horizontalAlignment: TextInput.AlignHCenter
                                validator: IntValidator { bottom: 1024; top: 65535 }
                                onEditingFinished: {
                                    const val = parseInt(text)
                                    if (!isNaN(val) && val >= 1024 && val <= 65535) {
                                        ctrl.udp_port = val
                                        text = val.toString()
                                    } else {
                                        text = ctrl.udp_port.toString()
                                    }
                                }
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            VButton {
                                Layout.fillWidth: true
                                implicitHeight: 46
                                fontSize: 13
                                variant: "ghost"
                                text: ctrl.ping_in_flight ? "Test en cours…" : "Tester la connexion"
                                enabled: !ctrl.ping_in_flight
                                onClicked: ctrl.send_ping()
                            }
                            Chip {
                                implicitHeight: 30
                                label: ctrl.ping_in_flight
                                       ? "…"
                                       : (ctrl.ping_ms >= 0 ? ctrl.ping_ms + " ms" : "—")
                                tone: root.pingTone(ctrl.ping_ms)
                            }
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            implicitHeight: 74
                            radius: 10
                            color: theme.field
                            border.color: theme.border

                            ColumnLayout {
                                anchors.fill: parent
                                anchors.margins: 12
                                spacing: 6
                                Label {
                                    text: "TÉLÉMÉTRIE UDP"
                                    color: theme.textMuted
                                    font.bold: true
                                    font.pixelSize: 11
                                    font.letterSpacing: 0.8
                                }
                                RowLayout {
                                    Layout.fillWidth: true
                                    Label {
                                        text: "TX " + ctrl.tx_packets
                                        color: theme.text
                                        font.pixelSize: 13
                                    }
                                    Item { Layout.fillWidth: true }
                                    Label {
                                        text: "RX " + ctrl.rx_packets
                                        color: theme.text
                                        font.pixelSize: 13
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // ================================================================
        // BARRE DE STATUT
        // ================================================================
        Rectangle {
            Layout.fillWidth: true
            height: 38
            radius: 10
            color: theme.card
            border.color: theme.border
            border.width: 1

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 10
                spacing: 8

                Rectangle {
                    width: 8
                    height: 8
                    radius: 4
                    color: ctrl.emitter_running ? theme.accent
                         : ctrl.receiver_running ? theme.positive
                         : theme.textMuted

                    Behavior on color { ColorAnimation { duration: 150 } }
                }

                Label {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    text: ctrl.status_text
                    color: theme.text
                    font.pixelSize: 12
                }

                Label {
                    visible: root.width >= 520
                    text: "TX " + ctrl.tx_packets + " · RX " + ctrl.rx_packets
                    color: theme.textMuted
                    font.pixelSize: 11
                }
            }
        }
    }
}
