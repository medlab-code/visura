#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Cas de référence du cœur de calcul : tirages à graine fixe, résultats calculés par le Python de `web-measures`.

Usage : tools/cas-reference.py [chemin de web-measures/py]   (défaut : ../web-measures/py par rapport au dépôt)

Écrit un fichier JSON compact par module dans crates/coeur/tests/references/ (repere, sol, points, triangulation,
geoide, puis pour le deuxième lot inclinaison, sol_vehicule, relief, verticales, calage, precision, hauteur, visee, et
profil, tiré par tools/cas_profil.py) ; les essais de
crates/coeur/tests/ les rejouent. Chaque module du deuxième lot a son propre générateur aléatoire (graine propre) :
les cas des premiers modules ne bougent pas. Bibliothèque standard seule. Chaque cas donne son entrée et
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
from unittest import mock
from urllib.parse import parse_qs, urlsplit

DEPOT = Path(__file__).resolve().parent.parent
PY = Path(sys.argv[1]) if len(sys.argv) > 1 else DEPOT.parent / "web-measures" / "py"
sys.path.insert(0, str(PY))

import geoid  # noqa: E402
import web_tilt  # noqa: E402
from core import calibration, geometry, ground, host, measures, metadata, precision, relief, session, tools, triangulation  # noqa: E402
from cas_profil import cas_profil  # noqa: E402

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
    return {"lon": c["lon"], "lat": c["lat"], "cap": c["yaw"], "elevation": c["elev"],
            "profil": c.get("profile")}


def clic_python(lon, lat, cap, elev, profil=None):
    c = {"lon": lon, "lat": lat, "yaw": cap, "elev": elev}
    if profil is not None:
        c["profile"] = profil
    return c


def elevation_vers(haut, distance):
    return math.degrees(math.atan2(haut, distance))


def cas_sol(rng):
    plat = {"entree": {}, "sortie": [list(p) for p in ground.flat_profile()]}
    intersecter, ancrer = [], []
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
    return {"profil_plat": [plat], "intersecter": intersecter, "ancrer": ancrer}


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


# ---------------------------------------------------------------- inclinaison

def unitaire(composantes, cap, n=12):
    """Verticale vraie penchée de (avant, droite) degrés pour le cap donné, arrondie (le Python calcule sur les valeurs écrites)."""
    return [arrondi(c, n) for c in calibration.up_from_components(composantes[0], composantes[1], cap)]


def cas_inclinaison(rng):
    angles, composantes, depuis, redresser, incliner = [], [], [], [], []
    vecteurs = [(0.0, 0.0, 0.0), (0.0, 0.0, 1.0), (0.0, 0.0, -1.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, -1.0, 0.0),
                (-1.0, -1.0, 0.0), (-1e-17, 1.0, 0.0), (1e-9, 0.0, 1.0)]
    vecteurs += [tuple(arrondi(rng.gauss(0, 1), 9) for _ in range(3)) for _ in range(50)]
    for v in vecteurs:
        r = calibration.angles(v)
        angles.append({"entree": list(v), "sortie": {"cap": r[0], "elevation": r[1]}})
    for i in range(70):
        cap = arrondi(rng.uniform(0, 360), 4)
        if i == 0:
            up, cap = [0.0, 0.0, 1.0], 0.0
        elif i == 1:
            up = [1.0, 0.0, 0.0]  # verticale à l'horizontale
        elif i == 2:
            up = [0.0, -1.0, 0.0]
        else:
            up = unitaire((rng.gauss(0, 3), rng.gauss(0, 3)), cap)
        r = calibration.tilt_components(up, cap)
        composantes.append({"entree": {"verticale": up, "cap": cap}, "sortie": {"avant": r[0], "droite": r[1]}})
    for i in range(70):
        avant, droite = arrondi(rng.gauss(0, 3), 5), arrondi(rng.gauss(0, 3), 5)
        cap = arrondi(rng.uniform(-400, 800), 4)
        if i == 0:
            avant, droite = 0.0, 0.0
        elif i == 1:
            avant, droite = 89.0, -45.0
        elif i == 2:
            avant, droite = -30.0, 0.0
        r = calibration.up_from_components(avant, droite, cap)
        depuis.append({"entree": {"avant": avant, "droite": droite, "cap": cap}, "sortie": list(r)})
    for i in range(100):
        cap = arrondi(rng.uniform(-400, 800), 4)
        if i == 0:
            up = [0.0, 0.0, 1.0]  # caméra de niveau
        elif i == 1:
            up = [1e-13, 0.0, 1.0]  # sous le seuil de niveau (1e-12)
        elif i == 2:
            up = [3e-12, 0.0, 1.0]  # juste au-dessus
        else:
            up = unitaire((rng.gauss(0, 3), rng.gauss(0, 3)), arrondi(rng.uniform(0, 360), 4))
        elevation = arrondi(rng.uniform(-89.9, 89.9), 4)
        if i % 10 == 3:
            elevation = arrondi(rng.uniform(-8, 8), 4)  # près de l'horizon, là où les rotations se voient
        entree = {"verticale": up, "cap": cap, "elevation": elevation}
        rd = calibration.untilt(up, cap, elevation)
        ri = calibration.untilt(up, cap, elevation, inverse=True)
        redresser.append({"entree": entree, "sortie": {"cap": rd[0], "elevation": rd[1]}})
        incliner.append({"entree": entree, "sortie": {"cap": ri[0], "elevation": ri[1]}})
    return {"angles": angles, "composantes": composantes, "verticale_depuis_composantes": depuis,
            "redresser": redresser, "incliner": incliner}


# ---------------------------------------------------------------- sol sous le véhicule

def altitudes_du_plan(rng, pente, devers, bruit_cm=0.0):
    """Altitudes lues (arrondies au centimètre, comme le service) sur la grille d'un plan de pente et de dévers donnés."""
    base = rng.uniform(200, 450)
    ta, tc = math.tan(math.radians(pente)), math.tan(math.radians(devers))
    return [arrondi(base + a * ta + c * tc + rng.gauss(0, bruit_cm / 100), 2) for a, c in calibration.LIDAR_GRID]


def cas_sol_vehicule(rng):
    compteur = Counter()
    lecture = []
    for i in range(40):
        lon, lat = position(rng)
        cap = [0.0, 90.0, 180.0, 270.0, 360.0, -45.0, 725.0][i] if i < 7 else arrondi(rng.uniform(-400, 800), 4)
        lecture.append({"entree": {"lon": lon, "lat": lat, "cap": cap},
                        "sortie": [{"lon": p[0], "lat": p[1]} for p in calibration.lidar_points(lon, lat, cap)]})
    pentes = []
    for i in range(80):
        z = altitudes_du_plan(rng, rng.gauss(0, 4), rng.gauss(0, 2.5), rng.choice([0.0, 1.0, 3.0]))
        manquants = 0 if i < 30 else [1, 2, 3, 5, 5, 6, 7, 9, 15][(i - 30) % 9]  # 5 manquants : exactement dix points restent
        for k in rng.sample(range(15), manquants):
            z[k] = None
        if i == 31:  # les 5 points d'une même ligne en avant et les 5 d'une autre : toujours un plan
            z = altitudes_du_plan(rng, 3.0, -1.0)
            for k in (0, 1, 2, 12, 13):
                z[k] = None
        r = calibration.lidar_slopes(z)
        compteur["sans point écarté" if None not in z else ("avec points écartés" if r else "trop de points écartés")] += 1
        pentes.append({"entree": {"altitudes": z}, "sortie": None if r is None else {"pente": r[0], "devers": r[1]}})
    roulis = []
    for v in [0.0, 90.0, -90.0, 45.0, 1e-9] + [arrondi(rng.uniform(-30, 30), 4) for _ in range(40)]:
        roulis.append({"entree": {"devers": v}, "sortie": calibration.lidar_roll(v)})
    modeles = []
    for i in range(70):
        n = [0, 1, 2, 3, 3, 4, 5][i] if i < 7 else rng.randint(3, 14)
        fixation = (rng.uniform(-2, 2), rng.uniform(-1.5, 1.5))
        ecart = [0.05, 0.1, 0.3, 0.6, 1.2, 2.5][i % 6]
        entrees = []
        for _ in range(n):
            pente, devers, cap = arrondi(rng.uniform(-6, 6), 3), arrondi(rng.uniform(-4, 4), 3), arrondi(rng.uniform(0, 360), 3)
            f = pente + fixation[0] + rng.gauss(0, ecart)
            r = calibration.lidar_roll(devers) + fixation[1] + rng.gauss(0, ecart)
            entrees.append({"cap": cap, "verticale_vraie": unitaire((f, r), cap), "pente": pente, "devers": devers})
        entries = [{"verticals": {"up": e["verticale_vraie"], "fragile": False}, "heading": e["cap"],
                    "lidar": (e["pente"], e["devers"]), "lidar_source": "LiDAR HD", "relief": None} for e in entrees]
        m = calibration.lidar_model(entries)
        if m is None:
            compteur["modèle : trop peu de photos" if n < 3 else "modèle : écart trop grand"] += 1
        else:
            compteur["modèle"] += 1
            compteur["tangage au plancher" if m["sigma_pitch"] == calibration.LIDAR_MIN_SIGMA_PITCH else "tangage mesuré"] += 1
            compteur["roulis au plancher" if m["sigma_roll"] == calibration.LIDAR_MIN_SIGMA_ROLL else "roulis mesuré"] += 1
        modeles.append({"entree": {"observations": entrees}, "sortie": None if m is None else {
            "decalage_tangage": m["offset"][0], "decalage_roulis": m["offset"][1], "sigma": m["sigma"],
            "sigma_tangage": m["sigma_pitch"], "sigma_roulis": m["sigma_roll"], "nombre_photos": m["count"]}})
    attendu = ["sans point écarté", "avec points écartés", "trop de points écartés", "modèle : trop peu de photos",
               "modèle : écart trop grand", "modèle", "tangage au plancher", "tangage mesuré", "roulis au plancher", "roulis mesuré"]
    verifier_branches("sol_vehicule", compteur, attendu)
    return {"points_de_lecture": lecture, "pentes": pentes, "roulis_depuis_devers": roulis, "modele_sequence": modeles}


