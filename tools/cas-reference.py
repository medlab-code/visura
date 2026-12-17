#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Cas de référence du cœur de calcul : tirages à graine fixe, résultats calculés par le Python de `web-measures`.

Usage : tools/cas-reference.py [chemin de web-measures/py]   (défaut : ../web-measures/py par rapport au dépôt)

Écrit un fichier JSON compact par module dans crates/coeur/tests/references/ (repere, sol, points, triangulation,
geoide) ; les essais de crates/coeur/tests/ les rejouent. Bibliothèque standard seule. Chaque cas donne son entrée et
soit sa sortie, soit le message d'erreur du Python. Les entrées sont arrondies avant le calcul (fichiers plus petits) :
le Python calcule sur les valeurs écrites. Le JSON n'accepte ni « inf » ni « NaN » (l'écriture échouerait) : une
incertitude infinie du Python est écrite `null`.

Les noms des clés sont ceux de l'API Rust. Les visées gardent les clés du Python (lon, lat, heading, accuracy,
precise, heading_error, sequence, elev, alt, elev_error, ground, ground_spread).
"""

import json
import math
import random
import sys
from collections import Counter
from pathlib import Path

DEPOT = Path(__file__).resolve().parent.parent
PY = Path(sys.argv[1]) if len(sys.argv) > 1 else DEPOT.parent / "web-measures" / "py"
sys.path.insert(0, str(PY))

import geoid  # noqa: E402
from core import geometry, ground, triangulation  # noqa: E402

SORTIE = DEPOT / "crates" / "coeur" / "tests" / "references"
GRILLE = PY.parent / "donnees" / "fr_ign_RAF20.tif"
COTE_D_OR = (4.05, 5.55, 46.9, 48.0)  # lon min, lon max, lat min, lat max


def arrondi(x, n=9):
    return None if x is None else round(x, n)


def position(rng):
    """Point tiré en Côte-d'Or."""
    return arrondi(rng.uniform(*COTE_D_OR[:2])), arrondi(rng.uniform(*COTE_D_OR[2:]))


def ecrire(nom, contenu):
    texte = json.dumps(contenu, separators=(",", ":"), allow_nan=False, ensure_ascii=False)
    SORTIE.mkdir(parents=True, exist_ok=True)
    (SORTIE / f"{nom}.json").write_text(texte + "\n", encoding="utf-8")
    print(f"{nom}.json : {len(texte) / 1000:.0f} Ko, " + ", ".join(f"{k} {len(v)}" for k, v in contenu.items()))


def cas(fonction, entree, **sortie):
    """Appelle `fonction()` : un cas avec sa sortie, ou son message d'erreur (ValueError du Python)."""
    try:
        resultat = fonction()
    except ValueError as erreur:
        return {"entree": entree, "erreur": str(erreur)}
    return {"entree": entree, "sortie": sortie.get("mise_en_forme", lambda r: r)(resultat)}


# ---------------------------------------------------------------- repère

def cas_repere(rng):
    local, geographique, decaler = [], [], []
    for i in range(60):
        lon0, lat0 = position(rng)
        if i == 0:
            lon0, lat0 = 5.0415, 47.322
        elif i == 1:
            lon0, lat0 = 0.0, 0.0
        elif i == 2:
            lon0, lat0 = 5.0, 89.0
        e, n = (0.0, 0.0) if i == 3 else (arrondi(rng.uniform(-500, 500), 4), arrondi(rng.uniform(-500, 500), 4))
        lon, lat = triangulation.geographic(e, n, lon0, lat0)
        lon, lat = arrondi(lon), arrondi(lat)
        local.append(cas(lambda: triangulation.local(lon, lat, lon0, lat0), {"lon": lon, "lat": lat, "lon0": lon0, "lat0": lat0},
                         mise_en_forme=lambda r: {"est": r[0], "nord": r[1]}))
        geographique.append(cas(lambda: triangulation.geographic(e, n, lon0, lat0), {"est": e, "nord": n, "lon0": lon0, "lat0": lat0},
                                mise_en_forme=lambda r: {"lon": r[0], "lat": r[1]}))
        cap = [0.0, 90.0, 180.0, 270.0, 360.0, -45.0, 725.0][i] if i < 7 else arrondi(rng.uniform(0, 360), 4)
        distance = [100.0, 0.0, 5000.0][i] if i < 3 else arrondi(rng.uniform(0, 500), 3)
        decaler.append(cas(lambda: triangulation.offset(lon0, lat0, cap, distance),
                           {"lon": lon0, "lat": lat0, "cap": cap, "distance": distance},
                           mise_en_forme=lambda r: {"lon": r[0], "lat": r[1]}))
    return {"vers_local": local, "vers_geographique": geographique, "decaler": decaler}


