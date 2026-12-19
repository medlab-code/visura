#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Cas de référence du profil en travers, calculés par le Python de `web-measures` (`py/web_chutes.py`).

Deux usages :
- `tools/cas-reference.py` importe `cas_profil` : scènes tirées au sort, écrites dans references/profil.json ;
- `tools/cas_profil.py` lit les photos de PHOTOS (Panoramax, BD TOPO et altimétrie de la Géoplateforme, une requête chacune
  par photo) et écrit references/profil_photos.json. À ne relancer que si le site change : le terrain publié peut bouger.

Le calcul du Python n'est pas modifié ; le terrain est seulement lu jusqu'à 30 m quelle que soit la distance examinée, comme
dans Visura. Les écarts voulus (docs/PROFILS.md, § 3) rendent une partie des résultats non comparables : « comparable » dit, par
côté, si tous les bords et la fin de la distance examinée tombent sur un point lu ; « bords_lus », si les bords y tombent.
"""

import functools
import hashlib
import json
import math
import sys
import types
import urllib.parse
import urllib.request
from collections import Counter
from pathlib import Path

DEPOT = Path(__file__).resolve().parent.parent
for nom in ("pyodide", "pyodide.ffi", "pyodide.http"):
    sys.modules.setdefault(nom, types.ModuleType(nom))
sys.modules["pyodide.ffi"].to_js = lambda *a, **k: None
sys.modules["pyodide.http"].pyfetch = None
if __name__ == "__main__":
    sys.path.insert(0, str(DEPOT.parent / "web-measures" / "py"))

import web_app  # noqa: E402, F401  (installe les modules du site dans l'ordre attendu)
from core import precision, roads, triangulation  # noqa: E402
from web_chutes import Chutes  # noqa: E402
from web_ponts import _WAY_KINDS  # noqa: E402

ZONE_LUE = 30.0
COUPES = (-10.0, -5.0, 0.0, 5.0, 10.0)
LON, LAT = 5.0, 47.0  # origine des scènes tirées au sort


class ChutesObservees(Chutes):
    """Le calcul du site, dont on garde les étapes avant leur mise en forme arrondie."""

    def _long_samples(self, *args):
        self.distances_long, self.points_long, suivi = super()._long_samples(*args)
        return self.distances_long, self.points_long, suivi

    def _edge_profiles(self, line, s, half, zone, shift, sides, twin, along_all=None):
        self.travers, points = super()._edge_profiles(line, s, half, ZONE_LUE, shift, sides, twin, along_all)
        return self.travers, points

    def _edge_reads(self, *args):
        self.lus, autres = super()._edge_reads(*args)
        return self.lus, autres

    def _long_profile(self, pts, ends, along_of, followed, extra=None, rtk=None):
        self.en_plus = dict(extra or {})  # lectures des culées des ponts, hors de la fenêtre
        return super()._long_profile(pts, ends, along_of, followed, extra, rtk)

    def _edge_falls(self, *args):
        self.chutes = super()._edge_falls(*args)
        return self.chutes


def sur_un_point(distance):
    return abs(distance / 0.5 - round(distance / 0.5)) < 1e-9


def calculer(troncons, lon, lat, cap, camera, zone, coupes, terrain, bords=None, talus=None):
    """Un cas : entrée, altitudes par travers et sortie du Python. terrain([(lon, lat)]) rend les altitudes."""
    app = types.SimpleNamespace(item=None, notify=lambda: None, quality={"precise": camera})
    calcul = ChutesObservees(app)
    item = {"id": "photo", "properties": {"view:azimuth": cap}}
    calcul.edges_asked["photo"] = (zone, coupes)
    calcul.long_tracks["photo"] = []
    calcul._fall_sections = lambda *a: []
    calcul._bdtopo = lambda *a: []
    lues = []

    def lire(points, fait):
        lues.extend(terrain(points))  # travers puis profil en long, dans l'ordre du site
        fait(lues, triangulation.LIDAR_NAME, None)

    calcul._terrain = lire
    calcul._edges(item, troncons, lon, lat)  # lance le calcul, rendu par l'appel suivant
    resultat = calcul._edges(item, troncons, lon, lat)
    profil = resultat.get("profile")
    if not profil:
        raise SystemExit(f"le site ne rend pas de profil : {resultat}")
    repere = json.dumps(profil["repere"])
    if bords:
        calcul.use_manual_edges(repere, json.dumps(bords))
    if talus:
        calcul.use_manual_talus(repere, json.dumps({c: {"haut": h, "pied": p} for c, (h, p) in talus.items()}))
    profil = calcul.edges[("photo", zone, camera, coupes)]["profile"]
    sens = 1.0 if profil["avant"] else -1.0
    trouves, _, arrets, dessines = calcul.chutes
    longues = lues[sum(len(t[3]) for t in calcul.travers):]  # le profil en long, lu après les travers

    altitudes, debut = {}, 0
    for t in calcul.travers:
        altitudes[(sens * t[0], t[1])] = lues[debut:debut + len(t[3])]
        debut += len(t[3])
    travers = []
    for r, dessin in zip(calcul.lus, dessines):
        pose = r[2] if r[5] is None else r[3][r[5]]
        bord = (bords or {}).get(r[1], pose)
        origine = "manuel" if r[1] in (bords or {}) else "largeur" if r[5] is None else "voisins" if r[10] else "relief"
        travers.append({"le_long": sens * r[0], "cote": r[1], "bord_type": r[2], "autre_axe": r[9] or None, "bord": bord,
                        "origine": origine, "separateur": [*r[6], r[7] or "largeur"] if r[6] else None, "arret": dessin["arret"]})
    par_travers = {(t["le_long"], t["cote"]): t["bord"] for t in travers}
    cotes = {}
    for cote, oppose in (("gauche", "droit"), ("droit", "gauche")):
        comparable = all(
            sur_un_point(bord) and sur_un_point(zone - (bord + par_travers.get((a, oppose), 0.0)) / 2)
            for (a, c), bord in par_travers.items() if c == cote)
        chute, pente = trouves[cote]
        garde = chute is not None and chute[0] >= Chutes.FALL_MIN
        cotes[cote] = {
            "comparable": comparable,
            "chute": {"hauteur": chute[0], "distance": chute[1], "au_moins": chute[1] >= chute[2] - 1e-6,
                      "le_long": sens * chute[3]} if garde else None,
            "talus": {"pente": pente[0], "haut": pente[1], "le_long": sens * pente[2], "pied": pente[3], "hauteur": pente[4],
                      "parties": [p[:4] for p in pente[5]], "manuel": len(pente) > 8}
            if garde and pente and pente[0] > 0 else None,
            "arret": sorted(arrets[cote])[len(arrets[cote]) // 2] if arrets[cote] else None}
    return {
        "entree": {
            "troncons": [{"ligne": [triangulation.local(*p, lon, lat) for p in t["line"]],
                          "nom": None if t["name"] in _WAY_KINDS or not t["name"] else t["name"], "nature": t["nature"] or "",
                          "importance": t["importance"], "niveau": t["level"], "carrossable": t["drivable"]} for t in troncons],
            "cap": cap, "origine": "camera" if camera else "axe", "zone": zone, "coupes": sorted(sens * c for c in coupes),
            "bords": bords or {}, "talus": talus or {},
            "altitudes": [{"le_long": a, "cote": c, "z": z} for (a, c), z in altitudes.items()],
            "altitudes_long": [{"d": d, "z": z} for d, z in zip(calcul.distances_long, longues)],
            "lectures_en_plus": [{"d": d, "z": z} for d, z in sorted(getattr(calcul, "en_plus", {}).items())]},
        "sortie": {"travers": travers, "cotes": cotes, "bords_lus": all(map(sur_un_point, par_travers.values())),
                   "devers": profil["plateforme"], "carrefour": profil["carrefour"] and {
                       "distance": profil["carrefour"]["d"], "voies": profil["carrefour"]["avec"]},
                   "en_long": profil.get("en_long")}}


# ---------------------------------------------------------------- scènes tirées au sort

def versant(rng):
    """Terrain au-delà du bord : altitude relative selon la distance au bord."""
    marche = rng.choice([0.0, 0.0, 0.12, 0.2])
    genre = rng.choice(["talus", "talus", "deux pentes", "mur", "fossé puis butte", "plat", "butte", "accotement"])
    pente, hauteur = rng.uniform(0.15, 0.9), rng.uniform(0.4, 6.0)
    coupure = rng.uniform(3.0, 7.0)

    def z(d):
        if genre == "talus":
            return -marche - min(hauteur, pente * d)
        if genre == "deux pentes":
            return -marche - min(hauteur + 4.0, 0.25 * d + max(0.0, d - coupure) * (0.7 + pente))
        if genre == "mur":
            return -marche - (hauteur if d > 0.3 else 0.0)
        if genre == "fossé puis butte":
            return -min(1.0, pente * d) + max(0.0, d - 5.0) * 0.6
        if genre == "butte":
            return min(3.0, pente * d)
        if genre == "accotement":
            return -0.04 * d - max(0.0, d - 2.5) * pente
        return 0.0

    return genre, z


def bruit_de(x, y, bruit):
    """Bruit déterministe par point (gaussienne par Box-Muller, dérivée du hachage des coordonnées) : le nombre de points
    lus ne doit pas décaler le tirage des scènes suivantes."""
    if bruit == 0.0:
        return 0.0
    h = hashlib.sha256(f"{x},{y}".encode()).digest()
    u1 = (int.from_bytes(h[:8], "big") + 1) / 2 ** 64
    u2 = int.from_bytes(h[8:16], "big") / 2 ** 64
    return bruit * math.sqrt(-2.0 * math.log(u1)) * math.cos(2.0 * math.pi * u2)


def scene(rng):
    """Route tirée au sort (mètres locaux), et son terrain z(x, y) en travers et le long d'elle."""
    nature, importance = rng.choice([("Route à 1 chaussée", str(k)) for k in (1, 2, 3, 4, 5, 6)] + [("Route à 2 chaussées", "2")] * 3)
    double = nature == "Route à 2 chaussées"
    angle, axe = rng.uniform(0, 2 * math.pi), rng.choice([0.0, -0.5, -1.0, -1.5, -2.0, 1.5, round(rng.uniform(-2.5, 2.5), 2)])
    avant = (math.sin(angle), math.cos(angle))
    droite = (avant[1], -avant[0])
    au_sol = lambda x, y: (x * droite[0] + y * avant[0], x * droite[1] + y * avant[1])
    geo = lambda x, y: triangulation._geographic(*au_sol(x, y), LON, LAT)
    demi = rng.choice([1.75, 2.5, 3.0, 3.5, 4.0, 5.0])
    ecart = rng.choice([10.0, 12.0, 14.0]) * rng.choice([-1, 1]) if double else None
    bosse = rng.choice(["marches", "pic", None]) if double else None
    devers = [rng.uniform(-0.06, 0.06) for _ in range(2)]
    if rng.random() < 0.5:
        devers[1] = -devers[0] if rng.random() < 0.5 else devers[0]
    bruit, varie = rng.choice([0.0, 0.01, 0.02]), rng.choice([0.0, 0.0, 0.5, 3.5, 3.5])
    genres, profils = zip(versant(rng), versant(rng))

    @functools.cache  # un même point, lu des deux côtés, n'a qu'une altitude
    def z(x, y):
        x -= axe
        gauche, droit = (-demi, demi) if not double else (min(0, ecart) - demi, max(0, ecart) + demi)
        droit += varie if y > 7 else 0.0
        chaussee = -devers[1] * max(gauche, min(droit, x)) if x > 0 else -devers[0] * max(gauche, min(droit, x))
        if double and bosse and abs(x - ecart / 2) < (1.2 if bosse == "marches" else 0.26):
            chaussee += 0.2
        hors = profils[1](x - droit) if x > droit else profils[0](gauche - x) if x < gauche else 0.0
        return round(chaussee + hors + bruit_de(x, y, bruit), 2)

    def troncon(points, nom, **autres):
        return {"line": [geo(*p) for p in points], "name": nom, "level": 0, "nature": nature, "importance": importance,
                "drivable": True, **autres}

    troncons = [troncon([(axe, -200.0), (axe, -40.0)], "D70"), troncon([(axe, -40.0), (axe, 6.0)], "D70"),
                troncon([(axe, 6.0), (axe, 200.0)], "D70")]
    if rng.random() < 0.5:
        troncons = [dict(t, line=t["line"][::-1]) for t in troncons]
    if rng.random() < 0.5:
        troncons.append(troncon([(axe, 6.0), (60.0, 30.0)], "D18", nature="Route à 1 chaussée"))
    if double:
        troncons.append(troncon([(axe + ecart, -200.0), (axe + ecart, 200.0)], "D70"))

    def terrain(points):
        sortie = []
        for p in points:
            e, n = triangulation.local(*p, LON, LAT)
            sortie.append(z(round(e * droite[0] + n * droite[1], 6) + 0.0, round(e * avant[0] + n * avant[1], 6) + 0.0))
        return sortie

    return troncons, math.degrees(angle) % 360, terrain, genres, bosse