def verifier_branches(nom, compteur, attendu):
    """Affiche la répartition des cas et échoue si une branche attendue n'est pas couverte."""
    print(f"Répartition des cas de {nom} :")
    for cle in sorted(compteur):
        print(f"  {cle} : {compteur[cle]}")
    manquantes = [cle for cle in attendu if not compteur[cle]]
    if manquantes:
        raise SystemExit(f"{nom} : branches non couvertes : " + ", ".join(manquantes))


# ---------------------------------------------------------------- relief

def altitudes_du_relief(rng, cap, pente=0.0, devers=0.0, bruit=0.01, rupture=0.0, manquants=0.0):
    """Altitudes (arrondies au centimètre) aux nœuds de la zone utile : plan de pente et de dévers en %, bruit en mètres,
    rupture de pente en long (degrés) sur la moitié lointaine, part de nœuds manquants."""
    z = []
    for _, _, en_long, en_travers in relief.zone_offsets(cap):
        h = 300 + en_long * pente / 100 + en_travers * devers / 100 + rng.gauss(0, bruit)
        h += max(0.0, en_long - relief.RELIEF_ALONG / 2) * math.tan(math.radians(rupture))
        z.append(None if rng.random() < manquants else arrondi(h, 2))
    return z


def cas_relief(rng):
    compteur = Counter()
    noeuds, lecture = [], []
    caps = [0.0, 90.0, 180.0, 270.0, 360.0, 45.0, -30.0, 725.0] + [arrondi(rng.uniform(-400, 800), 3) for _ in range(12)]
    for cap in caps:
        noeuds.append({"entree": {"cap": cap},
                       "sortie": [[arrondi(v, 10) for v in n] for n in relief.zone_offsets(cap)]})
    for i, cap in enumerate(caps[:6]):
        lon, lat = position(rng)
        lecture.append({"entree": {"lon": lon, "lat": lat, "cap": cap},
                        "sortie": [{"lon": p[0], "lat": p[1]} for p in relief.zone_points(lon, lat, cap)]})
    diagnostics = []
    for i in range(90):
        cap = caps[i % len(caps)] if i % 3 == 0 else arrondi(rng.uniform(0, 360), 3)
        genre = i % 9
        reglages = {
            0: {},  # route nette
            1: {"bruit": 0.25},  # relief irrégulier
            2: {"pente": rng.uniform(9, 20), "devers": rng.uniform(-3, 3)},  # pente forte
            3: {"rupture": rng.uniform(2.5, 9)},  # rupture de pente
            4: {"manquants": rng.uniform(0.15, 0.5)},  # grille partielle
            5: {"pente": rng.uniform(-6, 6), "devers": rng.uniform(-4, 4), "bruit": 0.03},
            6: {"bruit": 0.3, "rupture": 5.0, "manquants": 0.2, "pente": 12.0},  # tout à la fois
            7: {"manquants": 0.97},  # presque rien : pas de plan
            8: {"manquants": 0.0, "bruit": 0.05},
        }[genre]
        z = altitudes_du_relief(rng, cap, **reglages)
        if i == 7:
            z = [None] * len(z)  # rien du tout
        if i == 16:  # les nœuds d'une seule ligne : trop peu, ou plan impossible
            z = [v if abs(n[3]) < 1e-9 else None for v, n in zip(z, relief.zone_offsets(cap))]
        if i == 25:  # peu de nœuds sur une même ligne en travers : le plan n'est pas défini
            lignes = [n[2] for n in relief.zone_offsets(cap)]
            z = [v if abs(l - lignes[0]) < 1e-9 else None for v, l in zip(z, lignes)]
        d = relief.diagnose(cap, z)
        for raison in d["reasons"]:
            compteur[raison.split(" (")[0]] += 1
        compteur["rupture mesurée" if d["rupture"] is not None else "sans rupture"] += 1
        compteur["sans raison" if not d["reasons"] else "avec raison"] += 1
        diagnostics.append({"entree": {"cap": cap, "altitudes": z}, "sortie": {
            "part_recue": d["valid"], "ecart_plan": d["rms"], "pente": d["slope"], "rupture": d["rupture"],
            "raisons": d["reasons"]}})
    verifier_branches("relief", compteur, ["grille partielle", "relief non lisible", "relief irrégulier", "pente forte",
                                           "rupture de pente", "sans raison", "avec raison", "rupture mesurée", "sans rupture"])
    return {"noeuds": noeuds, "points_de_lecture": lecture, "diagnostiquer": diagnostics}


# ---------------------------------------------------------------- verticales

def segments_synthetiques(rng, avant, droite, cap, azimuts, par_arete, bruit_deg, aberrants=0, inclines=0):
    """Objets verticaux aux azimuts vrais `azimuts` (par_arete segments chacun, à des élévations de 3 à 45°), vus par une
    caméra penchée de (avant, droite) degrés vers le cap `cap`, avec un bruit gaussien sur chaque angle, des segments
    aberrants (directions au hasard) et des objets penchés (le haut dévie de quelques degrés)."""
    up = calibration.up_from_components(avant, droite, cap)
    segments = []

    def vu(az, el):
        return calibration.untilt(up, az, el, inverse=True)

    for az in azimuts:
        for _ in range(par_arete):
            bas = rng.uniform(3, 40)
            haut = bas + rng.uniform(2.5, 5)
            segments.append([vu(az, bas), vu(az, haut)])
    for _ in range(inclines):
        az, bas = rng.uniform(0, 360), rng.uniform(3, 40)
        segments.append([vu(az, bas), vu(az + rng.choice([-1, 1]) * rng.uniform(1, 4), bas + rng.uniform(2.5, 5))])
    for _ in range(aberrants):
        az, bas = rng.uniform(0, 360), rng.uniform(3, 40)
        segments.append([(az, bas), (az + rng.uniform(-8, 8), bas + rng.uniform(2.5, 5))])
    return [[[arrondi(v + rng.gauss(0, bruit_deg), 6) for v in extremite] for extremite in segment] for segment in segments]


def estimer_comme_python(segments, cap, illisible=False):
    """web_tilt.estimate avec le décodage et la recherche des segments remplacés par les valeurs données."""
    pairs = [(tuple(bas), tuple(haut)) for bas, haut in segments]
    with mock.patch.object(web_tilt.host, "decode_band", lambda *a: None if illisible else (None, 0, 0, 0)), \
            mock.patch.object(web_tilt.autotilt, "segments", lambda *a: pairs):
        return web_tilt.estimate(b"", cap)


def sortie_verticales(v):
    return {"verticale_vraie": list(v["up"]), "sigma": v["sigma"], "nombre_segments": v["count"], "aretes": v["edges"],
            "plus_grand_vide": v["gap"], "sigma_tangage": v["sigma_pitch"], "sigma_roulis": v["sigma_roll"],
            "raison_fragile": v["fragile_reason"]}


def azimuts_autour(rng, n, centre=None, ouverture=360.0):
    """n azimuts répartis (avec un peu de désordre) sur un secteur de `ouverture` degrés."""
    centre = rng.uniform(0, 360) if centre is None else centre
    return [(centre - ouverture / 2 + (i + rng.uniform(0.1, 0.9)) * ouverture / n) % 360 for i in range(n)]


