#!/usr/bin/env bash
# Assemble l'archive Windows tout-en-un (à lancer dans MSYS2 UCRT64).
# Usage : bundle.sh <version> <dossier bin du zip ffmpeg BtbN>
# Variable facultative : FFMPEG_BTBN_URL (URL du zip BtbN, pour SOURCES.txt).
set -euo pipefail
version="$1"
btbn_bin="$2"
name="discogre-${version}-windows-x86_64"
out="dist/${name}"
rm -rf "$out" && mkdir -p "$out/licences"

# Outils MSYS2 (le ffmpeg MSYS2 n'a pas de démuxeur dvdvideo : voir plus bas).
tools=(flac metaflac cd-paranoia)
cp target/release/discogre.exe "$out/"
for t in "${tools[@]}"; do cp "/ucrt64/bin/$t.exe" "$out/"; done
# Chargée dynamiquement par libdvdread (LoadLibrary) : invisible pour ldd.
cp /ucrt64/bin/libdvdcss-2.dll "$out/"

# Fermeture transitive des DLL MSYS2 (copie unique, compatible set -e ; un
# ldd en échec ne doit pas avorter le pipeline sous pipefail).
# Faite avant la copie de BtbN : ne porte que sur discogre.exe et les fichiers MSYS2.
for exe in "$out"/*.exe "$out"/*.dll; do ldd "$exe" || true; done \
  | awk '$3 ~ /^\/ucrt64\// {print $3}' | sort -u \
  | while read -r dll; do
      [ -e "$out/$(basename "$dll")" ] || cp "$dll" "$out/"
    done

# Licences tierces et sources (GPL) : paquet propriétaire de chaque fichier copié.
for f in "$out"/*.exe "$out"/*.dll; do
  [ "$(basename "$f")" = discogre.exe ] && continue
  pacman -Qoq "/ucrt64/bin/$(basename "$f")" 2>/dev/null || true
done | sort -u > "$out/licences/paquets.txt"
while read -r pkg; do
  base="${pkg#mingw-w64-ucrt-x86_64-}"
  if [ -d "/ucrt64/share/licenses/$base" ]; then
    cp -r "/ucrt64/share/licenses/$base" "$out/licences/"
  else
    # Paquet sans dossier de licence (ex. libcdio, GPL-3.0-or-later) : on consigne
    # la licence déclarée ; le texte de la GPL-3.0 est LICENSE à la racine.
    lic="$(pacman -Qi "$pkg" | sed -n 's/^Licen[cs]es *: *//p')"
    echo "$pkg : $lic (texte GPL-3.0 : ../LICENSE)" >> "$out/licences/AUTRES-LICENCES.txt"
  fi
  ver="$(pacman -Q "$pkg" | cut -d' ' -f2)"
  echo "$pkg $ver https://packages.msys2.org/packages/$pkg (sources : https://github.com/msys2/MINGW-packages)"
done < "$out/licences/paquets.txt" > "$out/licences/SOURCES.txt"

# ffmpeg/ffprobe BtbN « GPL shared » (dvdvideo inclus) et leurs DLL, sans ffplay.
for f in "$btbn_bin"/ffmpeg.exe "$btbn_bin"/ffprobe.exe "$btbn_bin"/*.dll; do
  if [ -e "$out/$(basename "$f")" ]; then
    echo "conflit de nom entre MSYS2 et BtbN : $(basename "$f")" >&2
    exit 1
  fi
  cp "$f" "$out/"
done
mkdir -p "$out/licences/ffmpeg-btbn"
cp "$btbn_bin/../LICENSE.txt" "$out/licences/ffmpeg-btbn/"
btbn_dir="$(basename "$(cd "$btbn_bin/.." && pwd)")"
# Source correspondante (GPL) : commit FFmpeg exact, tiré du nom du dossier
# (ffmpeg-n9.1-7-gb19b76de55-win64-…), et recettes BtbN au tag autobuild.
ffmpeg_commit="$(printf '%s\n' "$btbn_dir" | sed -n 's/.*-g\([0-9a-f]\{7,\}\)-.*/\1/p')"
if [ -z "$ffmpeg_commit" ]; then
  echo "commit FFmpeg introuvable dans le nom « $btbn_dir »" >&2
  exit 1
fi
btbn_tag="$(printf '%s\n' "${FFMPEG_BTBN_URL:-}" | sed -n 's|.*/releases/download/\([^/]*\)/.*|\1|p')"
if [ -n "$btbn_tag" ]; then
  recipes="https://github.com/BtbN/FFmpeg-Builds/tree/${btbn_tag}"
else
  echo "avertissement : FFMPEG_BTBN_URL absente, tag autobuild BtbN non épinglé" >&2
  recipes="https://github.com/BtbN/FFmpeg-Builds"
fi
{
  echo "ffmpeg (BtbN ${btbn_dir}) ${FFMPEG_BTBN_URL:-https://github.com/BtbN/FFmpeg-Builds/releases}"
  echo "  sources FFmpeg : https://github.com/FFmpeg/FFmpeg/commit/${ffmpeg_commit}"
  echo "  recettes et bibliothèques liées (x264, x265…) : ${recipes}"
} >> "$out/licences/SOURCES.txt"

cp README.md README.en.md CHANGELOG.md LICENSE "$out/"
cp packaging/windows/LISEZMOI-Windows.txt "$out/"
(cd dist && zip -qr "../${name}.zip" "${name}")
sha256sum "${name}.zip" > "${name}.zip.sha256"
du -h "${name}.zip"
