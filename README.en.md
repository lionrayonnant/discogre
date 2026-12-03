# discogre

<p align="center">
  <img src="assets/mascotte/apercus/victoire.gif" alt="The ogre, discogre's mascot, jumping for joy" width="128">
</p>

**Devours your discs.** Rips video DVDs and audio CDs on Linux and Windows,
from the command line or a text interface: insert a disc, run `discogre rip`,
get a clean, named and tagged file.

[![CI](https://github.com/lionrayonnant/discogre/actions/workflows/ci.yml/badge.svg)](https://github.com/lionrayonnant/discogre/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/lionrayonnant/discogre)](https://github.com/lionrayonnant/discogre/releases)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)

- **DVD** → H.265 MKV of the main title (auto-detected, even on DVDs with
  decoy playlists), all audio tracks and subtitles, chapters, automatic
  deinterlacing.
- **Audio CD** → one FLAC per track, MusicBrainz tags, cover art, cue sheet,
  AccurateRip verification and rip log.

> 🇫🇷 [Version française](README.md)

## The ogre, project mascot

<p align="center">
  <img src="assets/mascotte/apercus/idle.gif" alt="idle" width="96">
  <img src="assets/mascotte/apercus/manger.gif" alt="eating (extraction)" width="96">
  <img src="assets/mascotte/apercus/encoder.gif" alt="encoding" width="96">
  <img src="assets/mascotte/apercus/victoire.gif" alt="victory" width="96">
</p>

The ogre reacts to every rip stage in the TUI: it demands the disc
(`affame`), crunches it during extraction (`manger`), digests it during
encoding (`encoder`), jumps for joy at the end (`victoire`), falls asleep
when forgotten (`dormir`). Disable with `general.mascot = false`.

<p align="center">
  <img src="assets/mascotte/apercus/affame.gif" alt="starving" width="80">
  <img src="assets/mascotte/apercus/course.gif" alt="running" width="80">
  <img src="assets/mascotte/apercus/dormir.gif" alt="sleeping" width="80">
  <img src="assets/mascotte/apercus/erreur.gif" alt="error" width="80">
  <img src="assets/mascotte/apercus/colere.gif" alt="angry" width="80">
  <img src="assets/mascotte/apercus/surpris.gif" alt="surprised" width="80">
</p>


## Installation

### Dependencies

| Tool | Role | Arch | Debian / Ubuntu | Fedora |
|---|---|---|---|---|
| ffmpeg ≥ 9.0 (with `dvdvideo`) | remux and encode | `ffmpeg` | `ffmpeg` | `ffmpeg` (RPM Fusion) |
| libdvdread ≥ 6.1 | DVD reading | `libdvdread` | `libdvdread-dev` | `libdvdread-devel` |
| libdvdcss | encrypted DVDs (CSS) | `libdvdcss` | `libdvd-pkg`¹ | `libdvdcss` (RPM Fusion tainted) |
| cd-paranoia | CD extraction | `libcdio-paranoia` | `cd-paranoia` | `libcdio-paranoia` |
| flac | CD encoding | `flac` | `flac` | `flac` |

¹ then `sudo dpkg-reconfigure libdvd-pkg`.

`discogre doctor` checks everything and tells you what's missing.

### Prebuilt binaries (recommended)

On every `v*` tag, the [release](.github/workflows/release.yml) workflow
publishes a Linux x86_64 binary (tarball) and a Windows x86_64 archive (zip),
each with its SHA-256 checksum, on the
[Releases](https://github.com/lionrayonnant/discogre/releases) page. On Linux:

```sh
version=0.1.0
curl -LO "https://github.com/lionrayonnant/discogre/releases/download/v${version}/discogre-${version}-linux-x86_64.tar.gz"
curl -LO "https://github.com/lionrayonnant/discogre/releases/download/v${version}/discogre-${version}-linux-x86_64.tar.gz.sha256"
sha256sum -c "discogre-${version}-linux-x86_64.tar.gz.sha256"
tar -xzf "discogre-${version}-linux-x86_64.tar.gz"
sudo install -m755 "discogre-${version}-linux-x86_64/discogre" /usr/local/bin/
```

### Arch Linux

An AUR package (`discogre`) will be submitted as soon as AUR registrations
reopen (they are temporarily suspended). Until then, use the prebuilt
binaries above. The PKGBUILD is maintained in this repo:
[packaging/arch/PKGBUILD](packaging/arch/PKGBUILD).

### Windows

Unzip `discogre-<version>-windows-x86_64.zip` (from the
[Releases](https://github.com/lionrayonnant/discogre/releases) page) anywhere:
it contains `discogre.exe`, the tools (`ffmpeg`, `ffprobe`, `flac`,
`metaflac`, `cd-paranoia`) and `libdvdcss`. Open **Windows Terminal** in the
extracted folder and run:

```powershell
.\discogre.exe drives      # detected optical drives (drive letters)
.\discogre.exe rip -d D:   # rip the disc in drive D:
.\discogre.exe tui         # interactive interface
```

The drive is given with the global `-d`/`--device` option; without `-d`, the
first detected optical drive is used. Configuration lives in
`%APPDATA%\discogre\config.toml` (temp folders in
`%LOCALAPPDATA%\discogre\cache`); `discogre config --edit` opens it in Notepad.

- **SmartScreen**: the executable is unsigned, so Windows may show a warning
  ("More info" → "Run anyway").
- **libdvdcss**: CSS circumvention for encrypted DVDs is included
  (`libdvdcss-2.dll`); check whether this circumvention is legal in your
  country. Third-party component licenses are in `licences\`.
- **Fast reads**: libdvdread reads the drive one sector at a time (about
  1x); an unencrypted DVD is therefore first copied to an ISO image in 1 MB
  blocks, then extracted from the hard disk (`[dvd] copy_to_image`, on by
  default on Windows).
- **Hardware encoding**: NVENC on NVIDIA cards (`nvenc` profile); VAAPI
  (`gpu` profile) is rejected.
- **Limitations**: no DVD geometry (reduced disc map in the TUI) and no rescue
  (`discogre-rescue` is not supported).

### Build from source

```sh
cargo install --git https://github.com/lionrayonnant/discogre
# or from a clone of the repo:
cargo install --path crates/discogre-cli
```

### Drive access

Your user must be able to read `/dev/sr0`:

```sh
ls -l /dev/sr0          # owning group: usually "optical" or "cdrom"
sudo usermod -aG optical "$USER"   # then log out and back in
```

## Usage

```sh
discogre                 # detected drives
discogre info            # disc contents (DVD titles, CD tracks)
discogre rip             # full rip with default settings
discogre tui             # interactive interface
discogre watch           # auto-rip every inserted disc
```

Useful options:

```sh
discogre rip --title 3            # DVD: force a title
discogre rip --tracks 1,3-5       # CD: track selection
discogre rip --profile rapide     # H.264 crf 22 veryfast
discogre rip --profile gpu        # AV1 GPU-encoded (VAAPI), ~10× faster
discogre rip --profile nvenc      # H.265 encoded on an NVIDIA GPU (NVENC)
discogre rip --profile archive    # DVD: copy without re-encoding (original MPEG-2)
discogre rip --output ~/Films --no-eject
discogre --device film.iso info   # an ISO image or a VIDEO_TS folder
discogre watch --poll 10          # poll every 10 s (default 5 s)
discogre -v rip                   # details (title choice, deinterlacing…)
```

Exit codes: `0` success, `1` error, `2` usage, `3` no disc,
`4` missing dependency, `130` cancelled (Ctrl-C; a second Ctrl-C forces quit).

### TUI interface

`discogre tui`: pick the source, then
- **DVD**: title (★ = automatic choice), audio tracks and subtitles to keep
  (`Tab` switches panel, `Space` toggles), `p` changes profile;
- **CD**: MusicBrainz release (`m`), tracks, editable titles (`e` track,
  `a` album, `A` artist);
- during DVD extraction, the disc is drawn from above: title playback
  progresses ring by ring (layers 0 and 1 side by side on dual-layer if the
  terminal is at least ~130 columns wide);
- `Enter` starts the rip, `c` cancels, `Esc` goes back to home without
  interrupting it: once extraction is done (disc ejected), you can insert the
  next disc and start it. Running rips are listed on the home screen (`Tab`
  to navigate, `Enter` opens, `d` removes a finished rip);
  `general.parallel_encodes` (1 by default, 0 = unlimited) sets the number of
  simultaneous encodes, the rest wait their turn;
- tool messages are written to `~/.cache/discogre/tui.log`;
- the ogre, project mascot, reacts to what's happening: it demands the disc,
  crunches it during extraction, digests it during encoding, jumps for joy at
  the end, falls asleep when forgotten. It shows if there's room on the right
  (24-bit color terminal); `general.mascot = false` hides it.

## Configuration

`discogre config --init` creates `~/.config/discogre/config.toml`;
`discogre config --edit` opens it in `$EDITOR`. Excerpt:

```toml
[general]
output_dir = "~/Rips"
temp_dir = "~/.cache/discogre"   # ~8 GB free for a DVD
auto_eject = true
parallel_encodes = 1             # TUI: simultaneous encodes (0 = unlimited)
mascot = true                    # TUI: animated ogre
default_profile = "standard"
preferred_languages = ["fr", "en"]  # default audio track and subtitle selection

[dvd]
codec = "h265"        # h265 | h264 | av1 | copy
crf = 20              # in vaapi: QP (h264/h265) or qindex/4 (av1); in nvenc: -cq
encoder = "software"  # software | vaapi (AMD/Intel GPU) | nvenc (NVIDIA GPU), see `discogre doctor`
vaapi_device = "/dev/dri/renderD128"
speed = "medium"      # ultrafast … veryslow
ten_bit = false
container = "mkv"     # mkv | mp4 (no DVD subtitles in mp4)
naming = "{title} ({year})/{title} ({year})"

[cd]
format = "flac"       # flac | opus
read_offset = 6       # your drive's read offset (see below)
paranoia_mode = "full"
naming = "{artist}/{album}/{track:02} - {title}"

[metadata]
tmdb_api_key = ""     # optional: movie name and year, poster

[notifications]
desktop = true        # desktop notification at the end of a rip (notify-send; toast on Windows)
webhook_url = ""      # POST JSON at the end of a rip, e.g. https://…/hook

[profiles.my-quality]
codec = "av1"
crf = 28
ten_bit = true
```

### Read offset (CD)

For AccurateRip checksums to match, set `cd.read_offset`: look up your drive
model (`discogre drives`) in the
[AccurateRip drive offset database](http://www.accuraterip.com/driveoffsets.htm).

## FAQ

**The wrong DVD title was picked.** Some DVDs contain dozens of decoy titles
of similar length. discogre picks the one that reads the disc in order and
the most data; check with `discogre info` and force with `--title N`. Report
the disc in an issue with the output of
`cargo run -p discogre-dvd --example dvd_dump -- /dev/sr0`.

**"Encrypted DVD unreadable".** Install libdvdcss (see the table).

**The rip failed: where are the files?** On failure or cancellation, the
temporary folder (`~/.cache/discogre/job-…`) is kept and its path displayed;
delete it once useless.

## Development

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Architecture and technical choices: [docs/specs/2026-11-17-v1-design.md](docs/specs/2026-11-17-v1-design.md) (French).

Contributing: [CONTRIBUTING.md](CONTRIBUTING.md) · Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · Changelog: [CHANGELOG.md](CHANGELOG.md)

License: GPL-3.0-or-later.