def cas_profil(rng, nombre=60):
    """Scènes tirées au sort, dont les trois quarts au moins ont un côté entièrement comparable."""
    sortie, compteur = [], Counter()
    while len(sortie) < nombre:
        troncons, cap, terrain, genres, bosse = scene(rng)
        coupes = rng.choice([COUPES, COUPES, (-5.0, 0.0, 5.0), (0.0,)])
        bords = {c: rng.randrange(4, 12) * 0.5 for c in ("gauche", "droit")} if rng.random() < 0.1 else {}
        talus = {"droit": (0.5, round(rng.uniform(1.5, 4.0), 2))} if rng.random() < 0.2 else {}
        try:
            cas = calculer(troncons, LON, LAT, cap, rng.random() < 0.8, rng.choice([8.0, 10.0, 10.25, 15.0, 20.0, 20.25, 30.0]),
                           coupes, terrain, bords, talus)
        except ValueError:  # talus refusé par le site
            continue
        comparables = sum(c["comparable"] for c in cas["sortie"]["cotes"].values())
        if not comparables and rng.random() < 0.9:
            continue
        sortie.append(cas)
        compteur.update(genres)
        compteur[f"séparateur {bosse}"] += 1
        compteur["côtés comparables"] += comparables
        compteur["dévers comparable"] += cas["sortie"]["bords_lus"]
        compteur[f"dévers {cas['sortie']['devers']['type']}"] += 1
        compteur["carrefour"] += cas["sortie"]["carrefour"] is not None
        for t in cas["sortie"]["travers"]:
            compteur[f"bord {t['origine']}"] += 1
            if t["separateur"]:
                compteur[f"séparateur lu {t['separateur'][2]}"] += 1
        for c in cas["sortie"]["cotes"].values():
            if c["comparable"]:
                compteur["chute"] += c["chute"] is not None
                compteur["chute au moins"] += bool(c["chute"] and c["chute"]["au_moins"])
                compteur["talus en deux parties"] += bool(c["talus"] and c["talus"]["parties"])
                compteur["talus manuel"] += bool(c["talus"] and c["talus"]["manuel"])
                compteur["arrêt"] += c["arret"] is not None
    attendus = ["bord relief", "bord voisins", "bord largeur", "bord manuel", "séparateur lu marches", "séparateur lu bosse",
                "séparateur lu largeur", "chute", "chute au moins", "talus en deux parties", "talus manuel", "arrêt", "carrefour",
                "dévers sens", "dévers toit", "dévers demi", "dévers indetermine"]
    print("profil :", dict(sorted(compteur.items())))
    absents = [b for b in attendus if not compteur[b]]
    if absents:
        raise SystemExit(f"profil : branches jamais prises : {absents}")
    return {"calculer": sortie}


