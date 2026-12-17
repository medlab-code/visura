# SPDX-FileCopyrightText: 2026 Cédric COCHART
# SPDX-License-Identifier: GPL-2.0-or-later
"""Écran d'accueil et bandeau de Visura (fond transparent) : nom, règle graduée, icône et version.

Repris de Trajecta (`assets/composer-accueil.py`) : nom en Outfit gras, « i » et « a » en dégradé partagé (vert →
jaune, puis jaune → rouge) avec un néon discret, ligne de cote derrière le nom, règle graduée entre deux repères.

Le texte est mis en forme par HarfBuzz (crénage, liaisons) puis converti en tracés (fontTools) : le SVG produit ne
dépend d'aucune police installée. À lancer avec l'environnement `~/.cache/trajecta-logo-venv` :
`~/.cache/trajecta-logo-venv/bin/python -I composer-accueil.py`.
"""

import itertools
import re
import tomllib
from pathlib import Path

import uharfbuzz as hb
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

OUTFIT = str(Path.home() / '.local/share/fonts/trajecta-essais/Outfit[wght].ttf')  # OFL, Google Fonts
INTER = '/usr/share/fonts/rsms-inter-fonts/Inter-Medium.ttf'  # OFL, paquet Fedora
ICI = Path(__file__).parent
# Numéro de version lu dans le Cargo.toml de l'espace de travail : relancer ce script à chaque changement de version.
VERSION = tomllib.loads((ICI / '../Cargo.toml').read_text())['workspace']['package']['version']
LARGEUR, HAUTEUR = 720, 600  # HAUTEUR : zone des filtres ; la hauteur de l'image est calculée (mise en page serrée)
MARGE = 28  # marge haute et basse (place pour l'ombre et le néon)
ECART = 26  # entre la règle et l'icône, puis entre l'icône et la version
COTE_ICONE = 220
ENCRE_ICONE = (8 / 256, 248 / 256)  # haut et bas du dessin dans le carré de l'icône (mesurés sur icone.svg)
CENTRE_X = LARGEUR / 2
LIGNE_DE_BASE = 150
LARGEUR_NOM = 440  # largeur du nom (avances des glyphes), en px
ENCRE = '#1e2a3a'  # contour foncé, comme celui de l'aiguille de l'icône
DEGRADE = ((0.0, (0x1f, 0x93, 0x84)), (0.5, (0xe0, 0xa9, 0x3b)), (1.0, (0xe6, 0x39, 0x46)))
ROUGE_SEUIL = '#ff2d55'
OPACITE_COTE = 0.22


def couleur(t):
    """Couleur du dégradé de l'icône (vert, jaune, rouge) à la fraction t."""
    t = min(1.0, max(0.0, t))
    for (ta, ca), (tb, cb) in itertools.pairwise(DEGRADE):
        if t <= tb:
            u = (t - ta) / (tb - ta)
            return '#' + ''.join(f'{round(a + u * (b - a)):02x}' for a, b in zip(ca, cb))
    return '#e63946'


def texte(chemin, chaine, taille, approche=0.0, graisse=None):
    """Glyphes de `chaine` centrés sur CENTRE_X, sur la ligne de base LIGNE_DE_BASE.

    Renvoie (tracé de tout le texte, liste de (indice du caractère, tracé, cadre (x0, y0, x1, y1)) par glyphe,
    (gauche, droite) selon les avances des glyphes)."""
    police_hb = hb.Font(hb.Face(Path(chemin).read_bytes()))
    police = TTFont(chemin)
    if graisse is not None and 'fvar' in police:
        police_hb.set_variations({'wght': graisse})
        police = instantiateVariableFont(police, {'wght': graisse})
    tampon = hb.Buffer()
    tampon.add_str(chaine)
    tampon.guess_segment_properties()
    hb.shape(police_hb, tampon, {'kern': True, 'liga': True})
    glyphes, noms = police.getGlyphSet(), police.getGlyphOrder()
    echelle = taille / police['head'].unitsPerEm
    avance = sum(p.x_advance for p in tampon.glyph_positions) * echelle + approche * (len(tampon.glyph_infos) - 1)
    x = gauche = CENTRE_X - avance / 2
    tout, par_glyphe = [], []
    for info, pos in zip(tampon.glyph_infos, tampon.glyph_positions):
        transformation = (echelle, 0, 0, -echelle, x + pos.x_offset * echelle, LIGNE_DE_BASE - pos.y_offset * echelle)
        plume, bornes = SVGPathPen(glyphes), BoundsPen(glyphes)
        glyphes[noms[info.codepoint]].draw(TransformPen(plume, transformation))
        glyphes[noms[info.codepoint]].draw(TransformPen(bornes, transformation))
        tout.append(plume.getCommands())
        par_glyphe.append((info.cluster, plume.getCommands(), bornes.bounds or (x, LIGNE_DE_BASE, x, LIGNE_DE_BASE)))
        x += pos.x_advance * echelle + approche
    return ' '.join(tout), par_glyphe, (gauche, x - approche)


