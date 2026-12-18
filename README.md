# mic-wifi (Micro Karaoké Sans Fil & Alarme)

Application de micro karaoké sans fil / interphone réseau temps réel avec déclenchement de sirène sur réseau local UDP, écrite en **Rust** + **Qt 6 QML** (`cxx-qt` 0.10) + **CPAL**.

## Fonctionnalités

- **Encodage multithread optionnel** : Opus et l'envoi UDP peuvent tourner sur un thread dédié, avec une file courte et bornée pour préserver la latence. Le réglage se change micro arrêté et s'applique au prochain démarrage.
- **Fréquence Opus au choix** : émission en 16 kHz (par défaut) ou 48 kHz, sélectionnable dans l'interface micro. Le récepteur de cette version reconnaît les deux fréquences et ramène le flux 48 kHz vers son tampon vocal interne de 16 kHz; pour utiliser le mode 48 kHz, mettez à jour les deux appareils.
- **Découverte locale** : les instances s'annoncent toutes les deux secondes en UDP broadcast sur le port `45455`, indiquent si le micro ou le récepteur tourne et affichent les pairs détectés dans le sélecteur de cible. Les annonces expirent après sept secondes; elles restent sur le réseau local et nécessitent que le pare-feu laisse passer UDP `45455`.
- **Port de diagnostic UDP** : le récepteur écoute aussi sur le port `45456` par défaut pour répondre aux sondes Ping/Pong de l'émetteur. Le port est configurable dans l'onglet Réseau (même valeur sur les deux appareils) et son test est distinct du ping du port audio; le pare-feu doit laisser passer ce port UDP.
- **Émetteur (Micro Karaoké sans fil)** : capture microphone temps réel (`cpal`), rééchantillonnage `16 kHz` mono avec **coupe-bas à 90 Hz** et **filtre anti-repliement** avant décimation, **compression Opus mono 32 kbps en trames de 5 ms, en mode faible latence** (2,5 ms de délai algorithmique mesuré, contre 6,5 ms en mode voix standard ; datagrammes marqués DSCP EF pour passer en priorité sur un Wi-Fi/routeur compatible QoS) (FEC intégrée et estimation de 10 % de pertes ; ~21 octets utiles par paquet au lieu de 160 en PCM16, soit 10× moins d'airtime Wi-Fi), **suppresseur de réaction adaptatif** (détecteur de sifflement par bandes et coupe-bandes fins, sans latence supplémentaire, interrupteur dans l'interface ; une note chantée tenue, qui a des harmoniques, n'est pas prise pour un larsen, le gain micro revient dès que le coupe-bande est posé, et sur un gros haut-parleur à fort gain de boucle le coupe-bande se réaccorde si le sifflement dérive et le gain micro est réduit davantage tant que le larsen persiste), mode **Push-to-Talk** (souris/tactile ou touche `Espace`) ou **continu**, VU-mètre, réglage de gain, `Ping` UDP (affiche la latence réelle — pastille `ms` colorée, état « mesure en cours » et échec explicite) et déclenchement d'alarme distante.
- **Récepteur (Haut-parleur & Sirène)** : écoute UDP (port `45454` par défaut), buffer circulaire lock-free (`ringbuf`), **décodage Opus** avec **PLC** (le codec comble les trames perdues au lieu de laisser un blanc) tout en acceptant encore le PCM16 brut d'un pair plus ancien, lecture audio faible latence avec fondu anti-clic et **limiteur doux** (au lieu d'un écrêtage dur), **tampon de gigue réglable de 5 à 80 ms depuis l'interface** (plancher anti-gigue qui s'élargit de 5 ms par sous-urne jusqu'à 30 ms puis revient à la valeur choisie, avec **asservissement qui résorbe la réserve** après une rafale Wi-Fi au lieu de la laisser en retard permanent), **lecture en 48 kHz mono** pour éviter tout rééchantillonnage dans PipeWire, générateur de sirène bitonale intégré (`680 Hz` / `1180 Hz`) avec contrôle de volume et alerte visuelle. Les paquets audio dupliqués ou arrivés dans le désordre sont ignorés, et le rééchantillonnage suit le débit annoncé dans les paquets. Le bouton **Enregistrer un test de latence** produit au récepteur un CSV avec arrivée UDP (source, séquence, débit, taille), occupation/cible du tampon, échantillons écartés, cadence des blocs rendus et événements (silence/reprise, sous-urnes, rejets de paquets, erreurs Opus et Ping/Pong diagnostic). Les temps sont monotones et locaux au récepteur : le journal caractérise son arrivée et son rendu, mais ne donne pas à lui seul la latence aller simple entre deux appareils.
- **Option Interface Mobile / Téléphone** : bouton **Vue Mobile / Vue Bureau** dans la barre d'en-tête (et bascule automatique sur écran étroit `< 620 px`) offrant une interface portrait tactile à 3 onglets défilables (**Micro Karaoké**, **Haut-parleur**, **Réseau**) adaptée aux téléphones (ex. Arch Linux ARM / Wayland mobile).
- **Interface** : un seul jeu de panneaux sert aux vues Bureau et Mobile ; les colonnes défilent quand la fenêtre est basse (plus de bouton masqué sous la barre de statut), l'adresse cible (IPv4, IPv6 ou nom d'hôte) est vérifiée à la connexion et la liste des microphones suit les couleurs du thème. Le bouton Push-to-Talk tactile garde le doigt même si la page voisine défile, et la touche `Espace` refonctionne après une saisie validée par `Entrée`.
- **Alarme distante** : commande signée par HMAC-SHA256 avec une clé partagée saisie sur les deux appareils (16 caractères minimum). Les anciennes commandes non signées sont ignorées ; les commandes répétées sont authentifiées, dédupliquées et expirent après 5 minutes. Les appareils doivent avoir une horloge réglée.
- **Réseau** : l'émetteur accepte les adresses IPv4, IPv6 et les noms d'hôte ; le récepteur écoute en dual-stack quand le système le permet. Les statistiques indiquent aussi les échantillons rejetés par le tampon de lecture.
- **Zone de notification** : une icône de barre d'état (SVG embarqué dans le binaire) et un menu pour masquer/afficher la fenêtre, activer ou couper le micro et le haut-parleur, couper la sirène et quitter — pratique quand la fenêtre est réduite. L'infobulle affiche l'état courant.
- **Thème KDE Plasma** : les couleurs de l'interface (fond, surfaces, texte, couleur d'accent, états positif/négatif/neutre) sont lues au démarrage dans le schéma de couleurs Plasma de l'utilisateur — `kdeglobals` ou le fichier `.colors` qu'il référence — et les nuances (survol, bordure, contraste du texte) en sont dérivées. Sans configuration KDE, la palette sombre intégrée est utilisée. Fermer la fenêtre la masque tant qu'une zone de notification existe ; sans elle (téléphone), cela quitte l'application.