# ---------------------------------------------------------------- sol

def profil_aleatoire(rng, longueur=60.0):
    """Terrain de 2 à 8 échantillons, depuis la distance 0, avec des pentes de -10 % à +15 %."""
    z = arrondi(rng.uniform(200, 450), 3)
    distances = sorted({0.0, longueur} | {arrondi(rng.uniform(0, longueur), 3) for _ in range(rng.randint(0, 6))})
    profil = []
    for i, s in enumerate(distances):
        if i:
            z = arrondi(z + rng.uniform(-0.10, 0.15) * (s - distances[i - 1]), 3)
        profil.append([s, z])
    return profil


def json_clic(c):
    return {"lon": c["lon"], "lat": c["lat"], "cap": c["yaw"], "elevation": c["elev"], "photo": c.get("pic"),
            "profil": c.get("profile")}


def clic_python(lon, lat, cap, elev, profil=None, photo=None):
    c = {"lon": lon, "lat": lat, "yaw": cap, "elev": elev}
    if profil is not None:
        c["profile"] = profil
    if photo is not None:
        c["pic"] = photo
    return c


def elevation_vers(haut, distance):
    return math.degrees(math.atan2(haut, distance))


def cas_sol(rng):
    plat = {"entree": {}, "sortie": [list(p) for p in ground.flat_profile()]}
    intersecter, ancrer, hauteur = [], [], []
    for i in range(70):
        profil = ground.flat_profile() if i % 4 == 0 else profil_aleatoire(rng)
        if i == 1:
            profil = [[0.0, 100.0]]  # un seul échantillon : jamais de sol
        if i == 2:
            profil = [[0.0, 0.0], [10.0, 0.0], [10.0, 3.0], [60.0, 3.0]]  # marche verticale (s == s précédent)
        hc = arrondi(rng.uniform(1.5, 2.6), 3)
        elev = arrondi(elevation_vers(-hc, rng.uniform(1.0, 58.0)) + rng.gauss(0, 0.05), 5)
        if i % 9 == 8:
            elev = arrondi(rng.uniform(-3, 8), 4)  # souvent sans sol : vers le haut ou trop loin
        if i == 3:
            elev = 0.0  # visée horizontale
        entree = {"profil": profil, "hauteur_camera": hc, "elevation": elev}
        intersecter.append(cas(lambda: ground.intersect([tuple(p) for p in profil], hc, elev), entree,
                               mise_en_forme=lambda r: {"distance": r[0], "altitude": r[1]}))
    for i in range(14):
        profil = profil_aleatoire(rng)
        altitude = None if i % 3 == 0 else arrondi(rng.uniform(200, 450), 3)
        entree = {"profil": profil, "altitude_sol": altitude}
        ancrer.append(cas(lambda: ground.anchored([tuple(p) for p in profil], altitude), entree,
                          mise_en_forme=lambda r: [list(p) for p in r]))
    for i in range(80):
        hauteur.append(cas_hauteur(rng, i))
    return {"profil_plat": [plat], "intersecter": intersecter, "ancrer": ancrer, "mesurer_hauteur": hauteur}


