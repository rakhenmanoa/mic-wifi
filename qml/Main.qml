import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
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

        // Boutons secondaires : fond de champ, contour visible sur la carte.
        readonly property color ghost: field
        readonly property color ghostHover: card
        readonly property color ghostDown: page

        // Noir ou blanc, selon ce qui se lit le mieux sur un aplat donné.
        function on(color) {
            return (0.299 * color.r + 0.587 * color.g + 0.114 * color.b) > 0.55 ? "#1c1c1c" : "#ffffff"
        }
    }

    // @tray-begin
    // ------------------------------------------------------------------
    // Zone de notification : icône de barre d'état avec un menu d'accès
    // rapide au micro, au haut-parleur et à la sirène, fenêtre masquée.
    // ------------------------------------------------------------------
    // Fermer la fenêtre la masque tant qu'une zone de notification permet de
    // la rouvrir. Sans elle (téléphone, GNOME…), la fermer quitte vraiment :
    // sinon l'application resterait active, introuvable et sans moyen d'arrêt.
    readonly property bool trayAvailable: trayLoader.item ? trayLoader.item.available : false
    onTrayAvailableChanged: root.updateQuitOnClose()

    function updateQuitOnClose() {
        Qt.quitOnLastWindowClosed = !root.trayAvailable
    }

    Component.onCompleted: {
        root.updateQuitOnClose()
        Qt.callLater(function () {
            if (ctrl.auto_start_receiver)
                ctrl.toggle_receiver()
            if (ctrl.auto_start_emitter)
                ctrl.toggle_emitter()
        })
    }

    // Android n'a pas de barre d'état système : le composant Tray (qui importe
    // Qt.labs.platform) n'est chargé que sur les plateformes de bureau.
    Loader {
        id: trayLoader
        active: Qt.platform.os !== "android"
        source: "Tray.qml"
        onLoaded: {
            item.statusText = Qt.binding(function () { return ctrl.status_text })
            item.emitterRunning = Qt.binding(function () { return ctrl.emitter_running })
            item.receiverRunning = Qt.binding(function () { return ctrl.receiver_running })
            item.alarmActive = Qt.binding(function () { return ctrl.alarm_active })
            item.windowVisible = Qt.binding(function () { return root.visible })
            item.toggleWindowRequested.connect(root.toggleWindow)
            item.toggleEmitterRequested.connect(ctrl.toggle_emitter)
            item.toggleReceiverRequested.connect(ctrl.toggle_receiver)
            item.silenceAlarmRequested.connect(ctrl.silence_local_alarm)
            item.quitRequested.connect(Qt.quit)
            root.updateQuitOnClose()
        }
    }
    // @tray-end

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

    // ------------------------------------------------------------------
    // Utilitaires
    // ------------------------------------------------------------------
    function isValidIPv4(value) {
        return /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/.test(value.trim())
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

    // Rend le clavier au raccourci Espace (Push-to-Talk) après une saisie.
    function focusKeys() {
        keyCatcher.forceActiveFocus()
    }

    // Option interface mobile : manuelle ou automatique si l'écran est étroit (téléphone)
    property bool manualMobileMode: false
    readonly property bool isMobile: Qt.platform.os === "android" || manualMobileMode || root.width < 620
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
    Timer {
        interval: 1000
        running: true
        repeat: true
        onTriggered: ctrl.refresh_discovered_peers()
    }

    // Raccourci barre Espace pour Push-to-Talk
    Item {
        id: keyCatcher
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

    // ------------------------------------------------------------------
    // Composants d'interface partagés
    // ------------------------------------------------------------------

    // Carte arrondie : les enfants vont dans la colonne
    component Card: Rectangle {
        id: card
        property bool active: false
        property color accent: theme.accent
        property int padding: 16
        property int spacing: 12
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

    // Bouton teinté par variante, avec états survol / pressé / désactivé.
    // « ghost » et « neutral » sont des boutons secondaires à contour visible.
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
            default:        return [theme.ghost, theme.ghostDown, theme.ghostHover]
            }
        }

        implicitHeight: 42
        hoverEnabled: true
        focusPolicy: Qt.TabFocus
        leftPadding: 12
        rightPadding: 12

        background: Rectangle {
            readonly property var tones: control.tone(control.variant)
            readonly property bool outlined: control.variant === "ghost" || control.variant === "neutral"

            radius: 9
            // Désactivé : la teinte reste reconnaissable, seulement atténuée.
            color: control.enabled
                   ? (control.down ? tones[1] : control.hovered ? tones[2] : tones[0])
                   : tones[0]
            opacity: control.enabled ? 1.0 : 0.4
            border.width: control.activeFocus ? 2 : (outlined ? 1 : 0)
            border.color: control.activeFocus
                          ? theme.accentSoft
                          : outlined ? (control.hovered ? theme.textMuted : theme.border) : "transparent"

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

    // Champ de saisie ; `invalid` colore le contour en rouge
    component VField: TextField {
        id: field
        property bool invalid: false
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
            border.color: field.invalid ? theme.negative
                          : field.activeFocus ? theme.accent : theme.border
            border.width: (field.invalid || field.activeFocus) ? 2 : 1

            Behavior on border.color { ColorAnimation { duration: 120 } }
        }
    }

    // Adresse IPv4 du récepteur, validée en direct
    component TargetField: VField {
        readonly property bool valid: root.isValidIPv4(text)
        text: ctrl.target_ip
        enabled: !ctrl.emitter_running
        invalid: enabled && text.length > 0 && !valid
        placeholderText: "ex : 192.168.1.50"
        inputMethodHints: Qt.ImhPreferNumbers | Qt.ImhNoPredictiveText
        onTextEdited: ctrl.target_ip = text
        onAccepted: root.focusKeys()
    }

    // Port UDP : modifiable seulement quand rien ne tourne
    component PortField: VField {
        horizontalAlignment: TextInput.AlignHCenter
        inputMethodHints: Qt.ImhDigitsOnly
        text: ctrl.udp_port.toString()
        enabled: !ctrl.emitter_running && !ctrl.receiver_running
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
        onAccepted: root.focusKeys()
    }

    component DebugPortField: VField {
        horizontalAlignment: TextInput.AlignHCenter
        inputMethodHints: Qt.ImhDigitsOnly
        text: ctrl.debug_udp_port.toString()
        enabled: !ctrl.emitter_running && !ctrl.receiver_running
        validator: IntValidator { bottom: 1024; top: 65535 }
        onEditingFinished: {
            const val = parseInt(text)
            if (!isNaN(val) && val >= 1024 && val <= 65535) {
                ctrl.debug_udp_port = val
                text = val.toString()
            } else {
                text = ctrl.debug_udp_port.toString()
            }
        }
        onAccepted: root.focusKeys()
    }

    // Case à cocher alignée sur le thème
    component VCheckBox: CheckBox {
        id: cb
        spacing: 10
        hoverEnabled: true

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
            border.color: cb.activeFocus ? theme.accentSoft
                          : cb.checked ? theme.accentSoft : theme.border
            border.width: cb.activeFocus ? 2 : 1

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

    // Liste déroulante aux couleurs du thème (le style par défaut est blanc)
    component VCombo: ComboBox {
        id: combo
        implicitHeight: 38
        hoverEnabled: true
        font.pixelSize: 13

        delegate: ItemDelegate {
            id: option
            required property var modelData
            required property int index
            width: combo.width
            height: 36
            highlighted: combo.highlightedIndex === index
            contentItem: Label {
                text: option.modelData
                color: option.highlighted ? theme.onAccent : theme.text
                font.pixelSize: 13
                elide: Text.ElideRight
                verticalAlignment: Text.AlignVCenter
            }
            background: Rectangle {
                color: option.highlighted ? theme.accent : "transparent"
            }
        }

        indicator: Label {
            x: combo.width - width - 12
            y: (combo.height - height) / 2
            text: "▾"
            color: theme.textMuted
            font.pixelSize: 14
        }

        contentItem: Label {
            leftPadding: 10
            rightPadding: 34
            text: combo.displayText
            color: combo.enabled ? theme.textStrong : theme.textMuted
            font: combo.font
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }

        background: Rectangle {
            radius: 8
            color: theme.field
            border.color: combo.activeFocus || combo.popup.visible ? theme.accent : theme.border
            border.width: combo.activeFocus || combo.popup.visible ? 2 : 1
        }

        popup: Popup {
            y: combo.height + 2
            width: combo.width
            implicitHeight: Math.min(contentItem.implicitHeight, 220) + 2
            padding: 1

            contentItem: ListView {
                clip: true
                implicitHeight: contentHeight
                model: combo.popup.visible ? combo.delegateModel : null
                currentIndex: combo.highlightedIndex
                ScrollIndicator.vertical: ScrollIndicator {}
            }

            background: Rectangle {
                radius: 8
                color: theme.card
                border.color: theme.border
            }
        }
    }

    component DiscoveredPeerPicker: VCombo {
        model: {
            var peers = ctrl.discovered_peers.split("\n").filter(function (entry) {
                return entry.length > 0
            })
            return peers.length > 0
                ? peers.map(function (entry) {
                    var fields = entry.split("|")
                    return fields[0] + ":" + fields[1] + " — " + fields[2]
                })
                : ["Recherche d'appareils sur le réseau…"]
        }
        enabled: ctrl.discovered_peers.length > 0
        onActivated: (index) => ctrl.select_discovered_peer(index)
    }

    // Curseur aux couleurs du thème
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
            border.color: s.activeFocus ? theme.accentSoft : theme.accent
            border.width: 2
        }
    }

    // Ligne « étiquette · curseur · valeur »
    component SliderRow: RowLayout {
        id: sr
        property string label: ""
        property string valueText: ""
        property real from: 0
        property real to: 1
        property real stepSize: 0.1
        property real value: 0
        property int labelWidth: 52
        property int valueWidth: 46
        property int fontSize: 12
        signal moved(real newValue)

        Layout.fillWidth: true
        spacing: 10

        Label {
            text: sr.label
            color: theme.textMuted
            font.pixelSize: sr.fontSize
            Layout.preferredWidth: sr.labelWidth
        }
        VSlider {
            Layout.fillWidth: true
            from: sr.from
            to: sr.to
            stepSize: sr.stepSize
            value: sr.value
            onMoved: sr.moved(value)
        }
        Label {
            text: sr.valueText
            color: theme.text
            font.pixelSize: sr.fontSize
            horizontalAlignment: Text.AlignRight
            Layout.preferredWidth: sr.valueWidth
        }
    }

    // VU-mètre avec graduations et transition douce
    component LevelMeter: Rectangle {
        id: meter
        property real level: 0
        property color barColor: theme.positive

        readonly property real clamped: Math.max(0, Math.min(1, meter.level))

        implicitHeight: 14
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

    // Niveau : intitulé, pourcentage et jauge sur une seule bande
    component MeterRow: ColumnLayout {
        id: mr
        property string label: ""
        property real level: 0
        property color barColor: theme.positive
        property bool touch: false

        Layout.fillWidth: true
        spacing: 5

        RowLayout {
            Layout.fillWidth: true
            Label {
                text: mr.label
                color: theme.textMuted
                font.pixelSize: mr.touch ? 13 : 12
            }
            Item { Layout.fillWidth: true }
            Label {
                text: Math.round(Math.min(1, mr.level) * 100) + " %"
                color: theme.text
                font.pixelSize: mr.touch ? 12 : 11
            }
        }

        LevelMeter {
            Layout.fillWidth: true
            implicitHeight: mr.touch ? 18 : 14
            level: mr.level
            barColor: mr.barColor
        }
    }

    // Grand bouton Push-to-Talk : rectangle (bureau) ou disque tactile (mobile)
    component PttPad: Item {
        id: pad
        property bool round: false

        readonly property bool open: ctrl.emitter_running && (!ctrl.push_to_talk_mode || ctrl.ptt_pressed)
        readonly property color fill: !ctrl.emitter_running ? theme.border
                                      : open ? theme.positive : theme.accent

        Layout.fillWidth: true
        implicitHeight: round ? 210 : 74
        Layout.minimumHeight: round ? 150 : 74

        Rectangle {
            id: surface
            anchors.centerIn: parent
            width: pad.round ? Math.min(pad.width, pad.height) * 0.9 : pad.width
            height: pad.round ? width : pad.height
            radius: pad.round ? width / 2 : 12
            opacity: ctrl.emitter_running ? 1.0 : 0.4
            color: pad.fill
            border.color: pad.open ? theme.positiveSoft : theme.accentSoft
            border.width: pad.round ? 4 + Math.min(1, ctrl.mic_level) * 10 : 2

            Behavior on color { ColorAnimation { duration: 100 } }

            ColumnLayout {
                anchors.centerIn: parent
                width: parent.width * (pad.round ? 0.78 : 0.88)
                spacing: pad.round ? 6 : 3

                Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                    text: {
                        if (!ctrl.emitter_running) return pad.round ? "MICRO ARRÊTÉ" : "DÉMARREZ LE MICRO"
                        if (!ctrl.push_to_talk_mode) return pad.round ? "CHANT EN DIRECT" : "MICRO OUVERT EN CONTINU"
                        return ctrl.ptt_pressed ? "EN ÉMISSION…" : "MAINTENIR POUR CHANTER"
                    }
                    color: theme.on(pad.fill)
                    font.bold: true
                    font.pixelSize: pad.round ? 17 : 14
                    elide: pad.round ? Text.ElideNone : Text.ElideRight
                }

                Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    visible: pad.round || (ctrl.emitter_running && ctrl.push_to_talk_mode)
                    text: {
                        if (!ctrl.emitter_running) return "Appuyez sur Activer Micro"
                        if (!ctrl.push_to_talk_mode) return "Micro ouvert en continu"
                        if (pad.round) return "Appuyez et maintenez"
                        return ctrl.ptt_pressed ? "relâchez pour couper" : "ou appuyez sur Espace"
                    }
                    color: theme.on(pad.fill)
                    font.pixelSize: pad.round ? 12 : 11
                    opacity: 0.85
                }
            }

            MouseArea {
                anchors.fill: parent
                enabled: ctrl.emitter_running && ctrl.push_to_talk_mode
                cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                // Sur téléphone la zone défilante voisine ne doit pas voler le
                // doigt : sinon un léger glissement coupait la voix en pleine phrase.
                preventStealing: true
                onPressed: ctrl.set_ptt_pressed_state(true)
                onReleased: ctrl.set_ptt_pressed_state(false)
                onCanceled: ctrl.set_ptt_pressed_state(false)
            }
        }
    }

    // Compteurs de paquets
    component Telemetry: Rectangle {
        id: tele
        property bool touch: false
        property bool showPing: true

        Layout.fillWidth: true
        implicitHeight: showPing ? 78 : 70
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
                    visible: tele.showPing
                    label: ctrl.ping_ms >= 0 ? "PING " + ctrl.ping_ms + " ms" : "PING —"
                    tone: root.pingTone(ctrl.ping_ms)
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Label {
                    text: "TX " + ctrl.tx_packets + " paquets"
                    color: theme.text
                    font.pixelSize: tele.touch ? 13 : 12
                }
                Item { Layout.fillWidth: true }
                Label {
                    text: "RX " + ctrl.rx_packets + " paquets"
                    color: theme.text
                    font.pixelSize: tele.touch ? 13 : 12
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Panneaux : un seul code pour le bureau et le mobile (`touch`)
    // ------------------------------------------------------------------

    // ÉMETTEUR (MICRO KARAOKÉ)
    component EmitterPanel: ColumnLayout {
        id: tx
        property bool touch: false

        Layout.fillWidth: true
        spacing: touch ? 14 : 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            visible: !tx.touch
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
            visible: !tx.touch
            Label {
                text: "Debug UDP"
                color: theme.textMuted
                font.pixelSize: 12
            }
            DebugPortField {
                Layout.preferredWidth: 82
                height: 36
                font.pixelSize: 13
            }
            VButton {
                variant: "ghost"
                fontSize: 11
                implicitHeight: 36
                text: ctrl.debug_ping_in_flight ? "…" : "Tester"
                enabled: !ctrl.debug_ping_in_flight
                onClicked: ctrl.send_debug_ping()
            }
            Chip {
                label: ctrl.debug_ping_in_flight
                       ? "…"
                       : (ctrl.debug_ping_ms >= 0 ? ctrl.debug_ping_ms + " ms" : "—")
                tone: root.pingTone(ctrl.debug_ping_ms)
            }
        }

        // Bureau : adresse du récepteur et test de latence sur une seule ligne
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            visible: !tx.touch
            Label {
                text: "Cible"
                color: theme.textMuted
                font.pixelSize: 12
            }
            TargetField {
                Layout.fillWidth: true
            }
            VButton {
                variant: "ghost"
                fontSize: 12
                implicitHeight: 38
                implicitWidth: 60
                text: ctrl.ping_in_flight ? "…" : "Ping"
                enabled: !ctrl.ping_in_flight
                onClicked: ctrl.send_ping()
            }
            Chip {
                label: ctrl.ping_in_flight
                       ? "…"
                       : (ctrl.ping_ms >= 0 ? ctrl.ping_ms + " ms" : "— ms")
                tone: ctrl.ping_in_flight ? theme.accent : root.pingTone(ctrl.ping_ms)
            }
        }

        DiscoveredPeerPicker {
            visible: !tx.touch
            Layout.fillWidth: true
        }

        Label {
            Layout.fillWidth: true
            visible: !tx.touch && !ctrl.emitter_running && ctrl.target_ip.length > 0 && !root.isValidIPv4(ctrl.target_ip)
            text: "Adresse IPv4 attendue, par exemple 192.168.1.50"
            color: theme.negative
            font.pixelSize: 11
        }

        // Mobile : rappel de la cible (la saisie se fait dans l'onglet Réseau)
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            visible: tx.touch
            Label {
                readonly property bool bad: !root.isValidIPv4(ctrl.target_ip)
                text: bad ? "IP cible invalide — onglet Réseau" : ctrl.target_ip + ":" + ctrl.udp_port
                color: bad ? theme.negative : theme.textMuted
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
                text: "Réseau"
                onClicked: root.mobileTab = 2
            }
        }

        // Choix du microphone
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Label {
                visible: !tx.touch
                text: "Micro"
                color: theme.textMuted
                font.pixelSize: 12
            }
            VCombo {
                Layout.fillWidth: true
                implicitHeight: tx.touch ? 44 : 38
                model: ctrl.microphone_list.length > 0 ? ctrl.microphone_list.split("\n") : ["(aucun micro)"]
                currentIndex: ctrl.microphone_index
                onActivated: ctrl.set_microphone(currentIndex)
            }
            VButton {
                variant: "ghost"
                implicitWidth: tx.touch ? 44 : 38
                implicitHeight: tx.touch ? 44 : 38
                leftPadding: 0
                rightPadding: 0
                fontSize: 16
                text: "↻"
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: "Rafraîchir la liste des microphones"
                onClicked: ctrl.refresh_microphones()
            }
        }

        // Démarrage / arrêt, et mode continu ↔ Push-to-Talk sur mobile
        RowLayout {
            Layout.fillWidth: true
            spacing: 10

            VButton {
                Layout.fillWidth: true
                implicitHeight: tx.touch ? 50 : 46
                fontSize: 14
                variant: ctrl.emitter_running ? "danger" : "primary"
                text: tx.touch
                      ? (ctrl.emitter_running ? "Couper Micro" : "Activer Micro")
                      : (ctrl.emitter_running ? "Arrêter le Micro" : "Démarrer le Micro")
                enabled: ctrl.emitter_running || root.isValidIPv4(ctrl.target_ip)
                onClicked: ctrl.toggle_emitter()
            }

            VButton {
                visible: tx.touch
                Layout.fillWidth: true
                implicitHeight: 50
                fontSize: 12
                variant: ctrl.push_to_talk_mode ? "primary" : "success"
                text: ctrl.push_to_talk_mode ? "Push-to-Talk" : "Continu"
                onClicked: ctrl.set_push_to_talk(!ctrl.push_to_talk_mode)
            }
        }

        // Options : côte à côte sur bureau
        Flow {
            Layout.fillWidth: true
            spacing: 18
            visible: !tx.touch

            VCheckBox {
                checked: ctrl.push_to_talk_mode
                text: "Push-to-Talk (Espace)"
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: "Maintenir le bouton ou la barre Espace pour parler"
                onToggled: ctrl.set_push_to_talk(checked)
            }
            VCheckBox {
                checked: ctrl.feedback_suppressor
                text: "Anti-larsen"
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: "Coupe les sifflements de réaction entre micro et haut-parleur"
                onToggled: ctrl.set_feedback_suppressor_enabled(checked)
            }
            VCheckBox {
                checked: ctrl.opus_48khz
                enabled: !ctrl.emitter_running
                text: "Opus 48 kHz"
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: "Encode des trames Opus à 48 kHz; utilisez aussi cette version sur le récepteur."
                onToggled: ctrl.set_opus_48khz_enabled(checked)
            }
            VCheckBox {
                checked: ctrl.threaded_encoder
                enabled: !ctrl.emitter_running
                text: "Encodage multithread"
                ToolTip.visible: hovered
                ToolTip.delay: 400
                ToolTip.text: "Encode Opus et envoie les paquets sur un thread dédié; redémarrez le micro pour appliquer."
                onToggled: ctrl.set_threaded_encoder_enabled(checked)
            }
        }

        VCheckBox {
            visible: tx.touch
            Layout.fillWidth: true
            checked: ctrl.opus_48khz
            enabled: !ctrl.emitter_running
            text: "Opus 48 kHz"
            ToolTip.visible: hovered
            ToolTip.text: "Encode à 48 kHz; utilisez aussi cette version sur le récepteur."
            onToggled: ctrl.set_opus_48khz_enabled(checked)
        }
        VCheckBox {
            visible: tx.touch
            Layout.fillWidth: true
            checked: ctrl.feedback_suppressor
            text: "Anti-larsen (coupe les sifflements)"
            onToggled: ctrl.set_feedback_suppressor_enabled(checked)
        }
        VCheckBox {
            visible: tx.touch
            Layout.fillWidth: true
            checked: ctrl.threaded_encoder
            enabled: !ctrl.emitter_running
            text: "Encodage multithread"
            ToolTip.visible: hovered
            ToolTip.text: "Encode Opus et envoie les paquets sur un thread dédié."
            onToggled: ctrl.set_threaded_encoder_enabled(checked)
        }

        PttPad {
            round: tx.touch
        }

        MeterRow {
            touch: tx.touch
            label: "Niveau micro"
            level: ctrl.mic_level
            barColor: root.micColor(ctrl.mic_level)
        }

        SliderRow {
            label: "Gain"
            fontSize: tx.touch ? 13 : 12
            from: 0.2
            to: 3.0
            stepSize: 0.1
            value: ctrl.mic_gain
            valueText: ctrl.mic_gain.toFixed(1) + "×"
            valueWidth: 38
            onMoved: (v) => ctrl.set_gain(v)
        }

        Item { Layout.fillHeight: true }

        // Bouton alarme distante
        VButton {
            Layout.fillWidth: true
            implicitHeight: tx.touch ? 54 : 50
            fontSize: 14
            variant: ctrl.remote_alarm_sent ? "danger" : "warning"
            text: ctrl.remote_alarm_sent
                  ? "COUPER L'ALARME DISTANTE"
                  : (tx.touch ? "SIRÈNE / ALARME DISTANTE" : "DÉCLENCHER L'ALARME DISTANTE")
            enabled: root.isValidIPv4(ctrl.target_ip)
            onClicked: ctrl.toggle_remote_alarm()
        }
    }

    // RÉCEPTEUR (HAUT-PARLEUR & SIRÈNE)
    component ReceiverPanel: ColumnLayout {
        id: rx
        property bool touch: false

        Layout.fillWidth: true
        spacing: touch ? 14 : 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Label {
                text: rx.touch ? "Récepteur audio & sirène" : "RÉCEPTEUR"
                font.pixelSize: rx.touch ? 17 : 15
                font.bold: true
                font.letterSpacing: rx.touch ? 0 : 1.2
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
            font.pixelSize: rx.touch ? 13 : 12
            lineHeight: 1.2
            text: rx.touch
                  ? "Activez ce mode si cet appareil sert d'enceinte / récepteur sur le port UDP " + ctrl.udp_port + "."
                  : "Écoute l'audio Opus sur le port UDP " + ctrl.udp_port
                    + " et déclenche la sirène si un émetteur active l'alarme."
        }

        VButton {
            Layout.fillWidth: true
            implicitHeight: rx.touch ? 54 : 46
            fontSize: rx.touch ? 15 : 14
            variant: ctrl.receiver_running ? "danger" : "success"
            text: ctrl.receiver_running ? "Arrêter l'Écoute" : "Démarrer l'Écoute"
            onClicked: ctrl.toggle_receiver()
        }

        MeterRow {
            touch: rx.touch
            label: "Niveau de sortie"
            level: ctrl.rx_level
            barColor: ctrl.alarm_active ? theme.negative : theme.accent
        }

        SliderRow {
            label: "Sirène"
            fontSize: rx.touch ? 13 : 12
            from: 0.0
            to: 1.0
            stepSize: 0.05
            value: ctrl.alarm_volume
            valueText: Math.round(ctrl.alarm_volume * 100) + " %"
            valueWidth: 40
            onMoved: (v) => ctrl.set_siren_volume(v)
        }

        // Réserve anti-gigue : plus elle est grande, moins il y a de coupures
        // sur un Wi-Fi instable, au prix de la latence.
        SliderRow {
            label: "Tampon"
            fontSize: rx.touch ? 13 : 12
            from: 5
            to: 80
            stepSize: 5
            value: ctrl.receiver_prebuffer_ms
            valueText: ctrl.receiver_prebuffer_ms + " ms"
            valueWidth: 50
            onMoved: (v) => ctrl.set_receiver_prebuffer(Math.round(v))
        }

        VButton {
            Layout.fillWidth: true
            implicitHeight: rx.touch ? 48 : 40
            variant: ctrl.latency_test_active ? "danger" : "neutral"
            text: ctrl.latency_test_active ? "Arrêter le test de latence" : "Enregistrer un test de latence"
            enabled: ctrl.receiver_running
            onClicked: ctrl.toggle_latency_test()
        }

        Label {
            Layout.fillWidth: true
            visible: ctrl.latency_test_path.length > 0
            wrapMode: Text.WrapAnywhere
            color: theme.textMuted
            font.pixelSize: 11
            text: "Journal récepteur : " + ctrl.latency_test_path
                  + (ctrl.latency_log_dropped > 0
                     ? " (" + ctrl.latency_log_dropped + " lignes perdues)" : "")
        }

        VButton {
            Layout.fillWidth: true
            implicitHeight: rx.touch ? 48 : 40
            variant: ctrl.alarm_active ? "danger" : "neutral"
            text: ctrl.alarm_active ? "Couper la sirène locale" : "Tester la sirène locale"
            enabled: ctrl.receiver_running
            onClicked: ctrl.test_local_siren()
        }

        Item { Layout.fillHeight: true }

        Telemetry {
            visible: !rx.touch
        }
    }

    // RÉSEAU (mobile) : adresse, port et test de connexion
    component NetworkPanel: ColumnLayout {
        Layout.fillWidth: true
        spacing: 14

        Label {
            text: "Connexion réseau Wi-Fi / UDP"
            font.pixelSize: 17
            font.bold: true
            color: theme.textStrong
        }

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 52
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

        TargetField {
            Layout.fillWidth: true
            height: 46
            font.pixelSize: 15
        }

        Label {
            text: "Appareils détectés sur le réseau local"
            color: theme.textMuted
            font.pixelSize: 13
        }
        DiscoveredPeerPicker {
            Layout.fillWidth: true
            implicitHeight: 46
        }

        Label {
            Layout.fillWidth: true
            visible: !ctrl.emitter_running && ctrl.target_ip.length > 0 && !root.isValidIPv4(ctrl.target_ip)
            text: "Adresse IPv4 attendue, par exemple 192.168.1.50"
            color: theme.negative
            font.pixelSize: 12
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 10
            Label {
                text: "Port UDP"
                color: theme.textMuted
                font.pixelSize: 13
            }
            PortField {
                Layout.fillWidth: true
                height: 46
                font.pixelSize: 15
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

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Label {
                text: "Port diagnostic UDP"
                color: theme.textMuted
                font.pixelSize: 13
            }
            DebugPortField {
                Layout.fillWidth: true
                height: 46
                font.pixelSize: 15
            }
        }
        Label {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            text: "Même port sur les deux appareils (défaut : 45456). Le test envoie une sonde au récepteur, qui répond sur ce port."
            color: theme.textMuted
            font.pixelSize: 12
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 10
            VButton {
                Layout.fillWidth: true
                implicitHeight: 46
                fontSize: 13
                variant: "ghost"
                text: ctrl.debug_ping_in_flight ? "Test du port en cours…" : "Tester le port diagnostic"
                enabled: !ctrl.debug_ping_in_flight
                onClicked: ctrl.send_debug_ping()
            }
            Chip {
                implicitHeight: 30
                label: ctrl.debug_ping_in_flight
                       ? "…"
                       : (ctrl.debug_ping_ms >= 0 ? ctrl.debug_ping_ms + " ms" : "—")
                tone: root.pingTone(ctrl.debug_ping_ms)
            }
        }

        Telemetry {
            touch: true
            showPing: false
        }

        Item { Layout.fillHeight: true }
    }

    // ------------------------------------------------------------------
    // Mise en page générale
    // ------------------------------------------------------------------
    ColumnLayout {
        // Android force l'affichage bord à bord : SafeArea.margins vaut 0 sur
        // le bureau et décale le contenu sous la barre d'état, l'encoche et
        // la barre de navigation sur téléphone.
        readonly property real pad: root.isMobile ? 12 : 16
        anchors.fill: parent
        anchors.leftMargin: pad + SafeArea.margins.left
        anchors.rightMargin: pad + SafeArea.margins.right
        anchors.topMargin: pad + SafeArea.margins.top
        anchors.bottomMargin: pad + SafeArea.margins.bottom
        spacing: root.isMobile ? 10 : 12

        // ================================================================
        // EN-TÊTE
        // ================================================================
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: root.isMobile ? 58 : 64
            radius: 14
            color: theme.card
            border.color: theme.border
            border.width: 1

            RowLayout {
                anchors.fill: parent
                anchors.margins: root.isMobile ? 12 : 14
                spacing: 12

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2

                    Label {
                        text: root.isMobile ? "Micro Karaoké" : "Micro Karaoké Sans Fil & Alarme"
                        font.pixelSize: root.isMobile ? 18 : 20
                        font.bold: true
                        color: theme.textStrong
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }

                    Label {
                        text: root.isMobile
                              ? ctrl.local_ip + " · UDP " + ctrl.udp_port
                              : "IP locale " + ctrl.local_ip + "   ·   Opus "
                                + (ctrl.opus_48khz ? "48" : "16") + " kHz mono sur UDP"
                        font.pixelSize: 12
                        color: theme.textMuted
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }
                }

                RowLayout {
                    visible: !root.isMobile && root.width >= 820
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
                    PortField {
                        implicitWidth: 92
                    }
                }

                VButton {
                    visible: Qt.platform.os !== "android"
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
            Layout.preferredHeight: root.isMobile ? 50 : 48
            visible: ctrl.alarm_active
            radius: 12
            color: root.alarmFlash ? theme.negative : theme.negativeDown
            border.color: theme.negativeSoft
            border.width: 2

            RowLayout {
                anchors.fill: parent
                anchors.margins: 8
                spacing: 10

                Label {
                    text: root.isMobile ? "⚠  ALARME ACTIVE !" : "⚠  ALARME ACTIVE SUR LE RÉCEPTEUR !"
                    font.pixelSize: root.isMobile ? 15 : 17
                    font.bold: true
                    color: theme.on(root.alarmFlash ? theme.negative : theme.negativeDown)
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
        // CONTENU
        // ================================================================
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            // ---------------- VUE BUREAU : Émetteur + Récepteur ----------------
            // Zone défilante : si la fenêtre est trop basse, rien n'est masqué
            // (avant, le bouton d'alarme disparaissait sous la barre de statut).
            Flickable {
                id: deskFlick
                anchors.fill: parent
                visible: !root.isMobile
                clip: true
                contentWidth: width
                contentHeight: Math.max(deskRow.implicitHeight, height)
                boundsBehavior: Flickable.StopAtBounds
                flickableDirection: Flickable.VerticalFlick
                ScrollBar.vertical: ScrollBar { }

                RowLayout {
                    id: deskRow
                    width: deskFlick.width
                    height: deskFlick.contentHeight
                    spacing: 14

                    Card {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.preferredWidth: 1
                        active: ctrl.emitter_running
                        accent: theme.accent
                        EmitterPanel {
                            Layout.fillHeight: true
                        }
                    }

                    Card {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.preferredWidth: 1
                        active: ctrl.receiver_running
                        accent: theme.positive
                        ReceiverPanel {
                            Layout.fillHeight: true
                        }
                    }
                }
            }

            // ---------------- VUE MOBILE : onglets tactiles ----------------
            ColumnLayout {
                anchors.fill: parent
                visible: root.isMobile
                spacing: 12

                // Barre d'onglets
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

                // Chaque onglet défile : sur un téléphone le contenu dépasse
                // souvent la hauteur visible.
                Flickable {
                    id: mobileFlick
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    contentWidth: width
                    contentHeight: mobileStack.implicitHeight
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds
                    flickableDirection: Flickable.VerticalFlick
                    ScrollBar.vertical: ScrollBar { }

                    ColumnLayout {
                        id: mobileStack
                        width: mobileFlick.width
                        spacing: 12

                        Card {
                            visible: root.mobileTab === 0
                            Layout.fillWidth: true
                            Layout.preferredHeight: Math.max(implicitHeight, mobileFlick.height)
                            spacing: 14
                            active: ctrl.emitter_running
                            accent: theme.accent
                            EmitterPanel {
                                touch: true
                                Layout.fillHeight: true
                            }
                        }

                        Card {
                            visible: root.mobileTab === 1
                            Layout.fillWidth: true
                            Layout.preferredHeight: Math.max(implicitHeight, mobileFlick.height)
                            spacing: 14
                            active: ctrl.receiver_running
                            accent: theme.positive
                            ReceiverPanel {
                                touch: true
                                Layout.fillHeight: true
                            }
                        }

                        Card {
                            visible: root.mobileTab === 2
                            Layout.fillWidth: true
                            Layout.preferredHeight: Math.max(implicitHeight, mobileFlick.height)
                            spacing: 14
                            NetworkPanel {
                                Layout.fillHeight: true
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
            Layout.preferredHeight: 38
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
                    Layout.preferredWidth: 8
                    Layout.preferredHeight: 8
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