def cas_verticales(rng):
    compteur = Counter()
    cas_liste = []
    # Recettes : (nom, azimuts, segments par arête, bruit en degrés, aberrants, penchés, inclinaison de la caméra)
    recettes = [
        ("nette", lambda: azimuts_autour(rng, rng.randint(14, 30), ouverture=360), 3, 0.02, 4, 2, (1.5, -0.8)),
        ("nette bruitée", lambda: azimuts_autour(rng, rng.randint(14, 30), ouverture=360), 3, 0.035, 6, 3, (-2.0, 1.2)),
        ("d'un seul côté", lambda: azimuts_autour(rng, 14, ouverture=100), 4, 0.03, 0, 0, (1.0, 0.5)),
        ("peu d'arêtes", lambda: azimuts_autour(rng, 5, ouverture=360), 12, 0.03, 0, 0, (0.5, -1.0)),
        ("tangage mal connu", None, 4, 0.02, 0, 0, (1.0, 1.0)),
        ("roulis mal connu", None, 4, 0.02, 0, 0, (1.0, 1.0)),
        ("seuil élargi", lambda: azimuts_autour(rng, 20, ouverture=360), 3, 0.1, 0, 0, (-1.0, 2.0)),
        ("trop fort", lambda: azimuts_autour(rng, 20, ouverture=360), 3, 0.02, 3, 1, (11.0, 3.0)),
        ("trop fort élargi", lambda: azimuts_autour(rng, 20, ouverture=360), 3, 0.1, 0, 0, (11.0, 3.0)),
        ("peu de segments", lambda: azimuts_autour(rng, 8, ouverture=360), 4, 0.03, 0, 0, (1.0, 1.0)),
        ("très bruitée", lambda: azimuts_autour(rng, 20, ouverture=360), 3, 0.5, 0, 0, (1.0, 1.0)),
        ("autour du nord", lambda: azimuts_autour(rng, 14, centre=0.0, ouverture=40), 4, 0.03, 0, 0, (0.5, 0.5)),
        ("aucun segment", lambda: [], 0, 0.0, 0, 0, (0.0, 0.0)),
        ("deux segments", lambda: azimuts_autour(rng, 2, ouverture=360), 1, 0.03, 0, 0, (1.0, 1.0)),
        ("segments nuls", lambda: [], 0, 0.0, 0, 0, (0.0, 0.0)),
        ("photo illisible", lambda: [], 0, 0.0, 0, 0, (0.0, 0.0)),
    ]
    for i in range(80):
        nom, azimuts, par_arete, bruit_deg, aberrants, inclines, (avant, droite) = recettes[i % len(recettes)]
        cap = arrondi(rng.uniform(0, 360), 3)
        if nom in ("tangage mal connu", "roulis mal connu"):
            # Arêtes seulement devant et derrière (tangage mal connu) ou seulement de côté (roulis mal connu)
            axe = cap if nom == "tangage mal connu" else cap + 90
            azimuts = [(axe + s * 180 + d) % 360 for s in (0, 1) for d in (-26, -18, -9, 0, 9, 18, 26)]
        else:
            azimuts = azimuts()
        avant, droite = avant + rng.gauss(0, 0.3), droite + rng.gauss(0, 0.3)
        segments = segments_synthetiques(rng, avant, droite, cap, azimuts, par_arete, bruit_deg, aberrants, inclines)
        if nom == "segments nuls":
            segments = [[[10.0, 20.0], [10.0, 20.0]]] * 5  # bas et haut confondus : normales nulles
        r = estimer_comme_python(segments, cap, illisible=nom == "photo illisible")
        entree = {"cap": cap, "segments": segments}
        if nom == "photo illisible":
            cas_liste.append({"entree": {"cap": cap, "segments": None}, "sortie": {"echec": {"raison": r["reason"], "elargies": None}}})
            compteur["photo illisible"] += 1
            continue
        if "reason" not in r:
            compteur["trouvées" + (" fragiles : " + r["fragile_reason"] if r["fragile"] else " nettes")] += 1
            sortie = {"trouvees": {**sortie_verticales(r), "inclinaison": r["tilt"], "vers_cap": r["toward"],
                                   "dispersion": r["residual"]}}
        else:
            elargies = r.get("loose")
            compteur["échec : " + r["reason"] + (" avec seuil élargi" if elargies else "")] += 1
            sortie = {"echec": {"raison": r["reason"], "elargies": elargies and sortie_verticales(elargies)}}
        cas_liste.append({"entree": entree, "nom": nom, **{"sortie": sortie}})
    attendu = ["photo illisible", "trouvées nettes", "trouvées fragiles : verticales d'un seul côté",
               "trouvées fragiles : peu d'arêtes distinctes", "trouvées fragiles : incertitude élevée sur le tangage",
               "trouvées fragiles : incertitude élevée sur le roulis",
               "échec : pas assez d'arêtes verticales dans la photo",
               "échec : pas assez d'arêtes verticales dans la photo avec seuil élargi",
               "échec : inclinaison trouvée trop forte"]
    verifier_branches("verticales", compteur, attendu)
    return {"estimer_segments": cas_liste}


# ---------------------------------------------------------------- calage

def scene_calage(rng, genre, numero):
    """Une ou deux séquences de photos : une caméra fixée avec un décalage constant sur un véhicule qui suit la route
    (verticales trouvées pour une part des photos, sol LiDAR HD sous les autres), selon le `genre` de scène."""
    reglages = {
        "normale": dict(n=9, vertical=0.6, bruit=0.1),
        "peu de verticales": dict(n=6, vertical=0.3, bruit=0.1),
        "bruitée": dict(n=9, vertical=0.6, bruit=1.5),
        "pont": dict(n=9, vertical=0.6, bruit=0.1, pont=True),
        "RGE ALTI": dict(n=9, vertical=0.6, bruit=0.1, rge=0.5),
        "relief douteux": dict(n=9, vertical=0.6, bruit=0.1, relief=0.5),
        "verticales fragiles": dict(n=9, vertical=0.8, bruit=0.1, fragile=0.5),
        "seuil élargi": dict(n=8, vertical=0.4, bruit=0.1, elargi=0.7, sans_sol=0.5),
        "deux séquences": dict(n=12, vertical=0.5, bruit=0.1, sequences=2, sans_sequence=0.15),
        "rien": dict(n=4, vertical=0.0, bruit=0.1, sans_sol=1.0),
    }[genre]
    fixation = (rng.uniform(-2, 2), rng.uniform(-1.5, 1.5))
    route = rng.uniform(0, 360)
    photos, entrees, elargies = [], {}, {}
    for i in range(reglages["n"]):
        photo = f"s{numero:02d}p{i:02d}"
        sequence = None if rng.random() < reglages.get("sans_sequence", 0.0) else f"seq{rng.randrange(reglages.get('sequences', 1))}"
        cap = arrondi((route + rng.gauss(0, 12)) % 360, 3)
        pente, devers = arrondi(rng.uniform(-6, 6), 3), arrondi(rng.uniform(-4, 4), 3)
        f = pente + fixation[0] + rng.gauss(0, reglages["bruit"])
        r = calibration.lidar_roll(devers) + fixation[1] + rng.gauss(0, reglages["bruit"])
        verticales = None
        if rng.random() < reglages["vertical"]:
            verticales = {"up": unitaire((f, r), cap), "count": 80, "sigma": arrondi(rng.uniform(0.05, 0.2), 4),
                          "fragile": rng.random() < reglages.get("fragile", 0.0)}
        sol = None
        if rng.random() >= reglages.get("sans_sol", 0.0):
            sol = (pente, devers)
        source = "RGE ALTI" if rng.random() < reglages.get("rge", 0.0) else "LiDAR HD"
        relief_raisons = None
        if rng.random() < reglages.get("relief", 0.0):
            relief_raisons = [rng.choice(["pente forte (11 %)", "relief irrégulier (14 cm)"])]
        elif rng.random() < 0.3:
            relief_raisons = []  # relief lu, rien d'anormal
        entrees[photo] = {"sequence": sequence, "heading": cap, "verticals": verticales, "lidar": sol, "lidar_source": source,
                          "relief": None if relief_raisons is None else {"reasons": relief_raisons}}
        if rng.random() < reglages.get("elargi", 0.0):
            elargies[photo] = {"up": [arrondi(c, 12) for c in calibration.up_from_components(rng.gauss(0, 2), rng.gauss(0, 2), cap)],
                               "sigma": arrondi(rng.uniform(0.26, 0.5), 4)}
        photos.append(photo)
    cal = calibration.Calibration()
    cal.auto = entrees
    cal.lidar = not reglages.get("pont", False)
    cal.loose_tilt = lambda p: calibration.tilt_entry(elargies[p]["up"], elargies[p]["sigma"], "verticales (seuil élargi)") if p in elargies else None
    directions = [[arrondi(rng.uniform(-400, 800), 3), arrondi(rng.uniform(-80, 80), 3)] for _ in range(3)]
    sortie, sources = {}, []
    for p in photos:
        t = cal.tilt(p)
        sources.append(t["source"] if t else "aucune")
        if t:
            inclinaison = {"verticale_vraie": list(t["up"]), "inclinaison": t["tilt"], "vers_cap": t["toward"],
                           "sigma": t["sigma"], "source": t["source"]}
            inverses = [list(calibration.untilt(t["up"], c, e, inverse=True)) for c, e in directions]
        else:
            inclinaison = None
            inverses = [[c % 360, e] for c, e in directions]
        sortie[p] = {"inclinaison": inclinaison, "redressees": [list(cal.untilted(p, c, e)) for c, e in directions],
                     "inclinees": inverses}
    modeles = {}
    for sequence in {e["sequence"] for e in entrees.values()} - {None}:
        retenues = [e for e in entrees.values() if e["sequence"] == sequence and e["verticals"] and not e["verticals"]["fragile"]
                    and calibration._lidar_entry_ok(e)]
        modeles[sequence] = cal.lidar_model(sequence) is not None, len(retenues)
    scene = {"sur_un_pont": not cal.lidar, "directions": directions, "photos": [{
        "id": p, "sequence": entrees[p]["sequence"], "cap": entrees[p]["heading"],
        "verticales": entrees[p]["verticals"] and {"verticale_vraie": entrees[p]["verticals"]["up"], "sigma": entrees[p]["verticals"]["sigma"],
                                                   "fragile": entrees[p]["verticals"]["fragile"]},
        "verticales_elargies": p in elargies and {"verticale_vraie": elargies[p]["up"], "sigma": elargies[p]["sigma"]} or None,
        "sol": entrees[p]["lidar"] and {"pente": entrees[p]["lidar"][0], "devers": entrees[p]["lidar"][1],
                                        "source": "RgeAlti" if entrees[p]["lidar_source"] == "RGE ALTI" else "LidarHd"},
        "relief_raisons": entrees[p]["relief"] and entrees[p]["relief"]["reasons"]} for p in photos], "sortie": sortie}
    return scene, sources, modeles


