#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Met le programme déjà compilé (premier argument) en AppImage dans le dossier courant, avec son empreinte SHA-256.
# Le programme prend à l'ordinateur sa bibliothèque C, Wayland ou X11 et les pilotes graphiques : pour servir aux
# distributions plus anciennes, il se compile sur la plus ancienne d'entre elles (voir linux-appimage.yml).
set -euo pipefail

executable="$(realpath "$1")"
depot="$(cd "$(dirname "$0")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$depot/Cargo.toml" | head -1)"
image="visura-$version-linux-x86_64.AppImage"
travail="$(mktemp -d)"
trap 'rm -rf "$travail"' EXIT

# Outils d'AppImage à version fixée, vérifiés par leur empreinte.
telecharger() { # adresse, empreinte, fichier
  curl --fail --silent --show-error --location --output "$3" "https://github.com/AppImage/$1"
  echo "$2  $3" | sha256sum --check --quiet
}
telecharger appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
  ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$travail/appimagetool"
telecharger type2-runtime/releases/download/20251108/runtime-x86_64 \
  2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d "$travail/runtime"
chmod +x "$travail/appimagetool"

contenu="$travail/visura.AppDir"
install -Dm755 "$executable" "$contenu/usr/bin/visura"
install -Dm644 "$depot/LICENSE" "$contenu/usr/share/doc/visura/LICENSE"
install -Dm644 "$depot/assets/linux/visura-256.png" "$contenu/visura.png"
sed 's|^Exec=EXECUTABLE |Exec=visura |' "$depot/assets/visura.desktop" > "$contenu/visura.desktop"
ln -s usr/bin/visura "$contenu/AppRun"
ln -s visura.png "$contenu/.DirIcon"

# --appimage-extract-and-run : appimagetool se passe de FUSE, absent des machines de GitHub.
ARCH=x86_64 "$travail/appimagetool" --appimage-extract-and-run --no-appstream \
  --runtime-file "$travail/runtime" "$contenu" "$image"
sha256sum "$image" > "$image.sha256"
cat "$image.sha256"