def cas_hauteur(rng, i):
    lon, lat = position(rng)
    hc = arrondi(rng.uniform(1.6, 2.6), 3)
    cap = arrondi(rng.uniform(0, 360), 4)
    profil = None if i % 3 == 0 else profil_aleatoire(rng)
    altitude = profil[0][1] if profil else 0.0
    distance = rng.uniform(3, 30) if i % 10 != 9 else rng.uniform(47, 58)  # le dernier dixième : incertitude infinie
    haut = rng.uniform(0.5, 6)
    cap_sommet = cap + (rng.uniform(-30, 30) if i % 2 else 0.0)
    portee = distance / math.cos(math.radians(cap_sommet - cap))
    elev_pied = elevation_vers(-hc, distance) + rng.gauss(0, 0.02)
    elev_sommet = elevation_vers(haut - hc, portee) + rng.gauss(0, 0.02)
    photo_sommet = "p1"
    erreur = i % 8 if i >= 40 else None  # derniers cas : une erreur à la fois
    if erreur == 1:
        photo_sommet = "p2"
    elif erreur == 2:
        elev_sommet = elev_pied - 5.0  # sommet sous le pied
    elif erreur == 3:
        cap_sommet = cap + rng.choice([-1, 1]) * rng.uniform(46, 170)  # sommet trop à côté
    elif erreur == 4:
        elev_pied = arrondi(rng.uniform(0.5, 20), 3)  # le pied vise le ciel
    elif erreur == 5:
        elev_pied = elevation_vers(-hc, rng.uniform(62, 200))  # le pied est au-delà de la portée
    pied = clic_python(lon, lat, cap, arrondi(elev_pied, 5), profil, "p1")
    sommet = clic_python(lon, lat, arrondi(cap_sommet % 360, 4), arrondi(elev_sommet, 5), profil, photo_sommet)
    if i == 39:
        pied.pop("pic"), sommet.pop("pic")  # photos inconnues : considérées comme la même
    entree = {"hauteur_camera": hc, "pied": json_clic(pied), "sommet": json_clic(sommet)}
    return cas(lambda: ground.measure_height(hc, pied, sommet), entree,
               mise_en_forme=lambda r: {"lon": r["points"][0][0], "lat": r["points"][0][1], "distance": r["ranges"][0],
                                        "hauteur": r["value"],
                                        "incertitude": r["uncertainty"] if math.isfinite(r["uncertainty"]) else None})


# ---------------------------------------------------------------- points

def cas_points(rng):
    sortie = {nom: [] for nom in ("direction", "vers_geographique_3d", "camera", "au_sol", "sur_le_plan", "plan_vertical",
                                  "plan_face_camera", "decomposer")}
    for cap, elev in [(0, 0), (90, 0), (0, 90), (180, -90), (360, 0), (-30, 15), (123, -17)] + \
            [(arrondi(rng.uniform(0, 360), 4), arrondi(rng.uniform(-90, 90), 4)) for _ in range(13)]:
        sortie["direction"].append(cas(lambda: geometry.direction(cap, elev), {"cap": cap, "elevation": elev},
                                       mise_en_forme=list))
    for _ in range(15):
        origine = position(rng)
        p = [arrondi(rng.uniform(-300, 300), 3), arrondi(rng.uniform(-300, 300), 3), arrondi(rng.uniform(200, 450), 3)]
        sortie["vers_geographique_3d"].append(cas(
            lambda: geometry.to_geographic(p, origine), {"point": p, "origine": list(origine)},
            mise_en_forme=lambda r: {"lon": r[0], "lat": r[1], "altitude": r[2]}))
    for _ in range(20):
        c, hc, origine, altitude = scene_clic(rng)
        sortie["camera"].append(cas(lambda: geometry.camera(c, hc, origine, altitude), entree_clic(c, hc, origine, altitude),
                                    mise_en_forme=lambda r: {"centre": list(r[0]), "direction": list(r[1])}))
    for i in range(50):
        c, hc, origine, altitude = scene_clic(rng, au_sol=True, difficile=i % 6 == 5)
        sortie["au_sol"].append(cas(lambda: geometry.on_ground(c, hc, origine, altitude), entree_clic(c, hc, origine, altitude),
                                    mise_en_forme=lambda r: {"point": list(r[0]), "incidence": r[1]}))
    for i in range(70):
        sortie["sur_le_plan"].append(cas_plan(rng, i))
    for i in range(20):
        a = [arrondi(rng.uniform(-50, 50), 3) for _ in range(3)]
        b = [arrondi(a[0] + rng.uniform(-30, 30) * (i % 5 != 4), 3), arrondi(a[1] + rng.uniform(-30, 30) * (i % 5 != 4), 3), a[2]]
        if i == 0:
            b = [a[0] + 0.19, a[1], a[2]]  # juste sous le seuil de 0,2 m
        if i == 1:
            b = [a[0] + 0.2, a[1], a[2]]  # le seuil lui-même : accepté
        sortie["plan_vertical"].append(cas(lambda: geometry.vertical_plane(tuple(a), tuple(b)), {"a": a, "b": b},
                                           mise_en_forme=lambda r: {"point": list(r[0]), "normale": list(r[1])}))
    for i in range(20):
        camera = [arrondi(rng.uniform(-5, 5), 3), arrondi(rng.uniform(-5, 5), 3), arrondi(rng.uniform(200, 450), 3)]
        proche = i % 5 == 4
        point = [arrondi(camera[0] + rng.uniform(-20, 20) * (not proche) + 0.05 * proche, 3),
                 arrondi(camera[1] + rng.uniform(-20, 20) * (not proche), 3), camera[2] - 2.0]
        if i == 0:
            point = [camera[0] + 0.1, camera[1], camera[2]]  # le seuil de 0,1 m lui-même : accepté
        sortie["plan_face_camera"].append(cas(lambda: geometry.facing_plane(tuple(camera), tuple(point)),
                                              {"camera": camera, "point": point},
                                              mise_en_forme=lambda r: {"point": list(r[0]), "normale": list(r[1])}))
    for i in range(25):
        p = [arrondi(rng.uniform(-50, 50), 3) for _ in range(3)]
        q = [arrondi(rng.uniform(-50, 50), 3) for _ in range(3)]
        axe = None if i % 3 == 0 else arrondi(rng.uniform(0, 360), 3)
        sortie["decomposer"].append(cas(lambda: geometry.decompose(p, q, axe), {"p": p, "q": q, "axe": axe},
                                        mise_en_forme=lambda r: {"distance_3d": r["d3"], "horizontale": r["horizontal"],
                                                                 "verticale": r["vertical"], "le_long": r["along"],
                                                                 "en_travers": r["across"]}))
    return sortie


