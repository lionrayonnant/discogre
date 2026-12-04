# Contribuer à discogre

Merci de votre intérêt pour discogre ! Voici comment contribuer efficacement.

> 🇬🇧 English: issues and PRs are accepted in French or English. The codebase,
> commits and code comments are in French; user-facing messages too.

## Signaler un bug

Ouvrez une [issue](https://github.com/lionrayonnant/discogre/issues/new?template=bug_report.md)
avec le template « Bug ». Indiquez :

- votre distribution et sa version ;
- la sortie de `discogre doctor` ;
- la commande exacte lancée et sa sortie (`discogre -v …`) ;
- pour un DVD problématique : `cargo run -p discogre-dvd --example dvd_dump -- /dev/sr0`.

## Proposer une fonctionnalité

Ouvrez une [issue](https://github.com/lionrayonnant/discogre/issues/new?template=feature_request.md)
avant de coder : on discute du périmètre, de l'UX et de l'architecture avant
la PR.

## Envoyer une PR

1. Forkez le dépôt et créez une branche : `git checkout -b feat/ma-feature`.
2. Codez en suivant le style existant (voir ci-dessous).
3. Vérifiez localement :
   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
4. Poussez et ouvrez une PR avec le template fourni.

### Règles de code

- **Zéro warning** : `clippy -D warnings` est obligatoire (CI).
- **Pas de `unwrap()`** sur un chemin exécutable par l'utilisateur (utilisez
  `?` et des erreurs `thiserror` explicites en français).
- **Pas de `todo!()`** dans du code livrable : retournez une `Err` claire.
- **Tests** : chaque fonctionnalité a des tests unitaires. Les tests
  d'intégration sur disque réel sont ignorés si l'outil manque.
- **Messages utilisateur en français**, actionnables (indiquer la commande
  d'installation quand une dépendance manque).
- **Commits** en français, impératif, courts. Pas de squash de PR : on merge.

### Architecture

Voir [docs/specs/2026-11-17-v1-design.md](docs/specs/2026-11-17-v1-design.md)
pour la vue d'ensemble. Les dépendances vont vers le bas :
`cli`/`tui` → `core` → crates métier → `ffi`.

## Windows

Le workspace doit se compiler pour `x86_64-pc-windows-gnu`, même depuis Linux
(vérification statique, sans exécution) :

```sh
rustup target add x86_64-pc-windows-gnu
DISCOGRE_FFI_NO_LINK=1 cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings
```

`DISCOGRE_FFI_NO_LINK=1` évite de requérir les bibliothèques cible Windows
(pas de liaison, clippy uniquement). Les tests `cfg(windows)` sont couverts par
le job CI Windows.

Un build réel se fait sous Windows dans MSYS2 **UCRT64** :

```sh
pacman -S mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-pkgconf \
  mingw-w64-ucrt-x86_64-libdvdread mingw-w64-ucrt-x86_64-libdvdcss \
  mingw-w64-ucrt-x86_64-flac mingw-w64-ucrt-x86_64-libcdio-paranoia
cargo build --release --package discogre
```

Le ffmpeg de MSYS2 est compilé sans libdvdnav (pas de démuxeur `dvdvideo`) :
pour ripper des DVD, placez dans le `PATH` (ou à côté de `discogre.exe`) un
ffmpeg ≥ 9 qui l'inclut, par exemple le build BtbN « GPL shared » utilisé par
l'archive de release (voir `.github/workflows/release.yml`).

## Recettes manuelles (disques réels)

Certaines recettes nécessitent un vrai lecteur et un vrai disque :

- DVD PAL / NTSC / à playlists obfusquées → notez le résultat dans l'issue #19 ;
- CD audio / mixte / inconnu de MusicBrainz → issue #25 ;
- TUI (DVD et CD) → issue #27.

## Code de conduite

Voir [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
