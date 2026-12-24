#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
# Produit, à partir du logo (icone.svg) et de sa version pour 40 pixels et moins (icone-petite.svg) :
# - icone.ico : visura.exe et ses raccourcis ;
# - icone-dossier.ico : fichiers « .visura » sous Windows ;
# - icone-fenetre.png : fenêtres (Windows la réduit à 16 et 32 pixels, d'où la version renforcée) ;
# - linux/ : icônes du lanceur et des dossiers de travail « .visura » (icone-dossier.svg, icone-dossier-petite.svg),
#   installées par tools/installer-bureau.sh.
set -euo pipefail
cd "$(dirname "$0")"
temporaire=$(mktemp -d)
trap 'rm -r "$temporaire"' EXIT

# rendre SOURCE TAILLE FICHIER
rendre() {
  magick -background none -density 384 "RSVG:$1" -resize "$2x$2" -depth 8 "$3"
}

mkdir -p linux
# Le logo a une marge de 24 unités à gauche et à droite : recadré, il paraît aussi grand que les autres icônes.
sed 's/viewBox="0 0 256 256"/viewBox="16 16 224 224"/' icone.svg > linux/visura.svg
for taille in 256 128 64 48; do
  rendre linux/visura.svg "$taille" "$temporaire/$taille.png"
done
for taille in 40 32 24 20 16; do
  rendre icone-petite.svg "$taille" "$temporaire/$taille.png"
done
magick "$temporaire"/{256,128,64,48,40,32,24,20,16}.png -type TrueColorAlpha icone.ico
rendre icone-petite.svg 256 icone-fenetre.png
cp "$temporaire/256.png" linux/visura-256.png
for taille in 16 22 24 32; do
  rendre icone-petite.svg "$taille" "linux/visura-$taille.png"
  rendre icone-dossier-petite.svg "$taille" "linux/dossier-$taille.png"
done
cp icone-dossier.svg linux/dossier.svg
for taille in 256 128 64 48; do
  rendre icone-dossier.svg "$taille" "$temporaire/dossier-$taille.png"
done
for taille in 40 32 24 20 16; do
  rendre icone-dossier-petite.svg "$taille" "$temporaire/dossier-$taille.png"
done
magick "$temporaire"/dossier-{256,128,64,48,40,32,24,20,16}.png -type TrueColorAlpha icone-dossier.ico
cp "$temporaire/dossier-256.png" linux/dossier-256.png