def scene_clic(rng, au_sol=False, difficile=False):
    lon, lat = position(rng)
    hc = arrondi(rng.uniform(1.6, 2.6), 3)
    profil = None if rng.random() < 0.4 else profil_aleatoire(rng)
    altitude = None if rng.random() < 0.5 else arrondi(rng.uniform(200, 450), 3)
    elev = arrondi(rng.uniform(-45, -2), 4) if au_sol and not difficile else arrondi(rng.uniform(-60, 30), 4)
    c = clic_python(lon, lat, arrondi(rng.uniform(0, 360), 4), elev, profil)
    origine = tuple(arrondi(v + rng.uniform(-0.0005, 0.0005)) for v in (lon, lat))
    return c, hc, origine, altitude


def entree_clic(c, hauteur_camera, origine, altitude_sol):
    return {"clic": json_clic(c), "hauteur_camera": hauteur_camera, "origine": list(origine), "altitude_sol": altitude_sol}


def cas_plan(rng, i):
    """Clic visé vers un point connu d'un plan vertical, horizontal ou incliné ; avec quelques erreurs."""
    lon, lat = position(rng)
    origine = (lon, lat)
    hc = arrondi(rng.uniform(1.6, 2.6), 3)
    altitude = arrondi(rng.uniform(200, 450), 3)
    camera = (0.0, 0.0, altitude + hc)
    cible = (rng.uniform(-40, 40), rng.uniform(-40, 40), altitude + rng.uniform(-0.5, 8))
    if i % 7 == 6:
        cible = (rng.uniform(80, 130) * rng.choice([-1, 1]), rng.uniform(80, 130), cible[2])  # souvent trop loin
    genre = i % 5
    if genre == 0:
        a = [arrondi(rng.uniform(-30, 30), 3), arrondi(rng.uniform(5, 40), 3), altitude]
        b = [arrondi(a[0] + rng.uniform(5, 30), 3), arrondi(a[1] + rng.uniform(-10, 10), 3), altitude]
        plan = geometry.vertical_plane(tuple(a), tuple(b))
    elif genre == 1:
        plan = geometry.facing_plane(camera, (arrondi(cible[0], 3), arrondi(cible[1], 3), altitude))
    elif genre == 2:
        plan = ((0.0, 0.0, altitude + arrondi(rng.uniform(-1, 1), 3)), (0.0, 0.0, 1.0))
    elif genre == 3:
        plan = ((arrondi(rng.uniform(-10, 10), 3), arrondi(rng.uniform(-10, 10), 3), altitude),
                (arrondi(rng.uniform(-1, 1), 3), arrondi(rng.uniform(-1, 1), 3), arrondi(rng.uniform(-1, 1), 3)))
    else:
        plan = ((rng.uniform(-5, 5), 12.0, altitude), (rng.uniform(-1, 1), 0.0, 0.0))
    dx, dy, dz = (cible[k] - camera[k] for k in range(3))
    cap = arrondi(math.degrees(math.atan2(dx, dy)) % 360, 5)
    elev = arrondi(math.degrees(math.atan2(dz, math.hypot(dx, dy))), 5)
    if i % 11 == 10:
        cap = arrondi((cap + 180) % 360, 5)  # vers l'arrière : souvent derrière le plan
    if i % 13 == 12:
        elev = 0.0
        plan = ((10.0, 0.0, altitude), (0.0, 1.0, 0.0))  # visée plein est, plan nord-sud : parallèle
    c = clic_python(lon, lat, cap, elev)
    plan = [list(map(lambda v: arrondi(v, 6), plan[0])), list(map(lambda v: arrondi(v, 6), plan[1]))]
    entree = entree_clic(c, hc, origine, altitude)
    entree["plan"] = {"point": plan[0], "normale": plan[1]}
    return cas(lambda: geometry.on_plane(c, hc, origine, tuple(plan[0]), tuple(plan[1]), altitude), entree,
               mise_en_forme=lambda r: {"point": list(r[0]), "incidence": r[1]})