def icone(x, y, cote):
    """Icône de Visura (assets/icone.svg) en groupe déplacé et mis à l'échelle (pas de <svg> imbriqué, que le
    moteur SVG de Qt, celui de Gwenview, n'affiche pas), identifiants préfixés pour éviter les doublons."""
    source = (ICI / 'icone.svg').read_text()
    source = re.sub(r'<\?xml.*?\?>', '', source)
    source = re.sub(r'<!--.*?-->', '', source, flags=re.DOTALL).strip()
    for ident in ('vitesse', 'halo'):
        source = source.replace(f'id="{ident}"', f'id="i-{ident}"').replace(f'url(#{ident})', f'url(#i-{ident})')
    source = source.replace('<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">',
                            f'<g transform="translate({x:g} {y:g}) scale({cote / 256:g})">')
    return source.removesuffix('</svg>') + '</g>'


def filtre(ident, contenu):
    return (f'<filter id="{ident}" filterUnits="userSpaceOnUse" x="0" y="0" width="{LARGEUR}" height="{HAUTEUR}">'
            f'{contenu}</filter>')


LUEUR = filtre('lueur', '<feGaussianBlur stdDeviation="3" result="f"/><feMerge><feMergeNode in="f"/>'
                        '<feMergeNode in="SourceGraphic"/></feMerge>')
OMBRE = filtre('ombre', '<feGaussianBlur in="SourceAlpha" stdDeviation="5" result="f"/><feOffset dy="2" result="d"/>'
                        '<feFlood flood-color="#0b1220" flood-opacity="0.75"/>'
                        '<feComposite in2="d" operator="in" result="o"/>'
                        '<feMerge><feMergeNode in="o"/><feMergeNode in="SourceGraphic"/></feMerge>')
NEON = filtre('neon', '<feGaussianBlur stdDeviation="6"/>')


def lettres_blanches(d):
    """Lettres blanches avec un filet foncé très fin et une ombre douce : lisibles sur fond clair comme foncé."""
    return (f'<g filter="url(#ombre)"><path d="{d}" fill="none" stroke="{ENCRE}" stroke-opacity="0.85" '
            f'stroke-width="2" stroke-linejoin="round"/><path d="{d}" fill="#ffffff"/></g>')


def lettre_coloree(d, remplissage):
    """Lettre en couleur avec le même filet ; à la place de l'ombre foncée (qui l'éteindrait), un halo néon discret
    de sa propre couleur."""
    return (f'<path d="{d}" fill="{remplissage}" filter="url(#neon)" opacity="0.8"/>'
            f'<path d="{d}" fill="none" stroke="{ENCRE}" stroke-opacity="0.85" stroke-width="2" '
            f'stroke-linejoin="round"/><path d="{d}" fill="{remplissage}"/>')


def degrade(ident, x1, x2, t1=0.0, t2=1.0):
    """Dégradé horizontal de la règle, de la fraction t1 (en x1) à t2 (en x2)."""
    arrets = ''.join(f'<stop offset="{(t - t1) / (t2 - t1):.3f}" stop-color="{couleur(t)}"/>'
                     for t in [t1] + [i / 10 for i in range(11) if t1 < i / 10 < t2] + [t2])
    return (f'<linearGradient id="{ident}" gradientUnits="userSpaceOnUse" x1="{x1:.1f}" y1="0" x2="{x2:.1f}" y2="0">'
            f'{arrets}</linearGradient>')


def graduations(gauche, droite, y, ecart=12):
    """Règle graduée entre deux repères rouges décollés : une largeur entre ses deux bords."""
    debut, fin, nombre = gauche + ecart, droite - ecart, 45
    traits = []
    for i in range(nombre + 1):
        x, h = debut + (fin - debut) * i / nombre, 16 if i % 5 == 0 else 9
        traits.append(f'<line x1="{x:.1f}" y1="{y}" x2="{x:.1f}" y2="{y + h}" stroke="{couleur(i / nombre)}" '
                      'stroke-width="3.2"/>')
    reperes = ''.join(f'<line x1="{x:.1f}" y1="{y - 5}" x2="{x:.1f}" y2="{y + 21}" stroke="{ROUGE_SEUIL}" '
                      'stroke-width="4"/>' for x in (gauche, droite))
    socle = (f'<line x1="{debut:.1f}" y1="{y}" x2="{fin:.1f}" y2="{y}" stroke="{ENCRE}" stroke-opacity="0.35" '
             'stroke-width="2"/>')
    return socle + ''.join(traits) + f'<g filter="url(#lueur)">{reperes}</g>'


def cote(x0, x1, y, trait, pointe, long_pointe):
    """Ligne de cote : trait à deux pointes, comme sur un plan."""
    g, d = x0 + long_pointe, x1 - long_pointe
    points = [(x0, y), (g, y - pointe / 2), (g, y - trait / 2), (d, y - trait / 2), (d, y - pointe / 2), (x1, y),
              (d, y + pointe / 2), (d, y + trait / 2), (g, y + trait / 2), (g, y + pointe / 2)]
    return 'M ' + ' L '.join(f'{x:.1f},{y:.1f}' for x, y in points) + ' Z'