def cas_calage(rng):
    compteur = Counter()
    genres = ["normale", "peu de verticales", "bruitée", "pont", "RGE ALTI", "relief douteux", "verticales fragiles",
              "seuil élargi", "deux séquences", "rien"]
    scenes = []
    for i in range(40):
        scene, sources, modeles = scene_calage(rng, genres[i % len(genres)], i)
        scenes.append(scene)
        for source in sources:
            compteur["inclinaison : " + source] += 1
        for accepte, retenues in modeles.values():
            compteur["modèle " + ("accepté" if accepte else "refusé : trop peu de photos" if retenues < 3 else "refusé : écart trop grand")] += 1
        compteur["sur un pont" if scene["sur_un_pont"] else "hors pont"] += 1
        compteur["photo sans séquence"] += sum(p["sequence"] is None for p in scene["photos"])
        compteur["sol RGE ALTI"] += sum(bool(p["sol"]) and p["sol"]["source"] == "RgeAlti" for p in scene["photos"])
        compteur["relief douteux"] += sum(bool(p["relief_raisons"]) for p in scene["photos"])
        compteur["verticales fragiles"] += sum(bool(p["verticales"]) and p["verticales"]["fragile"] for p in scene["photos"])
    verifier_branches("calage", compteur, [
        "inclinaison : verticales", "inclinaison : lidar", "inclinaison : verticales (seuil élargi)", "inclinaison : aucune",
        "modèle accepté", "modèle refusé : trop peu de photos", "modèle refusé : écart trop grand", "sur un pont", "hors pont",
        "photo sans séquence", "sol RGE ALTI", "relief douteux", "verticales fragiles"])
    return {"scenes": scenes}


# ---------------------------------------------------------------- précision

TERRAINS = {"LiDAR HD": "LidarHd", "RGE ALTI": "RgeAlti"}


def sortie_resultat(res):
    """Résultat de precision.py avec les noms de l'API Rust : le triplet lidar True/False/None et la source du sol deviennent
    un seul champ `terrain`."""
    terrain = "Inconnu" if res["lidar"] is None else "Absent" if res["lidar"] is False else TERRAINS[precision.terrain_name(res)]
    assert res["precise"] == (res["accuracy"] is not None)
    return {"precision": res["accuracy"], "terrain": terrain, "motif": res["reason"], "nombre_photos": res["count"],
            "dispersion": res["spread"], "hauteur_camera": res["height"], "provisoire": res["transient"]}


def textes_du_resultat(res, annoncee):
    """Les textes du résultat (computed_text, state_text) pour plusieurs textes d'inclinaison."""
    textes = []
    for inclinaison, manquante in [("", False), ("inclinaison 1,2°", False), ("inclinaison non calée", True)]:
        for precision_annoncee in {None, annoncee}:
            tilt = None if inclinaison == "" else (inclinaison, manquante)
            textes.append({"inclinaison": inclinaison, "manquante": manquante, "annoncee": precision_annoncee,
                           "texte": precision.state_text(res, precision_annoncee, tilt)})
    return {"calcule": precision.computed_text(res), "etat": textes}


def cas_textes_precision(rng):
    """Résultats écrits à la main, de toutes les formes : textes et mode dégradé."""
    cas_liste, compteur = [], Counter()
    annoncees = [None, 2.0, 0.35, 12.5, 1234567.0, 5e-05, 0.25, 100.0, 3.14159265]
    for i in range(50):
        lidar = [True, True, True, False, None][i % 5]
        source = rng.choice(["LiDAR HD", "RGE ALTI"]) if lidar else None
        precis = rng.random() < 0.55
        exactitude = rng.choice([0.1, 0.05, 0.2, 0.03, 0.123]) if precis else None
        verifiee = precis and rng.random() < 0.6
        res = precision.result(precis, exactitude, lidar, rng.choice([
            "position vérifiée : écart RTK − sol constant à 3 cm près sur 18 photos",
            "position non vérifiée : écart RTK − sol variable de 31 cm sur 18 photos",
            "position non vérifiée : écart RTK − sol qui dérive de 22 cm le long de la séquence",
            "pas de correction différentielle déclarée", "précision déclarée dans les métadonnées de la photo", ""]),
            count=rng.randint(8, 30) if verifiee else 0, spread=arrondi(rng.uniform(0.0, 0.2), 4) if verifiee else None,
            height=arrondi(rng.uniform(1, 3), 3) if precis and lidar else None, transient=rng.random() < 0.2, terrain=source)
        annoncee = annoncees[i % len(annoncees)]
        compteur["dégradé" if precision.degraded(res) else "complet"] += 1
        compteur["texte : " + res_texte_categorie(res)] += 1
        cas_liste.append({"entree": {**sortie_resultat(res), "annoncee": annoncee},
                          "sortie": {"degrade": precision.degraded(res), **textes_du_resultat(res, annoncee)}})
    cas_liste.append({"entree": None, "sortie": {"degrade": precision.degraded(None), **textes_du_resultat(None, 2.0)}})
    return cas_liste, compteur


def res_texte_categorie(res):
    if res["precise"]:
        return "précis avec séquence" if res["count"] else "précis déclaré"
    return {True: "non vérifié", False: "sans terrain", None: "terrain inconnu"}[res["lidar"]]


def position_en_ligne(origine, cap, distance):
    lon, lat = triangulation.offset(origine[0], origine[1], cap, distance)
    return arrondi(lon), arrondi(lat)


def fiche(identifiant, position, altitude, sequence, differentielle=True, exactitude=None, annoncee=2.0):
    """Fiche STAC d'une photo : position, altitude GPS (sans conversion NGF : le géoïde est remplacé par l'identité), séquence
    et indications de précision de l'EXIF."""
    exif = {"Exif.GPSInfo.GPSDifferential": "1" if differentielle else "0"}
    if altitude is not None:
        exif["Exif.GPSInfo.GPSAltitude"] = f"{altitude * 100:.0f}/100"
    if exactitude is not None:
        exif["Exif.GPSInfo.GPSHPositioningError"] = f"{exactitude * 1000:.0f}/1000"
    item = {"id": identifiant, "geometry": {"coordinates": list(position)} if position else None,
            "properties": {"exif": exif, "quality:horizontal_accuracy": annoncee}}
    if sequence is not None:
        item["collection"] = sequence
    return item