# ---------------------------------------------------------------- triangulation

def bruit(rng, x, ecart, n=5):
    return arrondi(x + rng.gauss(0, ecart), n)


def tirer_scene(rng, genre, donnees=None):
    """Rue d'azimut quelconque, photos alignées dessus, cible sur le côté. Retourne (visées, ground, ground_z, étiquettes).

    genre : "large" (visées bien croisées), "etroite" (cible loin devant, visées presque alignées), "proche" (photos à
    moins d'un mètre les unes des autres, point au sol tiré des photos), "loin" (cible à plus de 600 m)."""
    etiquettes = []
    lon0, lat0 = position(rng)
    theta = math.radians(rng.uniform(0, 360))
    avant, droite = (math.sin(theta), math.cos(theta)), (math.cos(theta), -math.sin(theta))
    n = rng.choice([2, 2, 3, 3, 4, 5, 6])
    if genre == "large":
        pas, lateral, devant = rng.uniform(8, 25), rng.uniform(10, 30), rng.uniform(-10, 15)
    elif genre == "etroite":
        pas, lateral, devant = rng.uniform(2, 8), rng.uniform(1.5, 6), rng.uniform(8, 30)
    elif genre == "loin":
        pas, lateral, devant = rng.uniform(80, 150), rng.uniform(20, 80), rng.uniform(600, 900)
        n = min(n, 3)
    else:
        pas, lateral, devant = rng.uniform(0.2, 0.9), rng.uniform(1.5, 6), rng.uniform(8, 30)
        n = min(n, 3)
        donnees = "complete"

    def sol(a):  # altitude du sol le long de la rue : pente de 2 %
        return 300.0 + 0.02 * a

    def vers_lon_lat(a, c):
        return triangulation.geographic(a * avant[0] + c * droite[0], a * avant[1] + c * droite[1], lon0, lat0)

    cible = (devant, lateral)
    cible_z = sol(devant) + (0.0 if rng.random() < 0.6 else rng.uniform(0.3, 3.0))
    donnees = donnees or rng.choice(["aucune", "inclinaison", "inclinaison", "complete", "complete", "complete"])
    sequence_mode = rng.choice(["commune", "commune", "differentes", "aucune", "mixte"])
    precision_mode = rng.choice(["connue", "connue", "inconnue", "mixte"])
    releve = rng.random() < 0.4
    visees = []
    for k in range(n):
        a = k * pas
        lon, lat = vers_lon_lat(a, 0.0)
        lon, lat = arrondi(lon), arrondi(lat)
        # cap vers la cible, calculé sur le repère local de la photo (comme le ferait la visionneuse)
        x, y = triangulation.local(*vers_lon_lat(*cible), lon, lat)
        cap = arrondi(math.degrees(math.atan2(x, y)) % 360 + rng.gauss(0, 0.3), 5)
        v = {"lon": lon, "lat": lat, "heading": cap}
        precision = rng.choice([0.1, 0.5, 1.5, 2.0, 3.5, 6.0])
        if precision_mode == "connue" or (precision_mode == "mixte" and k % 2 == 0):
            v["accuracy"] = precision
        if releve:
            v["precise"] = True
        if rng.random() < 0.12:
            v["heading_error"] = rng.choice([0.2, 0.33, 2.0])
        if sequence_mode == "commune" or (sequence_mode == "mixte" and k % 2 == 0):
            v["sequence"] = "s"
        elif sequence_mode == "differentes":
            v["sequence"] = f"s{k}"
        if donnees != "aucune":
            z_camera = sol(a) + 2.2
            v["alt"] = arrondi(z_camera + rng.gauss(0, 0.02), 3)
            v["elev"] = arrondi(elevation_vers(cible_z - z_camera, math.hypot(x, y)) + rng.gauss(0, 0.1), 5)
            v["elev_error"] = rng.choice([None, 0.2, 0.5]) if rng.random() < 0.8 else 0.2
            if donnees == "complete":
                v["ground"] = arrondi(sol(a) + rng.gauss(0, 0.02), 3)
        if rng.random() < 0.15:
            v["ground_spread"] = rng.choice([0.0, 0.05, 0.2])
        visees.append(v)
    au_sol = rng.random() < 0.55 or genre == "proche"
    altitude_sol = None
    if au_sol and rng.random() < 0.55 and genre != "proche":
        altitude_sol = arrondi(cible_z + rng.gauss(0, 0.05), 3)
        if rng.random() < 0.35:
            altitude_sol = [altitude_sol, rng.choice([0.3, 0.15, 1.0])]  # RGE ALTI ou autre source
    etiquettes += [genre, donnees, sequence_mode, precision_mode]
    return visees, au_sol, altitude_sol, etiquettes