# ---------------------------------------------------------------- photos réelles

PHOTOS = ("7af95369-e007-4f15-b189-a908a82a78c7", "229abfcd-868c-4eca-bfc1-3979ca94d28f", "556607c2-418b-4878-848b-c9eaa438f820",
          "ab10b6f3-30af-4a2f-a950-1e6930dd4555", "d946f2cf-cddc-4476-a414-35aee429c05a", "83b5556f-0cb3-44d8-a41e-843ad0cddef1")
API = "https://api.panoramax.xyz/api/search?ids="
RAYON = 120  # m : tronçons lus autour de la photo


def lire_json(url, corps=None):
    entetes = {"User-Agent": "Mozilla/5.0"} | ({"Content-Type": "application/json"} if corps else {})
    requete = urllib.request.Request(url, json.dumps(corps).encode() if corps else None, entetes)
    with urllib.request.urlopen(requete, timeout=30) as reponse:
        return json.load(reponse)


def troncons_autour(lon, lat):
    filtre = f"DWITHIN(geometrie,POINT({lat} {lon}),{RAYON},meters)"
    donnees = lire_json(roads.WFS_URL + "?" + urllib.parse.urlencode({
        "SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": roads.LAYER, "SRSNAME": "EPSG:4326",
        "OUTPUTFORMAT": "application/json", "COUNT": 2000, "CQL_FILTER": filtre}))
    return [dict(t, importance=str(f["properties"].get("importance") or "")) for f in donnees["features"]
            for t in roads.parse_sections({"features": [f]})]


