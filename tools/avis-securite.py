#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Avis de sécurité publiés sur les bibliothèques de Cargo.lock, d'après la base publique OSV (osv.dev).

À lancer avant chaque version. Seuls les noms et versions des bibliothèques sont envoyés. Un avis « informatif »
(bibliothèque plus maintenue, défaut de sûreté non exploitable en soi) est affiché sans faire échouer ; code de sortie 1
pour toute vraie faille.
"""

import json
import pathlib
import sys
import tomllib
import urllib.request

OSV = "https://api.osv.dev/v1"
VERROU = pathlib.Path(__file__).resolve().parent.parent / "Cargo.lock"


def lire(adresse, demande=None):
    corps = None if demande is None else json.dumps(demande).encode()
    requete = urllib.request.Request(adresse, corps, {"Content-Type": "application/json"})
    with urllib.request.urlopen(requete, timeout=30) as reponse:
        return json.load(reponse)


def est_informatif(avis):
    return any(a.get("database_specific", {}).get("informational") for a in avis.get("affected", []))


def main():
    paquets = [p for p in tomllib.loads(VERROU.read_text())["package"] if "source" in p]
    demandes = [
        {"package": {"name": p["name"], "ecosystem": "crates.io"}, "version": p["version"]} for p in paquets
    ]
    resultats = lire(f"{OSV}/querybatch", {"queries": demandes})["results"]
    failles = 0
    for paquet, resultat in zip(paquets, resultats, strict=True):
        for reference in resultat.get("vulns", []):
            avis = lire(f"{OSV}/vulns/{reference['id']}")
            informatif = est_informatif(avis)
            failles += not informatif
            genre = "informatif" if informatif else "FAILLE"
            print(f"{genre} : {paquet['name']} {paquet['version']}, {avis['id']}, {avis.get('summary', '')}")
    print(f"{len(paquets)} bibliothèques, {failles} faille(s)")
    return 1 if failles else 0


if __name__ == "__main__":
    sys.exit(main())