def appeler_triangulation(visees, au_sol, altitude_sol):
    copie = [dict(v) for v in visees]
    sol = tuple(altitude_sol) if isinstance(altitude_sol, list) else altitude_sol
    return triangulation.solve(copie, au_sol, sol)


def sortie_triangulation(r):
    fini = lambda x: None if x is None or not math.isfinite(x) else x
    return {"lon": r["lon"], "lat": r["lat"], "ecart": r["spread"], "altitude": r["z"], "methode": r["method"],
            "origine_sol": r["ground_source"], "distances": r["distances"], "angle": r["angle"], "rms": r["rms"],
            "incertitude": r["uncertainty"], "covariance": None if r["cov"] is None else list(r["cov"]),
            "gps": r["gps"], "gps_suppose": r["gps_assumed"], "inclinaison_commune": fini(r.get("common_tilt"))}


def abimer(rng, visees, erreur):
    """Transforme une scène en scène à erreur connue."""
    if erreur == "derriere":
        for v in visees:
            v["heading"] = arrondi((v["heading"] + 180) % 360, 5)
            v["elev"] = arrondi(-v["elev"], 5) if "elev" in v else None
            if v["elev"] is None:
                del v["elev"]
    elif erreur == "parallele":
        for v in visees:
            v["heading"] = visees[0]["heading"]
            v.pop("elev", None), v.pop("alt", None), v.pop("ground", None)
    elif erreur == "presque_parallele":
        for k, v in enumerate(visees):
            v["heading"] = arrondi(visees[0]["heading"] + k * rng.uniform(0.2, 0.9), 5)
            v.pop("elev", None), v.pop("alt", None), v.pop("ground", None)
    elif erreur == "poids":  # une photo au GPS très mauvais, l'autre exact : les poids écrasent la matrice
        for v, precision in zip(visees, (1e6, 0.0)):
            v["accuracy"] = precision
            v.pop("heading_error", None)
            v.pop("precise", None)
        del visees[2:]


def cas_triangulation(rng, compteur):
    cas_resolus, cas_3d = [], []
    plan_de_tirage = ["large"] * 62 + ["etroite"] * 90 + ["proche"] * 14 + ["loin"] * 10
    rng.shuffle(plan_de_tirage)
    erreurs = ["derriere"] * 5 + ["parallele"] * 3 + ["presque_parallele"] * 4 + ["poids"] * 2
    for k, genre in enumerate(plan_de_tirage):
        visees, au_sol, altitude_sol, etiquettes = tirer_scene(rng, genre)
        erreur = erreurs.pop() if erreurs and k % 10 == 5 else None
        if erreur == "poids":
            visees, au_sol, altitude_sol, etiquettes = tirer_scene(rng, "large", "aucune")
        if erreur:
            abimer(rng, visees, erreur)
            etiquettes.append("abime:" + erreur)
        entree = {"visees": visees, "au_sol": au_sol, "altitude_sol": altitude_sol}
        cas_resolus.append(cas(lambda: appeler_triangulation(visees, au_sol, altitude_sol), entree,
                               mise_en_forme=sortie_triangulation))
        compter(compteur, visees, au_sol, altitude_sol, cas_resolus[-1])
    for visees in ([{"lon": 5.0, "lat": 47.0, "heading": 10.0}], []):  # moins de deux visées
        cas_resolus.append(cas(lambda: appeler_triangulation(visees, False, None),
                               {"visees": visees, "au_sol": False, "altitude_sol": None}, mise_en_forme=sortie_triangulation))
        compter(compteur, visees, False, None, cas_resolus[-1])
    return cas_resolus


