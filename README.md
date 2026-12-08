# mic-wifi (Micro Karaoké Sans Fil & Alarme)

Application de micro karaoké sans fil / interphone réseau temps réel avec déclenchement de sirène sur réseau local UDP, écrite en **Rust** + **Qt 6 QML** (`cxx-qt` 0.10) + **CPAL**.

## Fonctionnalités

- **Émetteur (Micro Karaoké sans fil)** : capture microphone temps réel (`cpal`), rééchantillonnage `16 kHz` PCM mono avec **coupe-bas à 90 Hz** et **filtre anti-repliement** avant décimation, **paquets audio de 5 ms** (latence de paquetisation réduite de moitié), mode **Push-to-Talk** (souris/tactile ou touche `Espace`) ou **continu**, VU-mètre, réglage de gain, `Ping` UDP (affiche la latence réelle — pastille `ms` colorée, état « mesure en cours » et échec explicite) et déclenchement d'alarme distante.
- **Récepteur (Haut-parleur & Sirène)** : écoute UDP (port `45454` par défaut), buffer circulaire lock-free (`ringbuf`), lecture audio faible latence avec fondu anti-clic et **limiteur doux** (au lieu d'un écrêtage dur), **tampon de gigue adaptatif (5 ms minimum, jusqu'à 30 ms si le Wi-Fi gique)**, générateur de sirène bitonale intégré (`680 Hz` / `1180 Hz`) avec contrôle de volume et alerte visuelle. Les paquets audio dupliqués ou arrivés dans le désordre sont ignorés, et le rééchantillonnage suit le débit annoncé dans les paquets.
- **Option Interface Mobile / Téléphone** : bouton **Vue Mobile / Vue Bureau** dans la barre d'en-tête (et bascule automatique sur écran étroit `< 620 px`) offrant une interface portrait tactile à 3 onglets défilables (**Micro Karaoké**, **Haut-parleur**, **Réseau**) adaptée aux téléphones (ex. Arch Linux ARM / Wayland mobile).
- **Zone de notification** : une icône de barre d'état (SVG embarqué dans le binaire) et un menu pour masquer/afficher la fenêtre, activer ou couper le micro et le haut-parleur, couper la sirène et quitter — pratique quand la fenêtre est réduite. L'infobulle affiche l'état courant.
- **Thème KDE Plasma** : les couleurs de l'interface (fond, surfaces, texte, couleur d'accent, états positif/négatif/neutre) sont lues au démarrage dans le schéma de couleurs Plasma de l'utilisateur — `kdeglobals` ou le fichier `.colors` qu'il référence — et les nuances (survol, bordure, contraste du texte) en sont dérivées. Sans configuration KDE, la palette sombre intégrée est utilisée.

## Prérequis (Linux / Arch)

- Rust (`rustc` >= 1.85, `cargo`)
- Qt 6 (`qt6-base`, `qt6-declarative`, `qt6-svg`, `clang`)
- Dépendances audio système (`alsa-lib` / PipeWire / PulseAudio)

## Compilation & Lancement

```bash
cargo build --release
cargo run --release
```

## Paquet Arch

Un `PKGBUILD` prêt à l'emploi se trouve dans [`packaging/`](packaging/PKGBUILD) : il installe le binaire dans `/usr/bin/mic-wifi`, l'icône dans `/usr/share/icons/hicolor/scalable/apps/` et le raccourci dans `/usr/share/applications/`.

```bash
cd packaging
makepkg -si
```

## Tests

```bash
cargo test
```