class ServicesFactices:
    """Photos voisines (recherche par emprise) et altitudes du sol, synchrones, qui tiennent le journal des lectures."""

    def __init__(self, photos, sequence, sol, panne_recherche=(), panne_sol=()):
        self.photos, self.sequence, self.sol = photos, sequence, sol
        self.panne_recherche, self.panne_sol = set(panne_recherche), set(panne_sol)
        self.recherches = self.sols = 0
        self.journal = []

    def __call__(self, url, callback, timeout_ms=None, prefer_cache=False):
        requete = parse_qs(urlsplit(url).query)
        if "search" in url:
            self.rechercher(requete, callback)
        else:
            self.altitudes(requete, callback)

    def rechercher(self, requete, callback):
        numero, self.recherches = self.recherches, self.recherches + 1
        x0, y0, x1, y1 = (float(v) for v in requete["bbox"][0].split(","))
        entree = {"type": "recherche", "centre": [(x0 + x1) / 2, (y0 + y1) / 2], "limite": int(requete["limit"][0])}
        if numero in self.panne_recherche:
            self.journal.append({**entree, "erreur": "délai dépassé", "photos": None})
            callback(None, "délai dépassé")
            return
        trouvees = [p for p in self.photos if x0 <= p["geometry"]["coordinates"][0] <= x1
                    and y0 <= p["geometry"]["coordinates"][1] <= y1][:entree["limite"]]
        lues = [{"lon": p["geometry"]["coordinates"][0], "lat": p["geometry"]["coordinates"][1],
                 "altitude": metadata.item_altitude(p), "meme_sequence": p.get("collection", self.sequence) == self.sequence}
                for p in trouvees]
        self.journal.append({**entree, "erreur": None, "photos": lues})
        callback({"features": trouvees}, None)

    def altitudes(self, requete, callback):
        numero, self.sols = self.sols, self.sols + 1
        if numero in self.panne_sol:
            callback(None, "HTTP 429")
            return
        lons, lats = (list(map(float, requete[c][0].split("|"))) for c in ("lon", "lat"))
        ressource = requete["resource"][0]
        modele = self.sol["LiDAR HD" if ressource == precision.LIDAR_RESOURCE else "RGE ALTI"]
        callback({"elevations": [-99999 if modele(lon, lat) is None else modele(lon, lat) for lon, lat in zip(lons, lats)]}, None)


def verifier_comme_python(item, services):
    """PrecisionChecker.check avec les services factices et l'altitude NGF égale à l'altitude GPS ; rend le résultat et
    le journal des lectures (recherches de photos et lectures du sol, dans l'ordre)."""
    original = precision.fetch_terrain

    def enregistrer(points, done, timeout_ms=precision.TIMEOUT_MS):
        def fini(altitudes, source, erreur):
            services.journal.append({"type": "sol", "points": [list(p) for p in points], "altitudes": altitudes,
                                     "source": source and TERRAINS[source], "erreur": erreur})
            done(altitudes, source, erreur)
        original(points, fini, timeout_ms)

    sortie = []
    with mock.patch.object(precision.host, "fetch_json", services), \
            mock.patch.object(precision.host, "ngf_altitude", lambda lon, lat, h: h), \
            mock.patch.object(precision, "fetch_terrain", enregistrer):
        precision.PrecisionChecker().check(item, sortie.append)
    assert len(sortie) == 1
    return sortie[0], services.journal


def terrain_en_pente(origine, cap, pente, base, decalage=0.0, jusqu_a=None):
    """Sol qui monte de `pente` par mètre le long du cap, avec une ondulation ; `None` au-delà de `jusqu_a` mètres."""
    def sol(lon, lat):
        x, y = triangulation.local(lon, lat, origine[0], origine[1])
        distance = x * math.sin(math.radians(cap)) + y * math.cos(math.radians(cap))
        if jusqu_a is not None and distance > jusqu_a:
            return None
        return arrondi(base + decalage + pente * distance + 0.2 * math.sin(distance / 40), 2)
    return sol


def sequence_de_photos(rng, origine, cap, n, bruit, derive=0.0, hauteur=1.88, sans_altitude_apres=None, sol=None,
                       sequence="seq", autres=0):
    """Photos tous les 5 m le long du cap, à `hauteur` au-dessus du sol (bruit gaussien, dérive par photo), et `autres` photos
    d'une autre séquence au milieu."""
    photos = []
    for i in range(n):
        position = position_en_ligne(origine, cap, 5.3 * i)
        z = sol(*position)
        altitude = None if z is None or (sans_altitude_apres is not None and i >= sans_altitude_apres) \
            else arrondi(z + hauteur + derive * i + rng.gauss(0, bruit), 2)
        photos.append(fiche(f"p{i}", position, altitude, sequence))
    for i in range(autres):
        position = position_en_ligne(origine, cap, 5.3 * rng.uniform(0, n))
        photos.append(fiche(f"a{i}", position, arrondi(sol(*position) + hauteur, 2), "autre"))
    return photos


def scene_precision(rng, genre):
    """Une scène de PrecisionChecker : (fiche de la photo, services factices) pour le genre voulu."""
    origine, cap = position(rng), arrondi(rng.uniform(0, 360), 2)
    base = rng.uniform(220, 420)
    sol_lidar = terrain_en_pente(origine, cap, rng.uniform(-0.03, 0.03), base)
    sol_rge = terrain_en_pente(origine, cap, 0.0, 0.0)  # remplacé plus bas
    pente = rng.uniform(-0.03, 0.03)
    sol_lidar = terrain_en_pente(origine, cap, pente, base)
    sol_rge = terrain_en_pente(origine, cap, pente, base, decalage=0.4)
    sans_sol = lambda lon, lat: None  # noqa: E731
    sols = {"LiDAR HD": sol_lidar, "RGE ALTI": sol_rge}
    sequence, panne_recherche, panne_sol = "seq", (), ()
    n, bruit, derive, autres, indice = 40, 0.02, 0.0, 6, 5
    sans_altitude_apres = None
    item_special = None
    if genre == "déclarée":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_lidar(*position0) + 1.9, 2), "seq", exactitude=0.05, annoncee=2.0)
    elif genre == "déclarée sans altitude":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, None, "seq", exactitude=0.15)
    elif genre == "déclarée hors plage":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_lidar(*position0) + 6.2, 2), "seq", exactitude=0.2)
    elif genre == "déclarée sans terrain":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, 400.0, "seq", exactitude=0.1)
        sols = {"LiDAR HD": sans_sol, "RGE ALTI": sans_sol}
    elif genre == "déclarée RGE ALTI":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_rge(*position0) + 1.9, 2), "seq", exactitude=0.08)
        sols = {"LiDAR HD": sans_sol, "RGE ALTI": sol_rge}
    elif genre == "déclarée service en panne":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_lidar(*position0) + 1.9, 2), "seq", exactitude=0.08)
        panne_sol = (0,)
    elif genre == "déclarée RGE ALTI en panne":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_lidar(*position0) + 1.9, 2), "seq", exactitude=0.08)
        sols = {"LiDAR HD": sans_sol, "RGE ALTI": sol_rge}
        panne_sol = (1,)
    elif genre == "sans correction différentielle":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_lidar(*position0) + 1.9, 2), "seq", differentielle=False, exactitude=0.5)
    elif genre == "sans séquence":
        position0 = position_en_ligne(origine, cap, 0.0)
        item_special = fiche("d", position0, arrondi(sol_lidar(*position0) + 1.9, 2), None)
    elif genre == "position inconnue":
        item_special = fiche("d", None, 400.0, "seq")
    elif genre == "séquence vérifiée":
        pass
    elif genre == "séquence vérifiée avec écartées":
        bruit, autres = 0.02, 8
    elif genre == "séquence vérifiée RGE ALTI":
        sols = {"LiDAR HD": sans_sol, "RGE ALTI": sol_rge}
    elif genre == "séquence vérifiée LiDAR HD partiel":
        sols = {"LiDAR HD": terrain_en_pente(origine, cap, pente, base, jusqu_a=60.0), "RGE ALTI": sol_rge}
    elif genre == "séquence vérifiée RGE ALTI en panne":
        sols = {"LiDAR HD": terrain_en_pente(origine, cap, pente, base, jusqu_a=60.0), "RGE ALTI": sol_rge}
        panne_sol = (1,)
    elif genre == "séquence en dérive":
        n, derive, bruit, indice = 40, 0.03, 0.01, 0
    elif genre == "séquence variable":
        n, bruit, indice = 36, 0.5, 0
    elif genre == "séquence dispersée":
        n, bruit, indice = 12, 0.02, 0
    elif genre == "séquence courte refusée":
        n, bruit, indice = 40, 0.5, 0  # 200 m : une seule autre portion possible
    elif genre == "séquence très courte refusée":
        n, bruit, indice = 20, 0.5, 10  # 100 m : aucune autre portion
    elif genre == "séquence refusée puis autre portion vérifiée":
        n, bruit, indice = 130, 0.02, 0
    elif genre == "séquence refusée, aucune portion vérifiée":
        n, bruit, indice = 130, 0.5, 0
    elif genre == "trop peu de photos":
        n, indice, autres = 5, 0, 0
    elif genre == "photos sans altitude":
        n, sans_altitude_apres, indice = 40, 0, 0
    elif genre == "photos injoignables":
        panne_recherche = (0,)
    elif genre == "sol de la portion injoignable":
        panne_sol = (0,)
    elif genre == "sol absent de la portion":
        sols = {"LiDAR HD": sans_sol, "RGE ALTI": sans_sol}
    elif genre == "autres portions : recherche injoignable":
        n, bruit, indice, panne_recherche = 130, 0.5, 0, (1,)
    elif genre == "autres portions : sol injoignable":
        n, bruit, indice, panne_sol = 130, 0.5, 0, (1,)
    elif genre == "autres portions : trop peu de photos":
        n, bruit, indice = 130, 0.5, 0
        sans_altitude_apres = 90
    else:
        raise ValueError(genre)
    differentes = genre.startswith(("séquence", "trop peu", "photos", "sol", "autres"))
    photos = sequence_de_photos(rng, origine, cap, n, bruit, derive, sol=lambda lon, lat: sol_lidar(lon, lat) or sol_rge(lon, lat),
                                sans_altitude_apres=sans_altitude_apres, autres=autres if differentes else 0)
    if genre == "séquence vérifiée avec écartées":
        for k in (3, 9, 14):
            photos[k]["properties"]["exif"]["Exif.GPSInfo.GPSAltitude"] = f"{(base + 6) * 100:.0f}/100"
    if genre == "séquence refusée puis autre portion vérifiée":
        # Le début de la séquence est bruité (pont, défaut du LiDAR), le reste est constant
        for p in photos[:60]:
            altitude = metadata.item_altitude(p) + rng.gauss(0, 0.5)
            p["properties"]["exif"]["Exif.GPSInfo.GPSAltitude"] = f"{altitude * 100:.0f}/100"
    if genre == "séquence dispersée":
        for k in range(7, 12):  # sept photos constantes, cinq très écartées : trop peu de photos retenues
            p = photos[k]
            p["properties"]["exif"]["Exif.GPSInfo.GPSAltitude"] = f"{(metadata.item_altitude(p) + rng.choice([-1, 1]) * rng.uniform(1.0, 3.0)) * 100:.0f}/100"
    item = item_special or photos[indice]
    services = ServicesFactices(photos if not item_special else photos + [item_special], sequence, sols, panne_recherche, panne_sol)
    return item, services