def compter(compteur, visees, au_sol, altitude_sol, resultat):
    """Compte les branches couvertes (voir `verifier_couverture`)."""
    if "erreur" in resultat:
        compteur["erreur : " + resultat["erreur"].split(" :")[0].split(" (")[0]] += 1
        return
    s = resultat["sortie"]
    compteur["méthode " + s["methode"]] += 1
    compteur["sol " + str(s["origine_sol"])] += 1
    compteur["gps supposé" if s["gps_suppose"] else "gps connu"] += 1
    compteur["covariance absente" if s["covariance"] is None else "covariance"] += 1
    compteur["incertitude absente" if s["incertitude"] is None else "incertitude"] += 1
    sequences = {v.get("sequence") for v in visees}
    compteur["séquence commune" if len(sequences) == 1 and None not in sequences else "séquences autres"] += 1
    compteur[f"{len(visees)} visées"] += 1
    for cle, nom in (("heading_error", "heading_error"), ("precise", "matériel de relevé"), ("ground_spread", "ground_spread"),
                     ("elev_error", "elev_error")):
        if any(v.get(cle) for v in visees):
            compteur[nom] += 1
    if isinstance(altitude_sol, list):
        compteur["sol RGE ALTI"] += 1
    elif altitude_sol is not None:
        compteur["sol LiDAR"] += 1
    if s["methode"] == "3d" and au_sol and altitude_sol is None and s["origine_sol"] == "photos":
        xs = [triangulation.local(v["lon"], v["lat"], visees[0]["lon"], visees[0]["lat"]) for v in visees]
        if max(math.hypot(a[0] - b[0], a[1] - b[1]) for a in xs for b in xs) < 1.0:
            compteur["sol des photos : photos à moins de 1 m"] += 1


def cas_triangulation_3d(rng):
    """solve3d appelée seule, et usable3d."""
    resolus, utilisables = [], []
    for k in range(30):
        visees, au_sol, altitude_sol, _ = tirer_scene(rng, "etroite" if k % 3 else "proche")
        for v in visees:  # solve3d exige elev et alt (et ground sans altitude lue)
            v.setdefault("elev", arrondi(rng.uniform(-8, -2), 4))
            v.setdefault("alt", arrondi(302.0 + rng.uniform(0, 1), 3))
            v.setdefault("ground", 300.0)
        if k == 0:  # deux visées identiques, poids minuscules : matrice singulière (déterminant sous 1e-12), sans sol
            visees = [dict(visees[0], accuracy=1e4, elev_error=10.0) for _ in range(2)]
            au_sol, altitude_sol = False, None
        entree = {"visees": visees, "au_sol": au_sol, "altitude_sol": altitude_sol}
        sol = tuple(altitude_sol) if isinstance(altitude_sol, list) else altitude_sol
        r = triangulation.solve3d([dict(v) for v in visees], au_sol, sol)
        sortie = None if r is None else {
            "x": r[0], "y": r[1], "z": r[2], "covariance": [list(ligne) for ligne in r[3]], "distances": r[4],
            "origine": list(r[5])}
        resolus.append({"entree": entree, "sortie": sortie})
    for k in range(24):
        visees, au_sol, altitude_sol, _ = tirer_scene(rng, "etroite")
        for v in visees:
            for cle in ("elev", "alt", "ground"):
                if rng.random() < 0.15:
                    v.pop(cle, None)
        entree = {"visees": visees, "au_sol": au_sol, "altitude_sol": altitude_sol}
        sol = tuple(altitude_sol) if isinstance(altitude_sol, list) else altitude_sol
        utilisables.append({"entree": entree, "sortie": triangulation.usable3d(visees, au_sol, sol)})
    return resolus, utilisables


def cas_petits(rng):
    angles = [(10, 100), (0, 179), (350, 10), (30, 210), (0, 0), (0, 180), (90, 270.5), (720, 10), (-10, 10)]
    angles += [(arrondi(rng.uniform(0, 360), 3), arrondi(rng.uniform(0, 360), 3)) for _ in range(15)]
    sortie_angles = [{"entree": {"cap1": a, "cap2": b}, "sortie": triangulation.crossing_angle(a, b)} for a, b in angles]
    erreurs = []
    for k in range(24):
        v = {"lon": 5.0, "lat": 47.0, "heading": 0.0}
        if k % 2:
            v["accuracy"] = rng.choice([0.5, 1.5, 2.0, 2.0001, 5.0, 0.0])
        if k % 3 == 0:
            v["precise"] = rng.random() < 0.7
        if k % 5 == 0:
            v["heading_error"] = rng.choice([0.2, 0.0, 3.0])
        erreurs.append({"entree": v, "sortie": triangulation.heading_error(v)})
    return sortie_angles, erreurs


