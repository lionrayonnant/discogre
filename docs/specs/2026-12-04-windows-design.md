# discogre sous Windows — design

Date : 2026-12-04 · Statut : à valider · Révision 2 (après relectures Opus 5.5 et Mistral Large 4)

## 1. Objectif

Publier un `discogre.exe` natif pour Windows 10/11 x86_64, destiné aux
utilisateurs publics du projet, offrant les mêmes commandes que sous Linux
(`rip`, `info`, `drives`, `doctor`, `watch`, `tui`, `config`).

- **Priorité 1 — DVD** : détection des lecteurs (`D:`), rip DVD (lecteur, ISO,
  dossier `VIDEO_TS`), éjection, TUI, notifications, `doctor`.
- **Priorité 2 — CD audio** : lecture de la TOC, extraction `cd-paranoia`,
  FLAC, tags, AccurateRip. Livrée dans le même chantier, après le DVD.

Critère de réussite : sur un Windows vierge, dézipper l'archive de release
et lancer `discogre rip -d D:` dans Windows Terminal avec un DVD du commerce
(CSS) produit le même MKV que sous Linux, sans rien installer d'autre.

**Hors périmètre** : encodage matériel sous Windows (QSV/NVENC/AMF/D3D11),
Blu-ray, `discogre-rescue` (ddrescue), installeur MSI/winget, ARM64,
`conhost` legacy (on cible Windows Terminal), signature de code, autres Unix
que Linux. **Linux ne doit pas régresser** : tout changement de
comportement ne s'applique qu'à Windows, sauf mention contraire.

## 2. Décisions

| Sujet | Décision | Raison |
|---|---|---|
| Distribution | Zip « tout-en-un » : exe + DLL + `ffmpeg.exe`, `ffprobe.exe`, `flac.exe`, `metaflac.exe`, `cd-paranoia.exe`, `libdvdcss-2.dll`, licences tierces | prêt à l'emploi pour un public non technique |
| Toolchain | cible `x86_64-pc-windows-gnu`, construite dans MSYS2 **UCRT64** | MSYS2 fournit libdvdread, libdvdcss, flac, libcdio-paranoia |
| ffmpeg / ffprobe | build BtbN `n9.1` **GPL shared** (DLL incluses), URL épinglée + SHA-256 vérifié dans le workflow | le ffmpeg MSYS2 est compilé sans libdvdnav : pas de `dvdvideo` (constaté au spike) |
| Organisation du code | modules `cfg` par crate ; API publiques inchangées | changement minimal, suit la structure existante |
| API Win32 | `windows-sys` 0.61 (déjà dans `Cargo.lock`), dépendance `cfg(windows)`, features `Win32_Foundation`, `Win32_Security`, `Win32_Storage_FileSystem`, `Win32_System_IO` | `CreateFileW` exige `Win32_Security` |
| `nix` | dépendance `cfg(unix)` dans chaque crate | ne compile pas sous Windows |
| Notifications | toast via `powershell.exe` (WinRT `ToastNotificationManager`), aucune dépendance Rust | `notify-rust` exige Rust 1.89 (> MSRV 1.85) et ajoute ~35 crates |
| Plateformes du code | `cfg(target_os = "linux")` et `cfg(windows)` ; toute autre cible → `compile_error!` explicite dans `discogre-detect` | évite des erreurs de compilation obscures |

Risque juridique : le zip redistribue libdvdcss (comme VLC). Le README et
le LISEZMOI le signalent ; choix assumé du mainteneur. Les composants GPL
(ffmpeg, x264, x265, libcdio…) sont accompagnés de leurs licences et d'un
lien vers les sources MSYS2.

## 3. Modèle de lecteur

Un lecteur Windows est désigné par sa lettre, forme canonique `D:`. C'est la
forme acceptée par `DVDOpen` (libdvdread → libdvdcss ouvre `\\.\D:`), par
`ffmpeg -f dvdvideo -i D:` et par `cd-paranoia -d D:` (libcdio win32, à
confirmer au spike).