def altitudes(points):
    """LiDAR HD, en une requête (au centimètre, comme le rend le service)."""
    donnees = lire_json(precision.lidar_url([(0.0, 0.0)]).split("?")[0], {
        "lon": "|".join(f"{p[0]:.7f}" for p in points), "lat": "|".join(f"{p[1]:.7f}" for p in points),
        "resource": precision.TERRAINS[0][1], "zonly": "true"})
    return precision._ground(donnees)


def cas_photos():
    sortie = []
    for photo in PHOTOS:
        item = lire_json(API + photo)["features"][0]
        lon, lat = item["geometry"]["coordinates"][:2]
        cap, troncons = item["properties"]["view:azimuth"], troncons_autour(lon, lat)
        for camera in (True, False):
            lues = {}

            def terrain(points, lues=lues):
                cle = tuple(points)
                if cle not in lues:
                    lues[cle] = altitudes(points)
                return lues[cle]

            for zone, coupes in ((10.0, COUPES), (10.25, COUPES), (20.0, COUPES), (10.0, (0.0,)), (10.25, (0.0,))):
                if coupes != COUPES:  # même terrain que les cinq travers, sans autre requête
                    toutes = next(iter(lues.items()))
                    par_point = dict(zip(*toutes))
                    cas = calculer(troncons, lon, lat, cap, camera, zone, coupes, lambda pts, m=par_point: [m[p] for p in pts])
                else:
                    cas = calculer(troncons, lon, lat, cap, camera, zone, coupes, terrain)
                cas["photo"] = photo
                if (zone, coupes) != (10.0, COUPES):  # écrits une seule fois, dans le premier cas
                    cas["entree"]["troncons"] = cas["entree"]["altitudes"] = None
                sortie.append(cas)
            print(photo, "caméra" if camera else "axe", len(next(iter(lues.values()))), "points",
                  sum(z is None for z in next(iter(lues.values()))), "manquants")
    return {"calculer": sortie}


if __name__ == "__main__":
    chemin = DEPOT / "crates" / "coeur" / "tests" / "references" / "profil_photos.json"
    texte = json.dumps(cas_photos(), separators=(",", ":"), allow_nan=False, ensure_ascii=False)
    chemin.write_text(texte + "\n", encoding="utf-8")
    print(f"{chemin.name} : {len(texte) / 1000:.0f} Ko")
