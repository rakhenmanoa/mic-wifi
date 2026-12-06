# mic-wifi (Wireless Mic & Network Alarm)

Application de micro sans fil / interphone réseau temps réel avec déclenchement d'alarme (sirène) sur réseau local UDP, écrite en **Rust** + **Qt 6 QML** (`cxx-qt` 0.10) + **CPAL**.

## Fonctionnalités

- **Émetteur (Micro sans fil)** : capture microphone temps réel (`cpal`), rééchantillonnage `16 kHz` PCM mono, mode **Push-to-Talk** (souris ou touche `Espace`) ou **continu**, VU-mètre, réglage de gain, `Ping` UDP et déclenchement d'alarme distante.
- **Récepteur (Haut-parleur & Sirène)** : écoute UDP (port `45454` par défaut), buffer circulaire lock-free (`ringbuf`), lecture audio faible latence, générateur de sirène bitonale intégré (`680 Hz` / `1180 Hz`) avec contrôle de volume et alerte visuelle.

## Prérequis (Linux / Arch)

- Rust (`rustc` >= 1.85, `cargo`)
- Qt 6 (`qt6-base`, `qt6-declarative`, `clang`)
- Dépendances audio système (`alsa-lib` / PipeWire / PulseAudio)

## Compilation & Lancement

```bash
cargo build --release
cargo run --release
```

## Tests

```bash
cargo test
```
