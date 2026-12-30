#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Installe pour l'utilisateur courant (Linux) le lanceur de Visura et son icône, et lui associe les dossiers de travail
# « .visura », pour que le menu, la barre des
# tâches et le sélecteur de fenêtres montrent l'icône. Le programme reste dans target/release/ : compiler d'abord
# avec `cargo build --release -p appli`.
set -euo pipefail

depot="$(cd "$(dirname "$0")/.." && pwd)"
executable="$depot/target/release/visura"
donnees="${XDG_DATA_HOME:-$HOME/.local/share}"

[ -x "$executable" ] || { echo "Programme absent : $executable (lancer cargo build --release -p appli)" >&2; exit 1; }
case "$executable" in
  *['|&%\"`$']*)
    echo "Chemin refusé par les lanceurs (caractère | & % \\ \" \` ou \$) : $executable" >&2
    exit 1 ;;
esac
icones="$donnees/icons/hicolor"
install -Dm644 "$depot/assets/linux/visura.svg" "$icones/scalable/apps/visura.svg"
install -Dm644 "$depot/assets/linux/dossier.svg" "$icones/scalable/mimetypes/visura-dossier.svg"
rm -f "$icones/scalable/mimetypes/application-x-visura.svg"
for taille in 16 22 24 32 256; do
  install -Dm644 "$depot/assets/linux/visura-$taille.png" "$icones/${taille}x$taille/apps/visura.png"
  install -Dm644 "$depot/assets/linux/dossier-$taille.png" "$icones/${taille}x$taille/mimetypes/visura-dossier.png"
  rm -f "$icones/${taille}x$taille/mimetypes/application-x-visura.png"
done
touch "$icones" # les bureaux relisent les icônes d'un dossier modifié
if command -v gtk-update-icon-cache >/dev/null; then
  gtk-update-icon-cache -q -f -t "$icones" || true
elif command -v gtk4-update-icon-cache >/dev/null; then
  gtk4-update-icon-cache -q -f -t "$icones" || true
else
  rm -f "$icones/icon-theme.cache"
fi
mkdir -p "$donnees/applications"
sed "s|^Exec=EXECUTABLE |Exec=\"$executable\" |" "$depot/assets/visura.desktop" > "$donnees/applications/visura.desktop"
install -Dm644 "$depot/assets/linux/visura-mime.xml" "$donnees/mime/packages/visura.xml"
command -v update-mime-database >/dev/null && update-mime-database "$donnees/mime" || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$donnees/applications" || true
if command -v kbuildsycoca6 >/dev/null; then
  kbuildsycoca6 >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null; then
  kbuildsycoca5 >/dev/null 2>&1 || true
fi
echo "Lanceur installé : $donnees/applications/visura.desktop"
