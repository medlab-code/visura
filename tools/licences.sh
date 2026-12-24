#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Liste des bibliothèques externes intégrées à Visura (Linux et Windows) et de leur licence, affichée par la
# fenêtre « À propos » : crates/appli/licences.tsv (nom, versions, licence). Une ligne par bibliothèque, même quand
# plusieurs de ses versions sont intégrées. À relancer après tout changement de Cargo.lock ; les contrôles de GitHub
# échouent si la liste n'est pas à jour.
set -euo pipefail
export LC_ALL=C # même ordre sur tous les postes
cd "$(dirname "$0")/.."

for cible in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
    cargo tree -p appli --locked --target "$cible" -e normal --prefix none --format '{p}|{l}'
done |
    sed 's/ (\*)$//; s/ (proc-macro)|/|/' |
    grep -v '^\(appli\|coeur\|geo\|services\|interface\) ' |
    sed 's/^\([^ ]*\) v\([^|]*\)|/\1\t\2\t/; s|/| OR |g' |
    sort -u -t $'\t' -k1,1f -k2,2V -k3,3 |
    awk -F '\t' '
        $1 == nom && $3 == licence { versions = versions ", " $2; next }
        NR > 1 { print nom "\t" versions "\t" licence }
        { nom = $1; versions = $2; licence = $3 }
        END { print nom "\t" versions "\t" licence }
    ' >crates/appli/licences.tsv
echo "$(wc -l <crates/appli/licences.tsv) bibliothèques dans crates/appli/licences.tsv"