def categories_precision(res, journal):
    motif = res["reason"]
    if "précision déclarée" in motif:
        if res["lidar"] is None:
            return "déclarée : service en panne"
        if res["lidar"] is False:
            return "déclarée : sans terrain"
        if res["height"] is None:
            return "déclarée : sans hauteur"
        return "déclarée : avec hauteur" + (" RGE ALTI" if res["terrain"] == "RGE ALTI" else "")
    for debut, categorie in [("pas de correction", "sans correction différentielle"), ("position de la photo inconnue", "position inconnue"),
                             ("position vérifiée", "séquence vérifiée"), ("photos voisines indisponibles", "photos injoignables"),
                             ("altitude GPS inexploitable", "trop peu de photos"), ("service d'altimétrie IGN", "sol de la portion injoignable"),
                             ("pas de modèle de terrain", "sol absent de la portion")]:
        if motif.startswith(debut):
            if categorie == "séquence vérifiée" and "m de la photo (même séquence)" in motif:
                return "autre portion vérifiée"
            if categorie == "séquence vérifiée" and "écartée" in motif:
                return "séquence vérifiée avec écartées"
            return categorie + (" RGE ALTI" if res["terrain"] == "RGE ALTI" else "")
    if res["transient"] and motif.startswith("position non vérifiée"):
        return "séquence refusée, autre portion injoignable"
    if "autre portion de la séquence non vérifiée" in motif:
        return "une autre portion refusée"
    if "autres portions de la séquence non vérifiées" in motif:
        return "deux autres portions refusées"
    if "dérive" in motif:
        return "séquence en dérive"
    if "variable" in motif:
        return "séquence variable"
    if "trop dispersé" in motif:
        return "séquence trop dispersée"
    return "autre : " + motif


def cas_precision(rng):
    compteur = Counter()
    hauteurs = []
    for i in range(40):
        genre = ["déclarée", "séquence vérifiée", "séquence en dérive", "séquence variable"][i % 4]
        points, source = [], rng.choice(["LiDAR HD", "RGE ALTI"])
        n = rng.randint(8, 28)
        origine, cap = position(rng), arrondi(rng.uniform(0, 360), 2)
        hauteur = 1.88 if genre != "séquence variable" else 1.5
        for k in range(n):
            lon, lat = position_en_ligne(origine, cap, 5.0 * k + rng.uniform(-1, 1))
            if genre == "séquence vérifiée":
                h = hauteur + rng.gauss(0, 0.04) + (2.0 if rng.random() < 0.08 else 0.0)  # photos aberrantes
            elif genre == "séquence en dérive":
                h = hauteur + 0.02 * k + rng.gauss(0, 0.01)
            elif genre == "séquence variable":
                h = hauteur + rng.gauss(0, 0.35)
            else:
                h = hauteur + rng.gauss(0, 0.02) + (rng.choice([-1, 1]) * 0.9 if rng.random() < 0.55 else 0.0)  # trop dispersée
            points.append([lon, lat, arrondi(h, 3)])
        if i == 0:  # hauteur constante hors de la plage plausible
            points = [[p[0], p[1], 5.0] for p in points]
        if i == 1:  # positions confondues : égalité des abscisses
            points = [[points[0][0], points[0][1], p[2]] for p in points]
        if i == 2:  # moins de huit photos
            points = points[:5]
        if i == 3:  # hauteur constante trop basse
            points = [[p[0], p[1], 0.3] for p in points]
        res = precision.verify_heights([tuple(p) for p in points])
        res["terrain"] = source
        compteur["hauteurs : " + categories_precision(res, [])] += 1
        hauteurs.append({"entree": {"photos": points, "source": TERRAINS[source]}, "sortie": sortie_resultat(res)})
    genres = ["déclarée", "déclarée sans altitude", "déclarée hors plage", "déclarée sans terrain", "déclarée RGE ALTI",
              "déclarée service en panne", "déclarée RGE ALTI en panne", "sans correction différentielle", "sans séquence",
              "position inconnue", "séquence vérifiée", "séquence vérifiée avec écartées", "séquence vérifiée RGE ALTI",
              "séquence vérifiée LiDAR HD partiel", "séquence vérifiée RGE ALTI en panne", "séquence en dérive",
              "séquence variable", "séquence dispersée", "séquence courte refusée", "séquence très courte refusée",
              "séquence refusée puis autre portion vérifiée", "séquence refusée, aucune portion vérifiée", "trop peu de photos",
              "photos sans altitude", "photos injoignables", "sol de la portion injoignable", "sol absent de la portion",
              "autres portions : recherche injoignable", "autres portions : sol injoignable",
              "autres portions : trop peu de photos"]
    scenes = []
    for i in range(len(genres) + 10):
        genre = genres[i % len(genres)]
        item, services = scene_precision(rng, genre)
        res, journal = verifier_comme_python(item, services)
        compteur["scène : " + categories_precision(res, journal)] += 1
        compteur["refus : " + ("dérive" if "dérive" in res["reason"] else "variable" if "variable" in res["reason"]
                               else "trop dispersé" if "trop dispersé" in res["reason"] else "aucun")] += 1
        compteur["provisoire" if res["transient"] else "définitif"] += 1
        compteur["journal : " + str(sum(1 for e in journal if e["type"] == "sol")) + " sols"] += 0
        try:
            lon, lat = (float(v) for v in item["geometry"]["coordinates"][:2])
            position_photo = {"lon": lon, "lat": lat}
        except (KeyError, TypeError, ValueError):
            position_photo = None
        scenes.append({"genre": genre, "entree": {
            "position": position_photo, "precision_declaree": metadata.exif_accuracy(item),
            "differentielle": metadata.gps_differential(item), "a_une_sequence": bool(item.get("collection")),
            "altitude_camera": metadata.item_altitude(item), "precision_annoncee": metadata.item_accuracy(item)},
            "journal": journal, "sortie": {**sortie_resultat(res), **textes_du_resultat(res, metadata.item_accuracy(item))}})
    textes, compteur_textes = cas_textes_precision(rng)
    compteur.update(compteur_textes)
    attendu = ["déclarée : avec hauteur", "déclarée : sans hauteur", "déclarée : sans terrain", "déclarée : service en panne",
               "déclarée : avec hauteur RGE ALTI", "sans correction différentielle", "position inconnue", "séquence vérifiée",
               "séquence vérifiée avec écartées", "séquence vérifiée RGE ALTI", "refus : dérive", "refus : variable",
               "refus : trop dispersé",
               "séquence refusée, autre portion injoignable", "photos injoignables", "trop peu de photos", "sol de la portion injoignable",
               "sol absent de la portion", "autre portion vérifiée", "une autre portion refusée", "deux autres portions refusées",
               "provisoire", "définitif", "dégradé", "complet", "texte : précis avec séquence", "texte : précis déclaré",
               "texte : non vérifié", "texte : sans terrain", "texte : terrain inconnu"]
    verifier_branches("précision", Counter({k: v for k, v in compteur.items() if v}), [
        "scène : " + a if not a.startswith(("provisoire", "définitif", "dégradé", "complet", "texte", "refus")) else a
        for a in attendu])
    return {"verifier_hauteurs": hauteurs, "scenes": scenes, "textes": textes}


