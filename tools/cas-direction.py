#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Cas de référence des panneaux à texte : composés par le générateur Python de `ressources-iisr`.

Usage : tools/cas-direction.py [chemin de ressources-iisr/outils]   (défaut : ../ressources-iisr/outils par rapport au dépôt)

Écrit crates/coeur/tests/references/direction.json, rejoué par crates/coeur/tests/direction.rs. Chaque cas donne la saisie
(au format serde de `PanneauCompose`), puis soit le message d'erreur du Python, soit la taille réelle en mm et, pour
chaque tracé du SVG dans l'ordre : couleur, présence d'un filet, boîte englobante (transformation comprise) et aire
signée, en unités SVG. Demande `fontTools` et `hb-shape`, avec lequel le Python met les lettres en place.
"""

import json
import re
import shutil
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

DEPOT = Path(__file__).resolve().parent.parent
OUTILS = Path(sys.argv[1]) if len(sys.argv) > 1 else DEPOT.parent / "ressources-iisr" / "outils"
sys.dont_write_bytecode = True
sys.path.insert(0, str(OUTILS))

from fontTools.pens.areaPen import AreaPen  # noqa: E402
from fontTools.pens.boundsPen import BoundsPen  # noqa: E402
from fontTools.pens.transformPen import TransformPen  # noqa: E402
from fontTools.svgLib.path import parse_path  # noqa: E402

from direction_iisr.d21 import LameD21, generer_d21_ensemble  # noqa: E402
from direction_iisr.d29 import PanneauD29, generer_d29  # noqa: E402
from direction_iisr.d42 import BlocD42, BrancheD42, generer_d42  # noqa: E402
from direction_iisr.d43 import RegistreD43, generer_d43  # noqa: E402
from direction_iisr.eb import generer_eb  # noqa: E402
from direction_iisr.localisation import generer_e30  # noqa: E402

SORTIE = DEPOT / "crates" / "coeur" / "tests" / "references" / "direction.json"


def eb(nom, commune=None, route=None, hauteur=100.0, sortie=False):
    return {"Agglomeration": {"sortie": sortie, "nom": nom, "commune": commune, "route": route, "hauteur": hauteur}}


def e31(texte, hauteur=100.0):
    return {"LieuDit": {"texte": texte, "hauteur": hauteur}}


def m(texte, distance=None, italique=False):
    return {"texte": texte, "italique": italique, "distance": distance}


def d21(lames, sens="Droite", route=None, hauteur=100.0):
    lames = [{"fond": fond, "mentions": mentions} for fond, mentions in lames]
    return {"Fleches": {"sens": sens, "lames": lames, "route": route, "hauteur": hauteur}}


def d29(panneaux, hauteur=62.5):
    panneaux = [
        {"sens": sens, "mentions": [{"texte": t, "distance": d} for t, d in mentions]} for sens, mentions in panneaux
    ]
    return {"Hameaux": {"panneaux": panneaux, "hauteur": hauteur}}


def de(*textes):
    """Destinations ; « ~ » devant : en italique."""
    return [{"texte": t.removeprefix("~"), "italique": t.startswith("~")} for t in textes]


def br(angle, *blocs):
    return {"angle": float(angle), "blocs": [{"fond": fond, "mentions": de(*t)} for fond, *t in blocs]}


def d42(branches, giratoire=False, distance="150 m", hauteur=100.0):
    return {"Carrefour": {"giratoire": giratoire, "branches": branches, "distance": distance, "hauteur": hauteur}}


def reg(fond, fleche, *textes):
    return {"fond": fond, "fleche": fleche, "mentions": de(*textes)}


def d43(registres, route=None, hauteur=100.0):
    return {"Presignalisation": {"registres": registres, "route": route, "hauteur": hauteur}}


DIRECTIONS_D43 = {
    "Gauche": "gauche",
    "ObliqueGauche": "haut-gauche",
    "ToutDroit": "haut",
    "ObliqueDroite": "haut-droite",
    "Droite": "droite",
}


def mentions_python(mentions):
    return [("~" if x["italique"] else "") + x["texte"] for x in mentions]


def composer(saisie):
    """SVG du générateur pour une saisie."""
    [(genre, s)] = saisie.items()
    if genre == "Agglomeration":
        code = "EB20" if s["sortie"] else "EB10"
        return generer_eb(code, s["nom"], s["hauteur"], s["route"], s["commune"])[0]
    if genre == "LieuDit":
        lignes = [ligne.strip() for ligne in s["texte"].splitlines() if ligne.strip()]
        return generer_e30("E31", lignes, s["hauteur"])[0]
    if genre == "Carrefour":
        branches = [
            BrancheD42(
                b["angle"], [BlocD42(x["fond"].lower(), mentions_python(x["mentions"])) for x in b["blocs"]]
            )
            for b in s["branches"]
        ]
        return generer_d42(branches, s["giratoire"], s["hauteur"], s["distance"])[0]
    if genre == "Presignalisation":
        registres = [
            RegistreD43(r["fond"].lower(), DIRECTIONS_D43[r["fleche"]], mentions_python(r["mentions"]))
            for r in s["registres"]
        ]
        cartouches = [s["route"]] if s["route"] else None
        return generer_d43(registres, s["hauteur"], cartouches)[0]
    if genre == "Fleches":
        lames = [
            LameD21(
                lame["fond"].lower(),
                [
                    ("~" if x["italique"] else "") + x["texte"] + (f":{x['distance']}" if x["distance"] else "")
                    for x in lame["mentions"]
                ],
            )
            for lame in s["lames"]
        ]
        cartouches = [s["route"]] if s["route"] else None
        return generer_d21_ensemble(lames, s["sens"].lower(), s["hauteur"], cartouches)[0]
    panneaux = [
        PanneauD29(
            [x["texte"] + (f"|{x['distance']}" if x["distance"] else "") for x in p["mentions"]], p["sens"].lower()
        )
        for p in s["panneaux"]
    ]
    type_iisr = "D29a" if all(x["distance"] for p in s["panneaux"] for x in p["mentions"]) else "D29b"
    return generer_d29(type_iisr, panneaux, s["hauteur"])[0]


def translation(e):
    trouvee = re.fullmatch(r"translate\((.*),(.*)\)", e.get("transform", "translate(0,0)"))
    return float(trouvee[1]), float(trouvee[2])


def chemins(noeuds, dx=0.0, dy=0.0):
    """(<path>, translation totale) ; les groupes (schéma d'un D42) sont dépliés."""
    for e in noeuds:
        x, y = translation(e)
        if e.tag.endswith("}g"):
            yield from chemins(e, dx + x, dy + y)
        else:
            yield e, (dx + x, dy + y)


def element(e, decalage):
    """[couleur, filet, xmin, ymin, xmax, ymax, aire] d'un <path> de SVG."""
    if not e.tag.endswith("}path"):
        raise ValueError(f"élément inattendu : {e.tag}")
    matrice = (1, 0, 0, 1, *decalage)
    bornes, aire = BoundsPen(None), AreaPen(None)
    for plume in (bornes, aire):
        parse_path(e.get("d"), TransformPen(plume, matrice))
    filet = 0 if e.get("stroke") == "none" else 1
    return [e.get("fill"), filet, *(round(v, 2) for v in bornes.bounds), round(aire.value)]


def cas(saisie):
    try:
        svg = composer(saisie)
    except ValueError as erreur:
        return {"saisie": saisie, "erreur": str(erreur)}
    racine = ET.fromstring(svg.encode())
    largeur, hauteur = (float(v) / 20.0 for v in racine.get("viewBox").split()[2:])
    return {"saisie": saisie, "taille": [round(largeur, 3), round(hauteur, 3)], "elements": [element(*c) for c in chemins(racine)]}


SAISIES = [
    # Agglomérations
    eb("BEAUNE", route="D 974"),
    eb("BEAUNE", sortie=True, route="D 974"),
    eb("NUITS-SAINT-GEORGES"),
    eb("NUITS-SAINT-GEORGES", sortie=True, hauteur=125.0, route="N 74"),
    eb("ARNAY-LE-DUC", route="D 981", hauteur=160.0),
    eb("GEVREY-CHAMBERTIN", hauteur=80.0, route="A 31"),
    eb("L'ÉTANG-VERGY", route="C 3"),
    eb("GAMAY", commune="de SAINT-AUBIN", route="D 906"),
    eb("ORCHES", commune="de BAUBIGNY", sortie=True),
    eb("LA CHAUME", commune="d'ARCEAU", hauteur=62.5),
    eb("LE VERNOIS", commune="de la ROCHEPOT", sortie=True, hauteur=50.0, route="V 2"),
    eb("La Forge", commune="de l’ÉTANG-VERGY", route="M 5"),
    eb("SAINT-ANDRÉ-SUR-CAILLY-LÈS-DIJON-EN-MONTAGNE-ET-VAL", hauteur=200.0),
    eb("S^TE-MARIE-LA-BLANCHE", route="T 7"),
    eb("MONT", hauteur=20.0),
    eb("FLAGEY ECHÉZEAUX", hauteur=400.0, route="R 12"),
    eb("BEAUNE", route="E 15"),
    eb("BEAUNE", commune="SAINT-AUBIN"),
    eb("BEAUNE 🚲"),
    eb("BEAUNE (centre)"),
    # Lieux-dits
    e31("le Moulin"),
    e31("la Combe à la Serpent", hauteur=80.0),
    e31("Hameau de Meix-Fondu\n~~zone artisanale", hauteur=125.0),
    e31("les Trois Ponts\nCanal de Bourgogne\nEcluse 55", hauteur=160.0),
    e31("Château d'Entre-Deux-Monts"),
    e31("_LES_ Grands Champs\n~Le Pré des Sources", hauteur=62.5),
    e31("ferme : 12"),
    e31("ferme [A]"),
    # Flèches
    d21([("Blanc", [m("BOURG")])]),
    d21([("Blanc", [m("NUITS S^T GEORGES", "6"), m("zone d'activités", "1,5", True)])], sens="Gauche"),
    d21([("Vert", [m("CHALON S/ SAÔNE", "52"), m("BEAUNE", "22")])], route="D 974"),
    d21(
        [("Blanc", [m("NUITS S^T GEORGES", "6"), m("VOSNE-ROMANÉE", "3")]), ("Vert", [m("CHALON S/ SAÔNE", "52")])],
        route="E 23",
    ),
    d21(
        [
            ("Jaune", [m("Déviation")]),
            ("Blanc", [m("ARNAY-LE-DUC", "500 m")]),
            ("Vert", [m("DIJON", "38")]),
            ("Bleu", [m("A 6")]),
        ],
        sens="Gauche",
        route="N 6",
        hauteur=125.0,
    ),
    d21([("Bleu", [m("PARIS", "300 km"), m("Aire de Beaune", "2 KM", True)])], route="A 6", hauteur=160.0),
    d21([("Vert", [m("Les Maillys-sur-Saône", "4.5", True)])], hauteur=80.0, route="F 1"),
    d21([("Jaune", [m("SAINT-JEAN-DE-LOSNE", "900m")])], sens="Gauche", route="M 122", hauteur=62.5),
    d21([("Blanc", [m("église", None, True), m("mairie", None, True), m("salle des fêtes", None, True)])], hauteur=40.0),
    d21([("Blanc", [m("POUILLY-EN-AUXOIS LA BUSSIÈRE-SUR-OUCHE ET VANDENESSE", "18")])], hauteur=250.0),
    d21([("Blanc", [m("MEURSAULT", "8")])], route="C 12", hauteur=400.0),
    d21([("Blanc", [m("MEURSAULT", "3"), m("POMMARD", "8")])]),
    d21([("Blanc", [m("MEURSAULT ★")])]),
    d21([("Blanc", [m("MEURSAULT")])], route="{SU4}"),
    # Hameaux
    d29([("Droite", [("Changey", "2,5")])]),
    d29([("Droite", [("ferme de la Combe", None)]), ("Gauche", [("les Avots", None)])]),
    d29([("Gauche", [("Changey", "12"), ("la Cude", "0,8")])]),
    d29([("Gauche", [("le Val-de-Suzon", "3"), ("Ferme d'Arvaux", "1,25")])], hauteur=100.0),
    d29([("Droite", [("Meuilley", "1")])], hauteur=125.0),
    d29(
        [
            ("Droite", [("les Grandes Carrières", "4")]),
            ("Gauche", [("moulin _DU_ Bas", "11,5")]),
            ("Droite", [("Bel Air", "0,3")]),
            ("Gauche", [("la Serrée", "2")]),
        ]
    ),
    d29([("Droite", [("la Maladière", None), ("le Pasquier", None)])], hauteur=100.0),
    d29([("Droite", [("la ferme des Quatre Vents et du Grand Chemin de Bourgogne", None)])]),
    d29([("Droite", [("Changey", "2 km")])]),
    d29([("Droite", [("le Meix", None), ("la Cude", None)])], hauteur=125.0),
    # D42a en croix
    d42([br(-90, ("Blanc", "NOLAY", "~hôpital")), br(0, ("Vert", "BEAUNE")), br(90, ("Blanc", "SEURRE"))]),
    d42([br(-90, ("Blanc", "SEURRE")), br(90, ("Blanc", "NOLAY"))], distance="100 m"),
    d42([br(0, ("Vert", "DIJON"))], distance="200 m"),
    d42([br(-90, ("Jaune", "Déviation")), br(0, ("Bleu", "A 31")), br(90, ("Blanc", "NUITS-SAINT-GEORGES"))],
        hauteur=125.0),
    d42([br(-135, ("Blanc", "VOLNAY")), br(-60, ("Blanc", "POMMARD")), br(0, ("Blanc", "MEURSAULT")),
         br(75, ("Blanc", "SANTENAY"))], hauteur=80.0),
    d42([br(-90, ("Blanc", "ARNAY-LE-DUC", "POUILLY-EN-AUXOIS"), ("Vert", "AUTUN")),
         br(0, ("Vert", "DIJON"), ("Blanc", "GEVREY-CHAMBERTIN", "~zone d'activités"), ("Jaune", "Bis")),
         br(90, ("Bleu", "A 6"), ("Vert", "PARIS"))]),
    d42([br(-45, ("Blanc", "SAULIEU")), br(45, ("Blanc", "SEMUR-EN-AUXOIS"))]),
    d42([br(-60, ("Blanc", "PONTAILLER S/ SAÔNE")), br(0, ("Blanc", "S^T JEAN DE LOSNE")),
         br(60, ("Blanc", "~lac Kir", "~camping"))], hauteur=62.5, distance="50 m"),
    d42([br(4, ("Blanc", "SOMBERNON")), br(90, ("Blanc", "VITTEAUX"))]),
    # D42a à tronc courbe
    d42([br(-25, ("Blanc", "SAULIEU")), br(90, ("Blanc", "SEMUR"))]),
    d42([br(30, ("Vert", "BEAUNE")), br(-90, ("Blanc", "NOLAY"))]),
    d42([br(-25, ("Vert", "DIJON")), br(-90, ("Blanc", "FIXIN")), br(70, ("Blanc", "COUCHEY"))]),
    d42([br(20, ("Vert", "DIJON")), br(-90, ("Blanc", "FIXIN", "~église")), br(60, ("Blanc", "BROCHON")),
         br(110, ("Blanc", "CHAMBOLLE-MUSIGNY"))], hauteur=125.0),
    d42([br(-40, ("Vert", "BEAUNE")), br(-75, ("Blanc", "CORTON")), br(-120, ("Blanc", "SAVIGNY LES BEAUNE")),
         br(55, ("Blanc", "PERNAND"))]),
    d42([br(10, ("Blanc", "MIREBEAU")), br(-45, ("Blanc", "IS-SUR-TILLE"), ("Vert", "LANGRES")),
         br(-100, ("Blanc", "SELONGEY"))], distance="300 m"),
    d42([br(44, ("Bleu", "A 31")), br(-20, ("Blanc", "GENLIS")), br(90, ("Blanc", "AUXONNE", "DOLE"))],
        hauteur=80.0),
    d42([br(5, ("Blanc", "VENAREY-LES-LAUMES")), br(-90, ("Blanc", "FLAVIGNY"))]),
    d42([br(-5, ("Blanc", "MONTBARD")), br(90, ("Blanc", "CHÂTILLON-SUR-SEINE"))]),
    # D42b
    d42([br(-90, ("Blanc", "AUTUN")), br(90, ("Blanc", "SEURRE"))], True),
    d42([br(-90, ("Blanc", "AUTUN")), br(0, ("Vert", "DIJON")), br(90, ("Blanc", "GEVREY-CHAMBERTIN"))], True),
    d42([br(-90, ("Blanc", "NOLAY")), br(-35, ("Vert", "BEAUNE")), br(35, ("Vert", "DIJON")),
         br(90, ("Blanc", "SEURRE", "~zone industrielle"))], True, "100 m"),
    d42([br(-90, ("Blanc", "CHENÔVE")), br(-45, ("Blanc", "MARSANNAY-LA-CÔTE")), br(0, ("Vert", "DIJON")),
         br(45, ("Blanc", "LONGVIC")), br(90, ("Blanc", "PERRIGNY"))], True),
    d42([br(-30, ("Vert", "TROYES"), ("Blanc", "CHÂTILLON")), br(30, ("Bleu", "A 38"), ("Jaune", "Bis"))], True),
    d42([br(-135, ("Blanc", "LADOIX-SERRIGNY")), br(135, ("Blanc", "ALOXE-CORTON"))], True, hauteur=62.5),
    d42([br(0, ("Blanc", "~parc des expositions"))], True, "80 m", 160.0),
    d42([br(-100, ("Vert", "CHAGNY"), ("Blanc", "MERCEUIL", "TAILLY", "~golf")), br(-20, ("Bleu", "A 6")),
         br(20, ("Blanc", "BLIGNY-LÈS-BEAUNE")), br(100, ("Blanc", "COMBERTAULT"))], True, hauteur=125.0),
    d42([br(0, ("Blanc", "BOURG")), br(90, ("Blanc", "~aire d'accueil"))], True, "1,5 km", 250.0),
    # Refus
    d42([]),
    d42([br(0, ("Blanc", ""))]),
    d42([br(0, ("Blanc", "BEAUNE ★"))]),
    d42([br(0, ("Blanc", "BEAUNE"))], distance=""),
    # D43
    d43([reg("Vert", "ToutDroit", "DIJON")]),
    d43([reg("Vert", "ToutDroit", "DIJON"), reg("Blanc", "Droite", "NUITS S^T GEORGES", "~zone artisanale"),
         reg("Blanc", "Gauche", "CHAMBŒUF")]),
    d43([reg("Bleu", "ObliqueDroite", "A 31"), reg("Vert", "ToutDroit", "BEAUNE")]),
    d43([reg("Blanc", "Gauche", "SAULIEU")], route="D 977"),
    d43([reg("Blanc", "ObliqueGauche", "PRÉCY-SOUS-THIL"), reg("Blanc", "ObliqueGauche", "VITTEAUX")]),
    d43([reg("Jaune", "Droite", "Déviation", "~poids lourds"), reg("Jaune", "Droite", "Bis")], hauteur=125.0),
    d43([reg("Blanc", "ObliqueDroite", "SELONGEY", "GRANCEY-LE-CHÂTEAU", "IS-SUR-TILLE", "~lac"),
         reg("Vert", "ObliqueGauche", "LANGRES"), reg("Bleu", "Gauche", "PARIS", "AUXERRE")], route="E 17",
        hauteur=80.0),
    d43([reg("Blanc", "ToutDroit", "AIGNAY-LE-DUC")], route="N 71", hauteur=200.0),
    d43([reg("Blanc", "Droite", "ÉCHENON")], route="C 4", hauteur=40.0),
    # Refus
    d43([]),
    d43([reg("Blanc", "Droite", "BEAUNE")], route="{SU4}"),
]


def main():
    if not shutil.which("hb-shape"):
        sys.exit("hb-shape est nécessaire : sans lui, le Python met les lettres en place autrement.")
    cas_calcules = [cas(s) for s in SAISIES]
    lignes = ",\n".join(json.dumps(c, separators=(",", ":"), ensure_ascii=False, allow_nan=False) for c in cas_calcules)
    texte = f'{{"cas":[\n{lignes}\n]}}\n'
    SORTIE.write_text(texte, encoding="utf-8")
    refus = sum("erreur" in c for c in cas_calcules)
    print(f"direction.json : {len(texte) / 1000:.0f} Ko, {len(cas_calcules)} cas dont {refus} refus")


if __name__ == "__main__":
    main()
