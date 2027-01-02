#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Avis de sécurité publiés sur les bibliothèques de Cargo.lock, d'après la base publique OSV (osv.dev).

À lancer avant chaque version. Seuls les noms et versions des bibliothèques sont envoyés. Un avis « informatif »
(bibliothèque plus maintenue, défaut de sûreté non exploitable en soi) est affiché sans faire échouer ; code de sortie 1
pour toute vraie faille, 2 si la base n'a pas pu être lue.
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


def references(demande, resultat):
    """Avis d'une bibliothèque ; ceux des pages suivantes, s'il y en a, sont demandés à part."""
    yield from resultat.get("vulns", [])
    while jeton := resultat.get("next_page_token"):
        resultat = lire(f"{OSV}/query", {**demande, "page_token": jeton})
        yield from resultat.get("vulns", [])


def est_informatif(avis):
    return any(a.get("database_specific", {}).get("informational") for a in avis.get("affected", []))


def main():
    paquets = [p for p in tomllib.loads(VERROU.read_text(encoding="utf-8"))["package"] if "source" in p]
    demandes = [
        {"package": {"name": p["name"], "ecosystem": "crates.io"}, "version": p["version"]} for p in paquets
    ]
    resultats = []
    for debut in range(0, len(demandes), 500):
        lot = demandes[debut : debut + 500]
        resultats.extend(lire(f"{OSV}/querybatch", {"queries": lot})["results"])
    failles = 0
    for paquet, demande, resultat in zip(paquets, demandes, resultats, strict=True):
        for reference in references(demande, resultat):
            avis = lire(f"{OSV}/vulns/{reference['id']}")
            informatif = est_informatif(avis)
            failles += not informatif
            genre = "informatif" if informatif else "FAILLE"
            print(f"{genre} : {paquet['name']} {paquet['version']}, {avis['id']}, {avis.get('summary', '')}")
    print(f"{len(paquets)} bibliothèques, {failles} faille(s)")
    return 1 if failles else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except OSError as erreur:  # réseau coupé, délai dépassé ou réponse HTTP en erreur
        print(f"Base OSV illisible, aucun avis vérifié : {erreur}", file=sys.stderr)
        sys.exit(2)
