# Handoff — discogre V1

Date : 2026-12-03. Dépôt : https://github.com/lionrayonnant/discogre (public).

## État

| Milestone | Statut | PR |
|---|---|---|
| v0.1 Socle | fait, CI verte | #34 (`feat/v0.1-socle` → `main`), fusionnée |
| v0.2 DVD | fait, testé sur un vrai DVD | #35 (`feat/v1`, empilée sur #34), fusionnée |
| v0.3 CD audio | fait, testé sur image CUE/BIN, **pas sur un vrai CD** | #35 |
| v0.4 TUI | fait, tests de rendu, **pas de recette manuelle** | #35 |
| v1.0 Stabilisation | README fait (#29), empaquetage fait (#30) ; #28 reste | — |

#34 puis #35 ont été fusionnées dans `main` le 2026-11-17 (commits de merge).

## Issues ouvertes

- **#19** recette DVD : PAL validé (voir ci-dessous) ; restent un DVD NTSC et
  un DVD non obfusqué.
- **#25** recette CD : audio, mixte, inconnu de MusicBrainz.
- **#27** recette TUI (DVD et CD).
- **#28** test d'intégration DVD sur ISO générée : nécessite `dvdauthor`
  (`sudo pacman -S dvdauthor`), puis ffmpeg testsrc → dvdauthor → xorriso.
- **#30** PKGBUILD + workflow de release : faits — `packaging/arch/PKGBUILD`
  (+ `.SRCINFO`, testé avec `makepkg`) et `.github/workflows/release.yml`
  (tag `v*` → binaire Linux x86_64 + sommes SHA-256 + release GitHub).
  Reste : publier le paquet sur l'AUR (le tag `v0.1.0` est poussé).
- **#31** hors V1 (Blu-ray, ddrescue, API, OCR, CTDB, auto_rip, IVTC).

## Recette DVD réalisée

Pirates des Caraïbes 4 (PAL, Disney, `Pirates_Of_The_Carribean_4_GBR`),
lecteur PIONEER DVR-111D :

- 99 titres dont ~43 leurres de durée ≈ 2:10 ; titre **33** retenu
  (linéaire, 6,6 Go, unique). Diagnostic : `cargo run -p discogre-dvd --example dvd_dump -- /dev/sr0`.
- Remux : 6,39 Go en ~10 min, 2:10:49, 1 vidéo + 5 audio + 10 sous-titres, 32 chapitres.
- Encodage H.265 crf 20 medium (20 threads) : ~60 min.
- Résultat : `~/Rips/Pirates Of The Carribean 4/Pirates Of The Carribean 4.mkv`,
  2,53 Go (38 % du titre), HEVC 8 bits, 7849,3 s (identique au remux), 5 pistes
  AC-3 en copie (français par défaut), 10 sous-titres, 32 chapitres. Image
  vérifiée à 30 min. Temporaires supprimés, disque éjecté après le remux.
- Durée totale `discogre rip` : 1 h 11 min 44.
- Remarques : pas de TMDb (pas de clé) → nom tiré du label ; « Carribean »
  reprend la faute du label du disque.

## Écarts à la spec (docs/specs/2026-11-17-v1-design.md)

- Runner de processus dans une crate dédiée `discogre-process` (partagé par
  `encode` et `cd` sans dépendance croisée).
- Pipeline synchrone (threads + reqwest bloquant) au lieu de tokio.
- `temp_dir` par défaut : `~/.cache/discogre` (et non `/tmp`, souvent un tmpfs).
- Sous-titres DVD : une seule variante par piste (wide en 16:9) via les
  identifiants MPEG de la sonde `dvdvideo`.
- Sélection du titre principal enrichie après le test réel (spec §5.2) :
  titres sans audio / débit < 0,4 Mbit/s écartés ; obfuscation = groupe de
  durées le plus fourni (≥ 5, ≥ 20 min) avec réutilisation de cellules ;
  départage : sauts arrière, puis volume lu, puis unicité.

## Préparation release publique (2026-12-03)

- README bilingue : `README.md` (FR) + `README.en.md` (EN), sélecteurs de
  langue croisés, badges CI/licence.
- `CHANGELOG.md` (Keep a Changelog, FR) avec section `[Non publié]` et `[0.1.0]`.
- Fichiers communauté : `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` (Contributor
  Covenant 2.1 FR), templates d'issues (bug, feature) + `config.yml` +
  template de PR.
- Workflow `release.yml` : tarball embarque `README.md`, `README.en.md`,
  `CHANGELOG.md`, `LICENSE` ; release notes extraites de la section du
  CHANGELOG correspondant au tag.
- PKGBUILD : installe aussi `README.en.md` et `CHANGELOG.md`.
- `Cargo.toml` du CLI : description bilingue, `repository`, `homepage`,
  `keywords`, `categories`.

## Points d'attention

- AccurateRip exige `cd.read_offset` ; sans lui, avertissement et offset 0.
- Les durées IFO sont indicatives : un remux < 95 % de la durée IFO produit
  un avertissement, pas une erreur.
- En TUI, stderr est redirigé vers `<temp_dir>/tui.log`.
- `tests/integration/mod.rs` (racine) supprimé (orphelin) — à remplacer par #28.
- Lints cargo réactivés : plus de `unused_dependencies` en `allow`.
- `todo!()` remplacés par des `Err` propres dans les crates hors V1
  (bluray, rescue, decrypt).
- Nouvelles commandes/features : `discogre watch` (auto-rip par polling),
  notifications desktop (notify-send) et webhook (POST JSON) en fin de rip.

## Commandes

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p discogre -- doctor
cargo run -p discogre -- info
cargo run -p discogre -- tui
cargo run -p discogre -- watch --poll 10
```
