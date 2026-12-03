# discogre

<p align="center">
  <img src="assets/mascotte/apercus/victoire.gif" alt="L'ogre, mascotte de discogre, saute de joie" width="128">
</p>

**Dévore vos disques.** Rip de DVD vidéo et de CD audio sous Linux et Windows,
en ligne de commande ou en interface texte : insérez un disque, lancez
`discogre rip`, récupérez un fichier propre, nommé et tagué.

[![CI](https://github.com/lionrayonnant/discogre/actions/workflows/ci.yml/badge.svg)](https://github.com/lionrayonnant/discogre/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/lionrayonnant/discogre)](https://github.com/lionrayonnant/discogre/releases)
[![Licence : GPL-3.0-or-later](https://img.shields.io/badge/Licence-GPL--3.0--or--later-blue.svg)](LICENSE)

> 🇬🇧 [English version](README.en.md)

- **DVD** → MKV H.265 du film (titre principal détecté, même sur les DVD à
  playlists piégées), toutes les pistes audio et sous-titres, chapitres,
  désentrelacement automatique.
- **CD audio** → un FLAC par piste, tags MusicBrainz, pochette, cue sheet,
  vérification AccurateRip et journal de rip.

## L'ogre, mascotte du projet

<p align="center">
  <img src="assets/mascotte/apercus/idle.gif" alt="idle" width="96">
  <img src="assets/mascotte/apercus/manger.gif" alt="manger (extraction)" width="96">
  <img src="assets/mascotte/apercus/encoder.gif" alt="encoder (encodage)" width="96">
  <img src="assets/mascotte/apercus/victoire.gif" alt="victoire" width="96">
</p>

L'ogre réagit à chaque étape du rip dans la TUI : il réclame le disque
(`affame`), le croque pendant l'extraction (`manger`), le digère pendant
l'encodage (`encoder`), saute de joie à la fin (`victoire`), s'endort quand
on l'oublie (`dormir`). Désactivable via `general.mascot = false`.

<p align="center">
  <img src="assets/mascotte/apercus/affame.gif" alt="affamé" width="80">
  <img src="assets/mascotte/apercus/course.gif" alt="course" width="80">
  <img src="assets/mascotte/apercus/dormir.gif" alt="dort" width="80">
  <img src="assets/mascotte/apercus/erreur.gif" alt="erreur" width="80">
  <img src="assets/mascotte/apercus/colere.gif" alt="colère" width="80">
  <img src="assets/mascotte/apercus/surpris.gif" alt="surpris" width="80">
</p>


## Installation

### Dépendances

| Outil | Rôle | Arch | Debian / Ubuntu | Fedora |
|---|---|---|---|---|
| ffmpeg ≥ 9.0 (avec `dvdvideo`) | remux et encodage | `ffmpeg` | `ffmpeg` | `ffmpeg` (RPM Fusion) |
| libdvdread ≥ 6.1 | lecture des DVD | `libdvdread` | `libdvdread-dev` | `libdvdread-devel` |
| libdvdcss | DVD chiffrés (CSS) | `libdvdcss` | `libdvd-pkg`¹ | `libdvdcss` (RPM Fusion tainted) |
| cd-paranoia | extraction CD | `libcdio-paranoia` | `cd-paranoia` | `libcdio-paranoia` |
| flac | encodage CD | `flac` | `flac` | `flac` |

¹ puis `sudo dpkg-reconfigure libdvd-pkg`.

`discogre doctor` vérifie tout et indique ce qui manque.

### Binaires précompilés (recommandé)

À chaque tag `v*`, le workflow [release](.github/workflows/release.yml) publie
un binaire Linux x86_64 (tarball) et une archive Windows x86_64 (zip), chacun
avec sa somme SHA-256, sur la page
[Releases](https://github.com/lionrayonnant/discogre/releases). Sous Linux :

```sh
version=0.1.0
curl -LO "https://github.com/lionrayonnant/discogre/releases/download/v${version}/discogre-${version}-linux-x86_64.tar.gz"
curl -LO "https://github.com/lionrayonnant/discogre/releases/download/v${version}/discogre-${version}-linux-x86_64.tar.gz.sha256"
sha256sum -c "discogre-${version}-linux-x86_64.tar.gz.sha256"
tar -xzf "discogre-${version}-linux-x86_64.tar.gz"
sudo install -m755 "discogre-${version}-linux-x86_64/discogre" /usr/local/bin/
```

### Arch Linux

Un paquet AUR (`discogre`) sera soumis dès que les inscriptions sur l'AUR
rouvriront (elles sont temporairement suspendues). En attendant, utilisez les
binaires précompilés ci-dessus. Le PKGBUILD est maintenu dans ce dépôt :
[packaging/arch/PKGBUILD](packaging/arch/PKGBUILD).

### Windows

Dézipper l'archive `discogre-<version>-windows-x86_64.zip` (page
[Releases](https://github.com/lionrayonnant/discogre/releases)) n'importe où :
elle contient `discogre.exe`, les outils (`ffmpeg`, `ffprobe`, `flac`,
`metaflac`, `cd-paranoia`) et `libdvdcss`. Ouvrir **Windows Terminal** dans le
dossier dézippé et lancer :

```powershell
.\discogre.exe drives      # lecteurs optiques détectés (lettres)
.\discogre.exe rip -d D:   # rip du disque du lecteur D:
.\discogre.exe tui         # interface interactive
```

Le lecteur s'indique par l'option globale `-d`/`--device` ; sans `-d`, le
premier lecteur optique détecté est utilisé. La configuration est dans
`%APPDATA%\discogre\config.toml` (dossiers temporaires dans
`%LOCALAPPDATA%\discogre\cache`) ; `discogre config --edit` l'ouvre dans
Notepad.

- **SmartScreen** : l'exécutable n'étant pas signé, Windows peut afficher une
  alerte (« Autres informations » → « Exécuter quand même »).
- **libdvdcss** : le contournement CSS des DVD chiffrés est inclus
  (`libdvdcss-2.dll`) ; vérifiez la légalité de ce contournement dans votre
  pays. Les licences des composants tiers sont dans `licences\`.
- **Lecture rapide** : libdvdread lit le lecteur secteur par secteur (vers
  1x) ; un DVD non chiffré est donc d'abord copié en image ISO par blocs de
  1 Mo, puis extrait depuis le disque dur (`[dvd] copy_to_image`, activé par
  défaut sous Windows).
- **Encodage matériel** : NVENC sur carte NVIDIA (profil `nvenc`) ; VAAPI
  (profil `gpu`) est refusé.
- **Limitations** : pas de géométrie DVD (carte du disque réduite en TUI) et
  pas de rescue (`discogre-rescue` non pris en charge).

### Compilation depuis les sources

```sh
cargo install --git https://github.com/lionrayonnant/discogre
# ou depuis un clone du dépôt :
cargo install --path crates/discogre-cli
```

### Accès au lecteur

Votre utilisateur doit pouvoir lire `/dev/sr0` :

```sh
ls -l /dev/sr0          # groupe propriétaire : souvent « optical » ou « cdrom »
sudo usermod -aG optical "$USER"   # puis se reconnecter
```

## Utilisation

```sh
discogre                 # lecteurs détectés
discogre info            # contenu du disque (titres DVD, pistes CD)
discogre rip             # rip complet avec les réglages par défaut
discogre tui             # interface interactive
discogre watch           # rip automatique de chaque disque inséré
```

Options utiles :

```sh
discogre rip --title 3            # DVD : forcer un titre
discogre rip --tracks 1,3-5       # CD : sélection de pistes
discogre rip --profile rapide     # H.264 crf 22 veryfast
discogre rip --profile gpu        # AV1 encodé sur le GPU (VAAPI), ~10× plus rapide
discogre rip --profile nvenc      # H.265 encodé sur un GPU NVIDIA (NVENC)
discogre rip --profile archive    # DVD : copie sans ré-encodage (MPEG-2 d'origine)
discogre rip --output ~/Films --no-eject
discogre --device film.iso info   # une image ISO ou un dossier VIDEO_TS
discogre watch --poll 10          # scrutation toutes les 10 s (défaut 5 s)
discogre -v rip                   # détails (choix du titre, désentrelacement…)
```

Codes de sortie : `0` succès, `1` erreur, `2` usage, `3` aucun disque,
`4` dépendance manquante, `130` annulé (Ctrl-C ; un second Ctrl-C force l'arrêt).

### Interface TUI

`discogre tui` : choisissez la source, puis
- **DVD** : titre (★ = choix automatique), pistes audio et sous-titres à garder
  (`Tab` change de panneau, `Espace` coche), `p` change de profil ;
- **CD** : édition MusicBrainz (`m`), pistes, titres modifiables (`e` piste,
  `a` album, `A` artiste) ;
- pendant l'extraction d'un DVD, le disque est dessiné vu de dessus : la
  lecture du titre y progresse anneau par anneau (couches 0 et 1 côte à côte
  sur un double couche si le terminal fait au moins ~130 colonnes) ;
- `Entrée` lance le rip, `c` l'annule, `Échap` revient à l'accueil sans
  l'interrompre : dès la fin de l'extraction (disque éjecté), on peut insérer
  le disque suivant et le lancer. Les rips en cours sont listés sur l'accueil
  (`Tab` pour y naviguer, `Entrée` ouvre, `d` retire un rip terminé) ;
  `general.parallel_encodes` (1 par défaut, 0 = sans limite) fixe le nombre
  d'encodages simultanés, les suivants attendent leur tour ;
- les messages des outils sont écrits dans `~/.cache/discogre/tui.log`.
- l'ogre, mascotte du projet, réagit à ce qui se passe : il réclame le disque,
  le croque pendant l'extraction, le digère pendant l'encodage, saute de joie
  à la fin, s'endort quand on l'oublie. Il s'affiche s'il reste de la place à
  droite (terminal en couleurs 24 bits) ; `general.mascot = false` le masque.

## Configuration

`discogre config --init` crée `~/.config/discogre/config.toml` ;
`discogre config --edit` l'ouvre dans `$EDITOR`. Extrait :

```toml
[general]
output_dir = "~/Rips"
temp_dir = "~/.cache/discogre"   # ~8 Go libres pour un DVD
auto_eject = true
parallel_encodes = 1             # TUI : encodages simultanés (0 = sans limite)
mascot = true                    # TUI : ogre animé
default_profile = "standard"
preferred_languages = ["fr", "en"]  # choix de la piste audio et des sous-titres par défaut

[dvd]
codec = "h265"        # h265 | h264 | av1 | copy
crf = 20              # en vaapi : QP (h264/h265) ou qindex/4 (av1) ; en nvenc : -cq
encoder = "software"  # software | vaapi (GPU AMD/Intel) | nvenc (GPU NVIDIA), voir `discogre doctor`
vaapi_device = "/dev/dri/renderD128"
speed = "medium"      # ultrafast … veryslow
ten_bit = false
container = "mkv"     # mkv | mp4 (pas de sous-titres DVD en mp4)
naming = "{title} ({year})/{title} ({year})"

[cd]
format = "flac"       # flac | opus
read_offset = 6       # offset de lecture de votre lecteur (voir ci-dessous)
paranoia_mode = "full"
naming = "{artist}/{album}/{track:02} - {title}"

[metadata]
tmdb_api_key = ""     # facultatif : nom et année du film, poster

[notifications]
desktop = true        # notification bureau à la fin d'un rip (notify-send ; toast sous Windows)
webhook_url = ""      # POST JSON à la fin d'un rip, ex. https://…/hook

[profiles.ma-qualite]
codec = "av1"
crf = 28
ten_bit = true
```

### Offset de lecture (CD)

Pour que les sommes AccurateRip correspondent, renseignez `cd.read_offset` :
cherchez le modèle de votre lecteur (`discogre drives`) dans la
[base des offsets AccurateRip](http://www.accuraterip.com/driveoffsets.htm).

## FAQ

**Le mauvais titre DVD a été choisi.** Certains DVD contiennent des dizaines
de titres leurres de même durée. discogre retient celui qui lit le disque dans
l'ordre et le plus de données ; vérifiez avec `discogre info` et forcez avec
`--title N`. Signalez le disque dans une issue avec la sortie de
`cargo run -p discogre-dvd --example dvd_dump -- /dev/sr0`.

**« DVD chiffré illisible ».** Installez libdvdcss (voir le tableau).

**Le rip échoue : où sont les fichiers ?** En cas d'échec ou d'annulation,
le dossier temporaire (`~/.cache/discogre/job-…`) est conservé et son chemin
affiché ; supprimez-le une fois inutile.

## Développement

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Architecture et choix techniques : [docs/specs/2026-11-17-v1-design.md](docs/specs/2026-11-17-v1-design.md).

Contribuer : [CONTRIBUTING.md](CONTRIBUTING.md) · Code de conduite : [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · Historique : [CHANGELOG.md](CHANGELOG.md)

Licence : GPL-3.0-or-later.
