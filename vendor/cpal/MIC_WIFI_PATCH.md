# Patch mic-wifi sur cpal 0.15.3

Copie de `cpal 0.15.3` (crates.io, licence Apache-2.0) avec une seule
modification, dans `src/host/oboe/mod.rs`, fonction `configure_for_device` :

- les flux Oboe sont ouverts avec `PerformanceMode::LowLatency` et
  `SharingMode::Shared` (cpal 0.15.3 ne règle aucun des deux, d'où une latence
  de capture/lecture de plusieurs dizaines de ms sur Android) ;
- `BufferSize::Fixed(n)` n'est plus converti en capacité de tampon Oboe, qui
  devenait plus petite qu'un burst sur certains appareils.

Pour retirer ce patch : supprimer `vendor/cpal` et la section
`[patch.crates-io]` de `Cargo.toml`, puis régénérer `Cargo.lock`.
