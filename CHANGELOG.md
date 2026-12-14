# Historique des changements

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/).

## [Non publié]

### Ajouté
- Prise en charge de Windows x86_64 : archive `discogre-<version>-windows-x86_64.zip`
  tout-en-un (`discogre.exe`, outils, `libdvdcss-2.dll`, licences tierces),
  détection des lecteurs (`-d D:`), `rip`/`info`/`drives`/`doctor`/`tui`/`config`,
  notifications toast, `cd-paranoia` lancé dans le dossier de sortie.
  Limitations : pas de VAAPI, pas de géométrie DVD, pas de rescue.
- Encodage NVENC (`dvd.encoder = "nvenc"`, profil `nvenc`) sur GPU NVIDIA.
- `dvd.copy_to_image` (activé par défaut sous Windows) : copie du DVD non
  chiffré en image ISO par blocs de 1 Mo avant l'extraction (lecture ~3x
  plus rapide sous Windows) ; secteurs illisibles remplacés par des zéros.
- Commande `discogre watch` : surveillance du lecteur et rip automatique de
  chaque disque inséré (`--poll N` pour l'intervalle en secondes, défaut 5 s).
- Notifications de fin de rip : bureau via `notify-send`
  (`notifications.desktop`) et webhook POST JSON (`notifications.webhook_url`).
- README bilingue FR/EN (`README.md` + `README.en.md`).
- `CHANGELOG.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` et templates
  d'issues/PR GitHub.

### Corrigé
- Rip DVD : arrêt explicite si ffmpeg ou ffprobe n'a pas le démuxeur
  `dvdvideo` (`doctor` le signale aussi) ; un fichier extrait illisible
  n'est plus envoyé à l'encodage.
- Hygiène du code : lints cargo réactivés (`unused_dependencies` et
  associés), dépendances inutilisées retirées de tous les `Cargo.toml`.
- Les `todo!()` des crates hors V1 (Blu-ray, ddrescue, decrypt) remplacés
  par des erreurs explicites.
- Fichier orphelin `tests/integration/mod.rs` supprimé.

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
- 123 tests unitaires et d'intégration.

[Non publié]: https://github.com/lionrayonnant/discogre/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/lionrayonnant/discogre/releases/tag/v0.1.0