# ---------------------------------------------------------------- hauteur

class CalageFactice:
    """Calage réduit à l'incertitude de l'inclinaison (`Measure._tilt_sigma`)."""

    def __init__(self, sigma):
        self.sigma = sigma

    def tilt(self, pic, hand=False):
        return {"sigma": self.sigma}

    def camera(self, q):
        return None


MESSAGES_HAUTEUR = {"Le sommet est sous le pied": "sous_le_pied", "Sommet trop près de la verticale": "sommet_trop_haut",
                    "Mesure trop imprécise": "trop_imprecise", "Visée parallèle au plan": "parallele",
                    "Le point visé est derrière": "derriere", "Point à plus de": "trop_loin",
                    "Point trop proche de la caméra": "trop_proche"}


def hauteur_comme_python(photo, pied, sommet, point, incertitude, sigma, comme_la_session=False):
    """Hauteur comme dans la session : `Measure(tool, "height", "vertical")`, pied posé par `anchor`, sommet, puis `anchor`
    sur le point triangulé. Les directions sont celles de la sortie : déjà redressées. Retourne (sortie, erreur).

    `Measure.anchor` recale le pied par `relocate`, qui calcule la mesure avec l'incertitude de position de la carte
    (MAP_ERROR, 0,5 m par point) et la refuse si elle dépasse 1,5 fois la valeur, AVANT de poser l'incertitude de la
    triangulation. Cette incertitude provisoire n'a pas de sens pour un point triangulé : sans `comme_la_session`, ce refus
    intermédiaire est écarté (seule compte l'incertitude finale)."""
    initial = measures.MAX_RELATIVE_UNCERTAINTY
    if not comme_la_session:
        measures.MAX_RELATIVE_UNCERTAINTY = math.inf
    try:
        outil = measures.MeasureTool(None)
        outil.calibration = CalageFactice(sigma)
        clic = lambda d: {"pic": "0", "lon": photo[0], "lat": photo[1], "yaw": d[0], "elev": d[1], "sequence": "s"}
        ref = {"lon": point[0], "lat": point[1], "uncertainty": incertitude, "name": "A"}
        lon, lat, _, _ = session.Session._foot_anchor(clic(pied), ref)
        m = measures.Measure(outil, "height", "vertical")
        m.add_click(clic(pied), anchor=(lon, lat))
        m.add_click(clic(sommet))
        if not m.error:
            m.anchor(lon, lat, incertitude, "A")
        measures.MAX_RELATIVE_UNCERTAINTY = initial
        if not m.error and m.reference:
            m.compute()
    finally:
        measures.MAX_RELATIVE_UNCERTAINTY = initial
    distance = math.hypot(*triangulation.local(lon, lat, photo[0], photo[1]))
    if m.error:
        return None, next(v for k, v in MESSAGES_HAUTEUR.items() if m.error.startswith(k)), distance
    r = m.result
    return {"valeur": r["value"], "incertitude": r["uncertainty"], "distance": r["ranges"][0]}, None, distance


def cas_hauteur(rng):
    genres = ["normale", "normale", "loin", "petite", "haute", "de_cote", "sous", "zenith", "limite", "proche",
              "inconnue", "tres_incertaine", "normale", "limite", "tres_incertaine", "tres_incertaine"]
    cas_liste, compteur, ecarts_session = [], Counter(), 0
    for i in range(420):
        genre = genres[i % len(genres)]
        lon, lat = position(rng)
        cap = arrondi(rng.uniform(0, 360), 4)
        distance = rng.uniform(2, 80)
        h = rng.uniform(0.1, 12)
        ecart = rng.choice([0.0, rng.uniform(0, 3), rng.uniform(0, 3)]) * rng.choice([-1, 1])
        sigma = arrondi(rng.choice([0.15, 0.3, 0.6, 1.0, 2.0, rng.uniform(0.15, 2)]), 3)
        incertitude = arrondi(math.exp(rng.uniform(math.log(0.02), math.log(30))), 3)
        decalage = rng.choice([0.0, rng.uniform(-3, 3)])
        if genre == "loin":
            distance = rng.uniform(60, 80)
        elif genre == "petite":
            h = rng.uniform(0.1, 0.5)
        elif genre == "haute":
            distance, h = rng.uniform(2, 6), rng.uniform(6, 12)
        elif genre == "de_cote":
            ecart = rng.uniform(20, 89.9) * rng.choice([-1, 1])
            distance = rng.uniform(2, 15)
        elif genre == "sous":
            h = -rng.uniform(0.05, 1.0)
        elif genre == "limite":  # portée sur le plan juste sous 100 m : les variantes déplacées la dépassent
            distance = rng.uniform(55, 80)
            ecart = math.degrees(math.acos(distance / rng.uniform(92, 99.99))) * rng.choice([-1, 1])
            incertitude = arrondi(rng.choice([0.05, 0.3, 1.0, 5.0]), 3)
        elif genre == "proche":
            distance = rng.uniform(0.2, 0.45)
        elif genre == "inconnue":
            incertitude = None
        elif genre == "tres_incertaine":
            sigma = arrondi(rng.choice([0.15, 0.6, rng.uniform(0.15, 2.0)]), 3)
            incertitude = arrondi(rng.uniform(3, 30), 3)
            h = rng.uniform(0.1, 0.5)
            ecart = rng.uniform(0, 40) * rng.choice([-1, 1])
            distance = rng.uniform(10, 50)
        # Point triangulé : sur la visée du pied, à `distance`, décalé de côté de `decalage` m
        a = math.radians(cap)
        x, y = distance * math.sin(a) + decalage * math.cos(a), distance * math.cos(a) - decalage * math.sin(a)
        if genre == "proche":  # point derrière la photo ou à moins de 0,5 m de profondeur
            x, y = rng.uniform(0.2, 0.4) * rng.choice([-1, 1]), rng.uniform(-0.4, 0.4)
        point = tuple(arrondi(v) for v in triangulation.geographic(x, y, lon, lat))
        px, py = triangulation.local(point[0], point[1], lon, lat)
        profondeur = px * math.sin(a) + py * math.cos(a)
        d = math.hypot(px, py) if profondeur < 0.5 else profondeur  # distance du pied, comme `_foot_anchor`
        hc = rng.uniform(1.5, 2.5)
        reach = d / math.cos(math.radians(ecart))
        e_pied = math.degrees(math.atan2(-hc, d)) + rng.gauss(0, 0.05)
        e_sommet = math.degrees(math.atan2(h - hc, reach if reach > 0 else d)) + rng.gauss(0, 0.05)
        if genre == "zenith":
            e_sommet = rng.choice([80.001, 80.5, rng.uniform(80, 89.9)])
        pied = (cap, arrondi(e_pied, 5))
        sommet = (arrondi(cap + ecart, 5), arrondi(e_sommet, 5))
        entree = {"photo": {"lon": lon, "lat": lat}, "pied": {"cap": pied[0], "elevation": pied[1]},
                  "sommet": {"cap": sommet[0], "elevation": sommet[1]}, "point": {"lon": point[0], "lat": point[1]},
                  "incertitude_point": incertitude, "sigma_inclinaison": sigma}
        args = ((lon, lat), pied, sommet, point, incertitude, sigma)
        sortie, erreur, distance_python = hauteur_comme_python(*args)
        de_la_session, erreur_session, _ = hauteur_comme_python(*args, comme_la_session=True)
        if (erreur_session, de_la_session is None) != (erreur, sortie is None) or (
                sortie and abs(de_la_session["valeur"] - sortie["valeur"]) > 1e-9):
            ecarts_session += 1
            compteur["refus intermédiaire de la session (écarté)"] += 1
        c = {"entree": entree, "distance_du_pied": distance_python}
        if erreur:
            c["erreur"] = erreur
        else:
            c["sortie"] = sortie
        cas_liste.append(c)
        compteur["refus : " + erreur if erreur else "mesure"] += 1
        if sortie:
            compteur["incertitude calculée" if sortie["incertitude"] is not None else "incertitude non calculable"] += 1
    verifier_branches("hauteur", compteur, ["mesure", "incertitude calculée", "incertitude non calculable", "refus : sous_le_pied",
                                            "refus : sommet_trop_haut", "refus : trop_imprecise", "refus : derriere",
                                            "refus : trop_loin"])
    verticale = []
    for _ in range(80):
        elevation, d, h = arrondi(rng.uniform(-91, 91), 4), arrondi(rng.uniform(1, 80), 3), arrondi(rng.uniform(-3, 12), 3)
        z0 = d * math.tan(math.radians(max(-89.0, min(89.0, elevation))))  # Session._vertical_line
        e = arrondi(rng.uniform(-91, 91), 4)
        verticale.append({"entree": {"pied": {"cap": arrondi(rng.uniform(0, 360), 4), "elevation": elevation}, "distance": d, "h": h,
                                      "elevation": e},
                          "sortie": {"direction": math.degrees(math.atan2(z0 + h, d)),
                                     "hauteur": d * math.tan(math.radians(max(-89.0, min(89.0, e)))) - z0}})
    print(f"hauteur : {ecarts_session} cas où la session refuse à cause de l'incertitude provisoire de `relocate`")
    return {"mesurer": cas_liste, "verticale": verticale}