def accueil(avec_icone=True):
    """SVG de l'écran d'accueil ; sans l'icône ni la version, c'est le bandeau : nom et règle."""
    police = TTFont(OUTFIT)
    _, _, (g, d) = texte(OUTFIT, 'Visura', 100, graisse=700)
    taille = min(146, 100 * LARGEUR_NOM / (d - g))
    _, glyphes, (gauche, droite) = texte(OUTFIT, 'Visura', taille, graisse=700)
    unite = taille / police['head'].unitsPerEm

    autres = ' '.join(d for i, d, _ in glyphes if 'Visura'[i] not in 'ia')
    (a1, c1), (a2, c2) = ((d, c) for i, d, c in glyphes if 'Visura'[i] in 'ia')
    nom = lettres_blanches(autres) + lettre_coloree(a1, 'url(#a1)') + lettre_coloree(a2, 'url(#a2)')

    # Ligne de cote centrée sur la hauteur du « a » (hauteur d'x), symétrique dans l'image.
    y_cote = LIGNE_DE_BASE - police['OS/2'].sxHeight * unite / 2
    h = police['OS/2'].sCapHeight * unite * 0.5
    dessin_cote = (f'<path d="{cote(40, 680, y_cote, h * 0.45, h * 1.5, h * 1.1)}" fill="url(#cote)" '
                     f'opacity="{OPACITE_COTE}"/>')

    # Mise en page serrée, de haut en bas : marge, nom, règle, icône, version, marge.
    haut = LIGNE_DE_BASE - police['OS/2'].sCapHeight * unite - MARGE
    y_regle = round(max(c[3] for _, _, c in glyphes) + 14)
    y_icone = y_regle + 16 + ECART - ENCRE_ICONE[0] * COTE_ICONE
    d_version, versions, _ = texte(INTER, f'Version {VERSION}', 20, approche=1.5)
    haut_version = LIGNE_DE_BASE - min(c[1] for _, _, c in versions)
    bas_icone = y_icone + ENCRE_ICONE[1] * COTE_ICONE if avec_icone else y_regle + 16
    y_version = bas_icone + ECART + haut_version
    hauteur = round((y_version if avec_icone else y_regle + 16) + MARGE - haut)
    defs = (LUEUR + OMBRE + NEON + degrade('a1', c1[0], c1[2], 0, 0.5) + degrade('a2', c2[0], c2[2], 0.5, 1)
            + degrade('cote', 20, 700))
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<!--\nSPDX-FileCopyrightText: 2026 Cédric COCHART\n'
            'SPDX-License-Identifier: GPL-2.0-or-later\n-->\n'
            '<!-- Écran d\'accueil de Visura, produit par composer-accueil.py. Fond transparent ; texte converti en '
            'tracés (polices OFL Outfit et Inter). -->\n'
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{LARGEUR}" height="{hauteur}" '
            f'viewBox="0 {haut:.1f} {LARGEUR} {hauteur}"'
            # Numéro affiché, relu par crates/appli/build.rs : la compilation échoue s'il diffère de Cargo.toml.
            + (f' data-version="{VERSION}"' if avec_icone else '') + '>\n'
            f'<defs>{defs}</defs>\n{dessin_cote}\n{nom}\n{graduations(gauche, droite, y_regle)}\n'
            + (icone(CENTRE_X - COTE_ICONE / 2, round(y_icone, 1), COTE_ICONE) + '\n' if avec_icone else '')
            + (f'<path d="{d_version}" fill="#8593a6" transform="translate(0 {y_version - LIGNE_DE_BASE:.1f})"/>\n'
               if avec_icone else '') + '</svg>\n')


(ICI / 'accueil.svg').write_text(accueil())
(ICI / 'bandeau.svg').write_text(accueil(avec_icone=False))


def planches(source):
    """Planches de présentation de `source` : sur fond blanc (jour) et sur fond foncé (nuit), un fichier chacune."""
    svg = re.sub(r'<\?xml.*?\?>|<!--.*?-->', '', (ICI / source).read_text(), flags=re.DOTALL).strip()
    x, y, largeur, hauteur = re.search(r'viewBox="([\d.-]+) ([\d.-]+) ([\d.-]+) ([\d.-]+)"', svg).groups()
    racine = re.match(r'<svg [^>]*>', svg).group(0)
    for mode, fond in (('jour', '#ffffff'), ('nuit', '#1f1f1f')):
        (ICI / f'planche-{Path(source).stem}-{mode}.svg').write_text(
            '<?xml version="1.0" encoding="UTF-8"?>\n<!--\nSPDX-FileCopyrightText: 2026 Cédric COCHART\n'
            'SPDX-License-Identifier: GPL-2.0-or-later\n-->\n'
            f'<!-- Planche de présentation de {source}, mode {mode} ; produite par composer-accueil.py. -->\n'
            + svg.replace(racine, f'{racine}\n<rect x="{x}" y="{y}" width="{largeur}" height="{hauteur}" '
                                  f'fill="{fond}"/>', 1) + '\n')


planches('accueil.svg')
planches('bandeau.svg')
