#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
# Produit icone-256.png et icone.ico ; les tailles de 32 pixels et moins viennent d'icone-petite.svg.
set -euo pipefail
cd "$(dirname "$0")"
temporaire=$(mktemp -d)
trap 'rm -r "$temporaire"' EXIT
for taille in 256 128 64 48; do
  magick -background none RSVG:icone.svg -resize "${taille}x${taille}" "$temporaire/$taille.png"
done
for taille in 32 24 16; do
  magick -background none RSVG:icone-petite.svg -resize "${taille}x${taille}" "$temporaire/$taille.png"
done
cp "$temporaire/256.png" icone-256.png
magick "$temporaire"/{256,128,64,48,32,24,16}.png icone.ico