def verifier_couverture(compteur):
    attendu = ["méthode plan", "méthode 3d", "sol None", "sol lidar", "sol photos", "sol LiDAR", "sol RGE ALTI",
               "gps supposé", "gps connu", "covariance", "incertitude", "séquence commune", "séquences autres",
               "heading_error", "matériel de relevé", "ground_spread", "elev_error",
               "sol des photos : photos à moins de 1 m", "2 visées", "3 visées", "4 visées", "5 visées", "6 visées",
               "erreur : Il faut au moins deux visées.", "erreur : Visées presque parallèles",
               "erreur : Visées parallèles", "erreur : Les visées ne se croisent pas devant les photos",
               "erreur : Point trouvé à plus de 500 m"]
    manquantes = [cle for cle in attendu if not compteur[cle]]
    if manquantes:
        raise SystemExit("branches non couvertes : " + ", ".join(manquantes))


def cas_triangulation_complets(rng):
    compteur = Counter()
    resolus = cas_triangulation(rng, compteur)
    verifier_couverture(compteur)
    print("Répartition des cas de triangulation :")
    for cle in sorted(compteur):
        print(f"  {cle} : {compteur[cle]}")
    angles, erreurs = cas_petits(rng)
    trois_d, utilisables = cas_triangulation_3d(rng)
    return {"trianguler": resolus, "trianguler_3d": trois_d, "visees_utilisables_en_3d": utilisables,
            "angle_de_croisement": angles, "erreur_de_cap": erreurs}


# ---------------------------------------------------------------- géoïde

def cas_geoide(rng):
    grille = geoid.Grid(GRILLE.read_bytes())
    dx, dy = grille.dx, grille.dy
    lon_max, lat_min = grille.lon0 + (grille.cols - 1) * dx, grille.lat0 - (grille.rows - 1) * dy
    points = [(5.0415, 47.322), (5.04, 47.32), (3.0, 46.5), (grille.lon0, grille.lat0), (lon_max, lat_min),
              (grille.lon0, lat_min), (lon_max, grille.lat0), (lon_max + 1e-6, 47.0), (grille.lon0 - 1e-6, 47.0),
              (5.0, grille.lat0 + 1e-6), (5.0, lat_min - 1e-6), (-6.0, 47.0), (5.0, 55.0), (2.35, 38.0), (0.0, 0.0),
              (lon_max - dx / 2, lat_min + dy / 2), (5.5, 47.0)]
    points += [position(rng) for _ in range(40)]  # Côte-d'Or
    points += [(arrondi(rng.uniform(grille.lon0 - 0.5, lon_max + 0.5), 7), arrondi(rng.uniform(lat_min - 0.5, grille.lat0 + 0.5), 7))
               for _ in range(50)]  # France et alentours, quelques points hors grille
    ondulations, altitudes = [], []
    for lon, lat in points:
        ondulations.append({"entree": {"lon": lon, "lat": lat}, "sortie": grille.undulation(lon, lat)})
        h = arrondi(rng.uniform(250, 600), 3)
        altitudes.append({"entree": {"lon": lon, "lat": lat, "ellipsoidale": h}, "sortie": geoid.ngf_altitude(grille, lon, lat, h)})
    refus = []
    for octets in (b"", b"xx", b"MM\x00+\x00\x00\x00\x08", b"II+\x00\x08\x00\x00\x00"):
        try:
            geoid.Grid(octets)
            message = None
        except geoid.GeoidError as erreur:
            message = str(erreur)
        refus.append({"entree": {"octets": list(octets)}, "erreur": message})
    return {"ondulation": ondulations, "altitude_ngf": altitudes, "refus": refus}


def main():
    rng = random.Random(20261217)
    ecrire("repere", cas_repere(rng))
    ecrire("sol", cas_sol(rng))
    ecrire("points", cas_points(rng))
    ecrire("triangulation", cas_triangulation_complets(rng))
    ecrire("geoide", cas_geoide(rng))


if __name__ == "__main__":
    main()
