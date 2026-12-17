#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Liste des bibliothèques externes intégrées à Visura (Linux et Windows) et de leur licence, affichée par la
# fenêtre « À propos » : crates/appli/licences.tsv (nom, version, licence). À relancer après tout changement de
# Cargo.lock ; les contrôles de GitHub échouent si la liste n'est pas à jour.
set -euo pipefail
cd "$(dirname "$0")/.."

for cible in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
    cargo tree -p appli --locked --target "$cible" -e normal --prefix none --format '{p}|{l}'
done |
    sed 's/ (\*)$//' |
    grep -v '^\(appli\|coeur\|geo\|services\|interface\) ' |
    sed 's/^\([^ ]*\) v\([^|]*\)|/\1\t\2\t/' |
    sort -u -f >crates/appli/licences.tsv
echo "$(wc -l <crates/appli/licences.tsv) bibliothèques dans crates/appli/licences.tsv"