> Le flux voix circule désormais en Opus : mettez à jour les deux appareils. Un récepteur plus ancien ignore les paquets Opus (il continue en revanche de comprendre le PCM16 d'un émetteur non mis à jour).

> L'alarme distante exige maintenant une clé partagée d'au moins 16 caractères, saisie dans l'onglet Micro sur les deux appareils avant de démarrer les flux. La clé n'est pas enregistrée et doit être ressaisie au prochain lancement. Les anciennes versions ne comprennent pas les commandes d'alarme signées.

## Prérequis (Linux / Arch)

- Rust (`rustc` >= 1.85, `cargo`)
- Qt 6 (`qt6-base`, `qt6-declarative`, `qt6-svg`, `clang`)
- Dépendances audio système (`alsa-lib` / PipeWire / PulseAudio)
- `libopus` (`opus` sous Arch) pour la compression du flux voix

## Compilation & Lancement

```bash
cargo build --release
cargo run --release
```

### Options en ligne de commande

```bash
mic-wifi --help
mic-wifi --version
mic-wifi --target 192.168.1.25 --audio-port 45454 --debug-port 45456
mic-wifi --target 192.168.1.25 --start-emitter --continuous
mic-wifi --start-receiver --no-discovery
```

L'application accepte `-h`/`--help`, `-v`/`--version`, `-t`/`--target`, `-p`/`--port` (`--audio-port`), `--debug-port`, `--discovery-port`, `--no-discovery`, `--start-emitter`, `--start-receiver` et `--continuous`. Les ports doivent être compris entre `1024` et `65535` et ne peuvent pas se chevaucher. Sans option, les valeurs par défaut de l'interface restent inchangées.

## Paquet Arch

Un `PKGBUILD` prêt à l'emploi se trouve dans [`packaging/`](packaging/PKGBUILD) : il installe le binaire dans `/usr/bin/mic-wifi`, l'icône dans `/usr/share/icons/hicolor/scalable/apps/` et le raccourci dans `/usr/share/applications/`.

```bash
cd packaging
makepkg -si
```

## Portage Android

Le portage Android réutilise la même interface QML et le même moteur Rust/CPAL
(backend Oboe), avec une entrée C++ Qt pour `QtActivity` :

- interface tactile forcée (vue mobile à 3 onglets), sans zone de notification
  de bureau (`Tray.qml` n'est chargé que hors Android) ;
- demande de la permission `RECORD_AUDIO` au démarrage (puis de
  `POST_NOTIFICATIONS` sur Android 13+) et initialisation du contexte JNI
  attendu par CPAL/Oboe ;
- **service de premier plan** (`MicWifiService`, type `microphone` et/ou
  `mediaPlayback`) démarré tant que le micro ou le récepteur tourne : le
  processus reste actif écran éteint ou application en arrière-plan, avec un
  verrou multicast (annonces de découverte en broadcast), un verrou Wi-Fi faible
  latence et un verrou CPU partiel. Il est arrêté avec l'application ;
- permissions réseau local (UDP audio, alarme, découverte) déclarées dans
  `packaging/android/package/AndroidManifest.xml` ;
- icônes de lancement générées dans `packaging/android/package/res/` ;
- les journaux CSV de mesure de latence sont écrits dans le dossier de fichiers
  externe de l'application (`/sdcard/Android/data/com.wirelessmic.alarm/files/mic-wifi/`),
  récupérables avec `adb pull`.

Prérequis : Qt 6.12 pour Android + Qt hôte de même version, Android SDK, NDK
r30, JDK 21, CMake, Ninja et la cible Rust Android :

```bash
rustup target add aarch64-linux-android
export QT_ANDROID_PATH="$HOME/Qt/6.12.1/android_arm64_v8a"
export QT_HOST_PATH="$HOME/Qt/6.12.1/gcc_64"
export ANDROID_SDK_ROOT="$HOME/Android/Sdk"
export ANDROID_NDK_ROOT="$HOME/Android/Sdk/ndk/30.0.16248370"
./packaging/android/build-apk.sh
```

L'APK est produit dans `build-android/android-build/`. Le script utilise
l'intégration CMake de CXX-Qt (Corrosion) et `androiddeployqt` via la cible
`apk` de Qt. `QT_QML_ROOT_PATH` pointe vers `qml/` : sans cela
`androiddeployqt` ne détecte pas `import QtQuick.Controls` et n'embarque pas le
plugin QML, ce qui fait quitter l'application dès le démarrage.

La CI (`.github/workflows/android.yml`) compile les APK `arm64-v8a` et `x86_64`,
puis lance l'APK x86_64 sur un émulateur Android 14 : elle échoue si le processus
meurt ou si le QML journalise une erreur, et publie le logcat et une capture
d'écran de l'application (artefact `emulator-diagnostics`).

Limites connues :

- **Latence** : le backend Oboe de CPAL 0.15 n'active pas le mode
  `PerformanceMode::LowLatency` d'Oboe ; la capture et la lecture Android ont donc
  une latence nettement supérieure aux ~5 ms visés sur bureau. La latence
  réelle sur appareil n'a pas encore été mesurée.
- La découverte envoie ses annonces en broadcast limité (`255.255.255.255`) :
  avec le Wi-Fi et les données mobiles actifs, Android peut router ce
  datagramme vers le mauvais réseau.
- Pas d'argument de ligne de commande sur Android : les options `--start-*`,
  `--target`… ne sont pas utilisables.

## Tests

```bash
cargo test
```

Les tests de latence codec et d'anti-larsen sont déterministes (boucle micro → haut-parleur simulée, aucun matériel requis). Cinq tests de mesure sont ignorés par défaut (ils ouvrent le micro ou le haut-parleur) :

```bash
cargo test measure_packet_cadence -- --ignored --nocapture
cargo test receiver_decodes_and_plays_a_streamed_tone -- --ignored --nocapture
cargo test measure_receiver_latency_against_the_prebuffer_setting -- --ignored --nocapture
cargo test measure_jitter_buffer_recovery_after_a_wifi_burst -- --ignored --nocapture
cargo test report_output_audio_config -- --ignored --nocapture
```

Résultats mesurés sur une machine de développement (micro et sortie PipeWire réels) :

| Mesure | Valeur |
| --- | --- |
| Cadence des paquets audio émis | `5,00 ms`, `21 octets` utiles par paquet |
| Latence récepteur avec 5 ms de tampon | `7,6 ms` (local) |
| Latence récepteur avec 60 ms de tampon | `61,6 ms` |
| Réserve après rafales Wi-Fi (trous de 200 ms) | `30,6 ms` (dont 20 ms de marge adaptative), contre `82,7 ms` avant l'asservissement |
| Sortie audio retenue | `48 000 Hz`, mono, `F32` (aucun rééchantillonnage côté PipeWire) |

Le tampon de gigue est **asservi** : au-delà de 15 ms d'écart avec la cible, une trame de 5 ms est retirée par cycle ; entre 5 et 15 ms, la consommation accélère de 2 % jusqu'au retour à la cible. Sans cela, chaque rafale Wi-Fi laissait sa durée en retard définitif (plafond de 80 ms), et le curseur « Tampon » n'avait plus d'effet une fois la réserve remplie.
