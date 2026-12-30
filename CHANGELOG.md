# Historique des changements

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/).

## [Non publié]

### Ajouté
- CD : `paranoia_mode = "auto"`, lecture rapide puis relecture complète des
  seules pistes qu'AccurateRip ne confirme pas (demande `cd.read_offset`).
- DVD : vitesse maximale demandée au lecteur avant l'extraction.

### Modifié
- CD : sommes CRC32 et AccurateRip calculées en une passe pendant la lecture du
  WAV, à mémoire constante (≈ 10× plus rapide ; une piste de 10 min occupait
  plus de 200 Mo).
- Binaire release deux fois plus petit (LTO, symboles retirés, codecs d'image
  inutiles exclus : 69 dépendances en moins).

### Corrigé
- `discogre watch` : Ctrl-C annule proprement le rip en cours quel que soit le
  nombre de disques déjà traités, puis arrête la surveillance.
- Version minimale de Rust déclarée : 1.88, celle qu'exigent les dépendances
  (au lieu de 1.85).

## [0.1.0] — 2026-12-03

### Ajouté
- **Rip DVD vidéo** : détection du titre principal (même sur les DVD à
  playlists obfusquées), remux sans perte via `ffmpeg -f dvdvideo`, encodage
  H.265/H.264/AV1 (logiciel ou VAAPI GPU), pistes audio et sous-titres
  complets, chapitres, désentrelacement automatique (`idet` + `bwdif`),
  nommage et métadonnées TMDb optionnelles.
- **Rip CD audio** : extraction `cd-paranoia` avec offset, encodage FLAC ou
  Opus, tags MusicBrainz, pochette (Cover Art Archive), cue sheet,
  vérification AccurateRip (CRC v1/v2 + dBAR), journal de rip.
- **CLI** : `drives`, `info [--json]`, `rip`, `config`, `doctor`, `tui`,
  `watch`. Codes de sortie documentés (0/1/2/3/4/130). Annulation propre par
  Ctrl-C (double Ctrl-C pour forcer).
- **TUI** (ratatui) : sélection de la source, des titres/pistes, profils
  d'encodage, suivi de progression avec carte du disque (anneaux de lecture),
  rips parallèles (`general.parallel_encodes`), journal défilant.
- **Mascotte** : l'ogre animé réagit aux étapes du rip (extraction, encodage,
  succès, erreur, veille).
- **Configuration** TOML typée avec profils intégrés (`standard`, `rapide`,
  `gpu`, `archive`) et profils utilisateur.
- **Empaquetage** : PKGBUILD Arch Linux (AUR), workflow de release GitHub
  (binaire Linux x86_64 + SHA-256), CI (fmt + clippy + tests).
- Commande `discogre watch` : surveillance du lecteur et rip automatique de
  chaque disque inséré (`--poll N` pour l'intervalle en secondes, défaut 5 s).
- Notifications de fin de rip : bureau via `notify-send`
  (`notifications.desktop`) et webhook POST JSON (`notifications.webhook_url`).
- README bilingue FR/EN (`README.md` + `README.en.md`).
- `CHANGELOG.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` et templates
  d'issues/PR GitHub.
- 123 tests unitaires et d'intégration.

### Corrigé
- Hygiène du code : lints cargo réactivés (`unused_dependencies` et
  associés), dépendances inutilisées retirées de tous les `Cargo.toml`.
- Les `todo!()` des crates hors V1 (Blu-ray, ddrescue, decrypt) remplacés
  par des erreurs explicites.
- Fichier orphelin `tests/integration/mod.rs` supprimé.

[Non publié]: https://github.com/lionrayonnant/discogre/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/lionrayonnant/discogre/releases/tag/v0.1.0