- `discogre_detect::normalize_drive(&Path) -> Option<PathBuf>` : `d:`, `D:`,
  `D:\`, `D:/`, `\\.\D:` → `Some("D:")` ; tout le reste → `None`. Pure,
  compilée et testée sur toutes les plateformes.
- `\\.\D:` n'est construit qu'au moment d'ouvrir un handle.
- `std::fs::metadata("D:")` désigne le *répertoire courant du lecteur D*,
  pas le périphérique : `DiscInfo::detect` et `eject` testent « est-ce un
  lecteur ? » **avant** `metadata()`.
- Normalisation à deux niveaux : la CLI normalise `--device` /
  `device.path` ; `DiscInfo::detect` stocke `device_path` normalisé et
  `discogre_cd::read_toc` normalise aussi (appels bibliothèque, TUI).
- Le lecteur s'indique par `-d/--device` (global), comme aujourd'hui :
  `discogre rip -d D:`. Pas de nouvel argument positionnel.

## 4. Détection et contrôle des lecteurs (`discogre-detect`)

```
src/lib.rs            API publique (inchangée) + logique commune
src/status.rs         DriveStatus (sorti de ioctl.rs)
src/drive_path.rs     normalize_drive (toutes plateformes)
src/win_decode.rs     décodage pur des structures Win32 (cfg(any(windows, test)))
src/linux/{mod,ioctl,udev,device}.rs   code actuel déplacé
src/windows/{mod,ioctl}.rs             nouveau
```

Interface interne (`mod sys`) :

```rust
fn is_drive(path: &Path) -> bool;
fn scan() -> Vec<OpticalDrive>;
fn drive_status(path: &Path) -> io::Result<DriveStatus>;
fn probe(path: &Path) -> io::Result<DriveProbe>;   // type, label, taille
fn eject(path: &Path) -> io::Result<()>;
```

| Fonction | Linux (inchangé) | Windows |
|---|---|---|
| `is_drive` | `is_block_device` | `normalize_drive` + `GetDriveTypeW("D:\") == DRIVE_CDROM` |
| `scan` | `/sys/class/block/sr*` | `GetLogicalDrives`, filtre `DRIVE_CDROM`, vendor/model via `IOCTL_STORAGE_QUERY_PROPERTY` |
| `drive_status` | `CDROM_DRIVE_STATUS` | `IOCTL_STORAGE_CHECK_VERIFY2` : succès ou `ERROR_MEDIA_CHANGED` → `Ready` ; `ERROR_NOT_READY` (y compris à l'ouverture du handle) → `NotReady` ; autre → `NoInfo` |
| type de disque | udev puis `CDROM_DISC_STATUS` | profil courant `IOCTL_CDROM_GET_CONFIGURATION` (DVD 0x10–0x1B, 0x2A, 0x2B ; BD 0x40–0x43) ; sinon TOC `IOCTL_CDROM_READ_TOC` : audio → `CdAudio`, mixte → `CdMixed`, données → `DataDisc` |
| label | udev | `GetVolumeInformationW("D:\")` |
| taille | sysfs | `IOCTL_DISK_GET_LENGTH_INFO`, 0 si échec |
| `eject` | `CDROM_LOCKDOOR` + `CDROMEJECT` | handle `GENERIC_READ \| GENERIC_WRITE` (repli `GENERIC_READ`), `IOCTL_STORAGE_MEDIA_REMOVAL` (erreur ignorée) + `IOCTL_STORAGE_EJECT_MEDIA` |

Comportements communs (dans `lib.rs`) :
- `detect_drive` : un échec de `drive_status` autre que `NotFound` /
  `PermissionDenied` donne `NoInfo` et la détection continue (comportement
  Linux actuel conservé).
- Sous Windows, un lecteur `NotReady` (disque en cours de montée en
  vitesse) est réinterrogé jusqu'à 10 s (pas de 1 s) avant de conclure
  `NoDisc`. Linux inchangé.
- `eject` : chemin inexistant → `NotFound` (comme aujourd'hui) ; fichier ou
  dossier → `Ok` sans effet ; lecteur → éjection.

Structures (vérifiées) : `CDROM_TOC` 804 octets, entrées de 8 octets,
`Control` = quartet **bas** de l'octet 1 ; `STORAGE_DEVICE_DESCRIPTOR`
vendor/product aux décalages 12/16 ; `GET_CONFIGURATION_IOCTL_INPUT` =
`Feature: u32`, `RequestType: u32` (1 = CURRENT), `Reserved: [PVOID; 2]`
→ 24 octets en 64 bits ; profil courant aux octets 6–7 (big-endian) de
l'en-tête.

Décodage pur testé partout : `classify_profile(u16) -> Option<DiscType>`,
`classify_toc(audio: usize, data: usize) -> DiscType`,
`toc_counts(&[u8]) -> Option<(usize, usize)>`,
`descriptor_strings(&[u8]) -> (String, String)`.

Erreur `Permission` : message Linux inchangé ; Windows : « le lecteur est
peut-être utilisé par une autre application ».

## 5. CD (`discogre-cd`)

- `device.rs` → `device/linux.rs` (actuel) + `device/windows.rs` +
  `device/win_toc.rs` (pur, `cfg(any(windows, test))`).
- `win_toc::parse(&[u8]) -> Result<Toc, CdError>` : MSF → LBA
  `(M×60 + S)×75 + F − 150`, piste de données si `Control & 0x04`,
  lead-out `0xAA` obligatoire, alimente `Toc::from_offsets`.
- `cd-paranoia` est lancé avec `current_dir(<dossier de travail>)` et un nom
  de fichier de sortie **relatif** (`03.wav`), sur toutes les plateformes :
  un `main` ANSI sous Windows ne reçoit pas correctement un chemin hors page
  de code (nom d'utilisateur accentué dans `%LOCALAPPDATA%`).

## 6. Processus externes (`discogre-process`)

- `pub fn command(program: &str) -> Command` résout via `which` ; tous les
  lancements de `ffmpeg`, `ffprobe`, `flac`, `metaflac`, `cd-paranoia`
  passent par elle.
- `which` : d'abord le dossier de `current_exe()`, puis le `PATH`.
  Windows : un nom sans extension n'est **jamais** accepté tel quel ; on
  essaie, dans l'ordre de `PATHEXT`, ses seules extensions `.exe` et `.com`
  (casse ignorée ; défaut `.COM;.EXE`) — `.bat`/`.cmd` passeraient par
  `cmd.exe`, `.vbs`/`.js` ne sont pas exécutables. Un nom qui a déjà une
  extension est accepté tel quel. Unix : inchangé (bit
  exécutable), plus la recherche à côté de l'exe.
- Annulation : Unix inchangé (SIGTERM puis SIGKILL) ; Windows :
  `child.kill()` (`TerminateProcess`). Les outils sont lancés directement
  (jamais via `cmd /C`), donc pas de petit-fils qui garderait les tubes.
- `config --edit` : éditeur par défaut `notepad` sous Windows, `nano`
  ailleurs (`$EDITOR` prioritaire).

## 7. Système de fichiers et configuration

- **Espace libre** : `statvfs` (Unix) / `GetDiskFreeSpaceExW` (Windows).
  Remontée au premier ancêtre existant ; sous Windows, si aucun ancêtre
  n'existe (lecteur absent), erreur `NotFound` au lieu de retomber sur `/`.
- **Déplacement inter-volumes** : `e.kind() == io::ErrorKind::CrossesDevices`
  (stable depuis 1.85 = MSRV), supprime l'usage de `nix`.
- **Dossiers** sous Windows : config `%APPDATA%\discogre\config.toml` ;
  `~` = `%USERPROFILE%` ; `temp_dir` par défaut
  `%LOCALAPPDATA%\discogre\cache` ; `output_dir` `~/Rips` inchangé ;
  `aacs_keydb_path` `%APPDATA%\aacs\KEYDB.cfg` ; `XDG_CONFIG_HOME` ignoré.
- **Lecteur par défaut** : `device.path` = `/dev/sr0` sous Linux, `""` sous
  Windows (= premier lecteur de `OpticalDrive::scan()`). Résolution
  **paresseuse** : seules les commandes qui ont besoin d'un lecteur la
  déclenchent (`drives`, `doctor`, `config` fonctionnent sans lecteur).
  Aucun lecteur → message « aucun lecteur optique détecté ; précisez
  --device » et code de sortie `NO_DISC` (3). La TUI démarre quand même,
  sans lecteur, et permet d'ouvrir une ISO.
- **VAAPI** : `EncoderBackend` n'a que `Software` (défaut) et `Vaapi`.
  Sous Windows, `vaapi_device` par défaut `""` et `encoder = "vaapi"` est
  refusé par `validate()` (donc aussi via le profil intégré `gpu`, car
  `resolve()` revalide). Le profil `gpu` est masqué de la TUI sous Windows.
- **Rescue** : `rescue.auto_rescue = true` refusé par `validate()` sous
  Windows (« non pris en charge sous Windows »).
- **Nommage** (Windows uniquement, pour ne pas renommer les rips Linux) :
  étape finale appliquée à chaque composant **après** troncature :
  suppression des points et espaces finaux, suffixe `_` sur les noms
  réservés (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`,
  insensible à la casse, avec ou sans extension). Fonction pure
  `windows_safe(&str) -> String`, testée partout, appelée si `cfg!(windows)`.

## 8. DVD (`discogre-dvd`)

- `reader.rs` : Unix → `OsStrExt::as_bytes` (inchangé) ; Windows →
  `path.to_str()` (UTF-8, converti en UTF-16 par libdvdread ≥ 6.1), erreur
  `DvdError::Open` si non UTF-8.
- `geometry.rs` : sous Windows, `Geometry::probe` renvoie `None` pour un
  lecteur (`File::open("D:")` ouvre un répertoire) : pas de nombre total de
  secteurs ni de couche, carte du disque dégradée. Limitation documentée.
  `parse_physical` passe en `cfg(any(target_os = "linux", test))`.
- Message `map_extract_error` (libdvdcss manquante) : conseils Windows
  (« libdvdcss-2.dll absente du dossier de discogre ») sous Windows.
- `libdvdread-sys/build.rs` : message MSYS2 ; `DISCOGRE_FFI_NO_LINK=1`
  n'émet aucune directive de liaison (vérification croisée depuis Linux).

## 9. TUI (`discogre-tui`)

`StderrRedirect` Windows : `libc::open_osfhandle` + `libc::dup(2)` +
`libc::dup2(fd, 2)` ; restauration par `dup2(saved, 2)` au `Drop`. Pas de
`SetStdHandle` : sous une console, `_dup2` de l'UCRT met déjà à jour le
handle standard. Tous les fd sont fermés sur chaque chemin d'échec.

## 10. Notifications

Windows : `powershell.exe -NoProfile -NonInteractive -Command <script>`,
lancé avec `CREATE_NO_WINDOW` (`CommandExt::creation_flags(0x0800_0000)`).
Pas de `-WindowStyle Hidden` : l'enfant partagerait la console de
l'utilisateur et la masquerait. Titre et corps passés par variables d'environnement
(`DISCOGRE_TOAST_TITLE`, `DISCOGRE_TOAST_BODY`), jamais interpolés dans le
script. Toast sous l'AppID de Windows PowerShell. Erreur → `debug`, sans
effet sur le rip. Linux inchangé (`notify-send`). Webhook inchangé.

## 11. `discogre doctor`

- Conseils d'installation : `Vec<(&'static str, String)>` ; Linux →
  Arch/Debian/Fedora (inchangé) ; Windows → « inclus dans l'archive
  discogre ; sinon MSYS2 : `pacman -S mingw-w64-ucrt-x86_64-<paquet>` ».
- libdvdcss sous Windows : `libdvdcss-2.dll` à côté de l'exe ou dans le
  `PATH`. `ldconfig`/`/usr/lib` : `cfg(unix)`.

## 12. Build, CI et release

- `.gitattributes` : `*.sh text eol=lf` (les runners Windows ont
  `core.autocrlf=true`).
- **Vérification croisée** (Linux, rapide) : `DISCOGRE_FFI_NO_LINK=1 cargo
  clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D
  warnings`.
- **CI Windows** : job `windows` (`windows-2025`, `msys2/setup-msys2`
  UCRT64, paquets `mingw-w64-ucrt-x86_64-{rust,pkgconf,libdvdread,
  libdvdcss,ffmpeg,flac,libcdio-paranoia}`), clippy `-D warnings` + tests.
  Ajouté tôt en `continue-on-error: true`, rendu bloquant quand le
  workspace compile.
- **Spike** : workflow déclenché par `push` sur la branche de travail
  (`workflow_dispatch` exige le fichier sur `main`).
- **Release** : `packaging/windows/bundle.sh` (exe, outils,
  `libdvdcss-2.dll`, fermeture `ldd` des DLL `/ucrt64/bin`, licences
  `/ucrt64/share/licenses/<paquet>`, `SOURCES.txt`, README, LICENSE,
  CHANGELOG, `LISEZMOI-Windows.txt`) →
  `discogre-<v>-windows-x86_64.zip` + `.sha256`. Contrôle de fumée pwsh
  avec vérification explicite de `$LASTEXITCODE` après chaque exe et de la
  présence de `dvdvideo`.

## 13. Documentation

README FR/EN : section « Windows » (zip, Windows Terminal, `discogre
drives`, `discogre rip -d D:`, config, SmartScreen, libdvdcss,
limitations : pas d'encodage matériel, pas de géométrie DVD, pas de
rescue). CONTRIBUTING : build MSYS2 et vérification croisée. CHANGELOG.

## 14. Tests

- Fonctions pures (normalisation, décodages, `windows_safe`, `candidates`)
  : tests unitaires exécutés sur Linux et Windows.
- Appels Win32 : CI Windows sans lecteur (`scan()` sans panique,
  `drive_status("Q:")` en erreur, `which("cmd")`, annulation d'un
  `powershell -Command Start-Sleep 30`).
- Tests de bout en bout existants (`cd_image`) : exécutés sous Windows.
- Validation manuelle sur matériel avant release, consignée dans la PR.

## 15. Risques

| Risque | Parade |
|---|---|
| ffmpeg MSYS2 sans `dvdvideo`, ou libdvdcss non chargée | spike tâche 1 ; repli ffmpeg statique GPL tiers |
| Taille du zip | mesurée au spike ; seuil 250 Mo, sinon ffmpeg statique |
| `cd-paranoia -d D:` refusé | spike + validation matérielle ; repli `\\.\D:` |
| `GET_CONFIGURATION` refusé par un pilote | repli TOC déjà prévu ; un DVD est alors `DataDisc` puis confirmé par `discogre-dvd` |
| Éjection refusée en lecture seule | handle lecture+écriture, repli lecture |
| SmartScreen / antivirus | documenté |