# ---------------------------------------------------------------- visée

class CalageDeVisee:
    """Calage réduit à l'inclinaison d'une photo (`correct`, `tilt`) : sans position recalée ni erreur de cap (non portées)."""

    def __init__(self, inclinaison):
        self.inclinaison = inclinaison  # None ou {"verticale": (x, y, z), "sigma": s}

    def correct(self, pic, sequence, yaw, elev, lon, lat, hand=False):
        if self.inclinaison is None:
            return yaw % 360, elev
        return calibration.untilt(tuple(self.inclinaison["verticale"]), yaw, elev)

    def position(self, sequence, lon, lat):
        return None

    def tilt(self, pic, hand=False):
        return None if self.inclinaison is None else {"up": tuple(self.inclinaison["verticale"]), "sigma": self.inclinaison["sigma"]}

    def heading_error(self, sequence, lon, lat):
        return None


TERRAINS_DE_VISEE = {"lidar": (True, "LiDAR HD"), "rge": (True, "RGE ALTI"), "absent": (False, None), "inconnu": (None, None)}


def cas_visee(rng):
    grille = geoid.Grid(GRILLE.read_bytes())
    cas_liste, compteur = [], Counter()
    for i in range(240):
        lon, lat = position(rng) if i % 12 else (arrondi(rng.uniform(-6, 10), 5), arrondi(rng.uniform(40, 52), 5))
        sequence = None if i % 9 == 0 else f"seq{i % 4}"
        precision_exif = rng.choice([None, 0.02, 0.1, 0.5, 3.0, 8.0, -1.0, 0.0])
        precision_api = rng.choice([None, None, 4.0, 5.0, 0.0])
        cap_arrondi = arrondi(rng.uniform(0, 360), 0)
        cap_exif = rng.choice([None, "x", f"{round((cap_arrondi + rng.uniform(-0.4, 0.4)) * 100)}/100", f"{round((cap_arrondi + 3) * 100)}/100",
                               f"{cap_arrondi}", "5/0"])
        altitude = rng.choice([None, None, arrondi(rng.uniform(280, 600), 2), arrondi(rng.uniform(-30, 5), 2)])
        exif = {}
        if precision_exif is not None:
            exif["Exif.GPSInfo.GPSHPositioningError"] = f"{round(precision_exif * 1000)}/1000"
        if cap_exif is not None:
            exif["Exif.GPSInfo.GPSImgDirection"] = cap_exif
        if altitude is not None:
            exif["Exif.GPSInfo.GPSAltitude"] = f"{round(abs(altitude) * 100)}/100"
            exif["Exif.GPSInfo.GPSAltitudeRef"] = 1 if altitude < 0 else rng.choice([0, "0"])
            if altitude < 0:
                exif["Exif.GPSInfo.GPSAltitudeRef"] = rng.choice([1, "1"])
        proprietes = {"view:azimuth": cap_arrondi, "exif": exif}
        if precision_api is not None:
            proprietes["quality:horizontal_accuracy"] = precision_api
        item = {"id": f"photo{i}", "collection": sequence, "geometry": {"coordinates": [lon, lat]}, "properties": proprietes}
        genre = rng.choice(["aucune", "lidar", "lidar", "rge", "absent", "inconnu", "non_verifiee"])
        hauteur = rng.choice([None, arrondi(rng.uniform(1.5, 2.6), 3)])
        dispersion = rng.choice([None, 0.0, arrondi(rng.uniform(0.01, 0.2), 3)])
        verification = None
        if genre != "aucune":
            if genre == "non_verifiee":
                precision_verifiee, terrain = None, "lidar"
            else:
                precision_verifiee, terrain = rng.choice([0.1, 0.05, 0.19]), (genre if genre != "lidar" else "lidar")
            verification = {"precision": precision_verifiee, "terrain": terrain, "hauteur_camera": hauteur, "dispersion": dispersion}
        incline = rng.random() < 0.6
        inclinaison = None
        if incline:
            inclinaison = {"verticale": unitaire((rng.gauss(0, 2), rng.gauss(0, 2)), arrondi(rng.uniform(0, 360), 3)),
                           "sigma": arrondi(rng.choice([0.15, 0.4, 1.0, rng.uniform(0.1, 2.0)]), 3)}
        cap_brut, elevation_brute = arrondi(rng.uniform(-30, 400), 4), arrondi(rng.uniform(-60, 60), 4)
        qualite = None
        if verification:
            lidar, nom = TERRAINS_DE_VISEE[verification["terrain"]]
            qualite = precision.result(verification["precision"] is not None, verification["precision"], lidar,
                                       "essai", count=3, spread=dispersion, height=hauteur, terrain=nom)
        with mock.patch.object(host, "ngf_altitude", lambda lo, la, e: geoid.ngf_altitude(grille, lo, la, e)):
            visee = tools.photo_sighting(item, cap_brut, elevation_brute, CalageDeVisee(inclinaison), qualite)
        entree = {"photo": {"id": item["id"], "sequence": sequence, "lon": lon, "lat": lat,
                            "precision_declaree": metadata.item_accuracy(item),
                            "cap_precis": metadata.precise_heading(item) is not None,
                            "altitude_ellipsoidale": metadata.item_altitude(item)},
                  "cap_brut": cap_brut, "elevation_brute": elevation_brute, "inclinaison": inclinaison, "verification": verification}
        sortie = {"cap": visee["heading"], "precision_gps": visee["accuracy"], "cap_precis": visee["precise"],
                  "sequence": visee["sequence"], "inclinaison": visee["elev"], "altitude": visee["alt"],
                  "erreur_inclinaison": visee["elev_error"], "altitude_sol": visee["ground"],
                  "dispersion_sol": visee["ground_spread"]}
        cas_liste.append({"entree": entree, "sortie": sortie})
        compteur["cap précis" if sortie["cap_precis"] else "cap non précis"] += 1
        compteur["altitude" if sortie["altitude"] is not None else "sans altitude"] += 1
        compteur["sol" if sortie["altitude_sol"] is not None else "sans sol"] += 1
        compteur["précision vérifiée" if verification and verification["precision"] else "précision déclarée ou inconnue"] += 1
        compteur["incliné" if incline else "non incliné"] += 1
        compteur["dispersion" if sortie["dispersion_sol"] is not None else "sans dispersion"] += 1
        compteur["précision inconnue" if sortie["precision_gps"] is None else "précision connue"] += 1
    verifier_branches("visée", compteur, ["cap précis", "cap non précis", "altitude", "sans altitude", "sol", "sans sol",
                                          "précision vérifiée", "précision déclarée ou inconnue", "incliné", "non incliné",
                                          "dispersion", "sans dispersion", "précision inconnue", "précision connue"])
    return {"viser": cas_liste}


def main():
    rng = random.Random(20261217)
    ecrire("repere", cas_repere(rng))
    ecrire("sol", cas_sol(rng))
    ecrire("points", cas_points(rng))
    ecrire("triangulation", cas_triangulation_complets(rng))
    ecrire("geoide", cas_geoide(rng))
    # Les modules du deuxième lot ont chacun leur générateur : les cas des premiers ne bougent pas
    ecrire("inclinaison", cas_inclinaison(random.Random(20261218)))
    ecrire("sol_vehicule", cas_sol_vehicule(random.Random(20261219)))
    ecrire("relief", cas_relief(random.Random(20261220)))
    ecrire("verticales", cas_verticales(random.Random(20261221)))
    ecrire("calage", cas_calage(random.Random(20261222)))
    ecrire("precision", cas_precision(random.Random(20261223)))
    ecrire("hauteur", cas_hauteur(random.Random(20261224)))
    ecrire("visee", cas_visee(random.Random(20261225)))
    ecrire("profil", cas_profil(random.Random(20261226)))


if __name__ == "__main__":
    main()
