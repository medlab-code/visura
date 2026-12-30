// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux de présignalisation diagrammatique D42a (carrefour) et D42b (giratoire) (`d42.py`), sans encart cyclable
//! ni symbole. Carrefour dont la direction principale est oblique : le tronc se courbe vers elle ; sinon le schéma est
//! en croix.

use super::dimensions::{UNITES_PAR_MM, normaliser};
use super::fleches::{StyleFond, style};
use super::ligne::{Ligne, vectoriser};
use super::polices::Police;
use super::trace::{BLANC, NOIR, assembler, borde, ecrire, plein, pose, rect_arrondi};
use super::tronc::{FUT_PRINCIPAL, TroncCourbe, fleche_de_branche};
use super::{
    ANGLE_MAX, BLOCS_MAX, BRANCHES_MAX, Branche, Compose, ECART_DES_BRANCHES,
    composer_les_destinations, saisie,
};

// En multiples de Hb.
const LISTEL: f64 = 0.25;
const RAYON: f64 = 0.45;
const MARGE: f64 = 0.85;
const LARGEUR_DE_BRANCHE: f64 = 0.70;
const ANNEAU: [f64; 2] = [2.00, 3.50]; // rayons intérieur et extérieur du giratoire
const ECART_DES_BLOCS: f64 = 0.25;
/// Zones cliquables : marge autour des mentions, longueur et demi-largeur prises à la flèche.
const MARGE_DE_ZONE: f64 = 0.20;
const LONGUEUR_DE_ZONE: f64 = 2.20;
const DEMI_LARGEUR_DE_ZONE: f64 = 0.90;
/// Angles que prend l'entrée d'un giratoire : l'anneau y est ouvert (degrés).
const ENTREE_DU_GIRATOIRE: [f64; 2] = [-157.5, -112.5];

/// Une couleur d'une branche, mesurée.
struct Bloc {
    style: StyleFond,
    /// Hauteur des lettres, en unités SVG.
    hc: f64,
    lignes: Vec<Ligne>,
    largeur: f64,
    hauteur: f64,
}

impl Bloc {
    /// Sur un fond de couleur, les destinations sont dans un encart (le panneau est blanc).
    fn est_encart(&self) -> bool {
        self.style.fond != BLANC
    }

    fn hauteur_du_texte(&self) -> f64 {
        let n = self.lignes.len() as f64;
        n * self.hc + (n - 1.0) * 0.42 * self.hc
    }

    fn marge_laterale(&self) -> f64 {
        if self.est_encart() {
            0.45 * self.hc
        } else {
            0.0
        }
    }
}

/// Une branche et ses blocs, empilés.
struct Etat {
    angle: f64,
    blocs: Vec<Bloc>,
    largeur: f64,
    hauteur: f64,
    /// Mention au-dessus de la pointe, et non à côté.
    haute: bool,
    /// 1 à droite du tronc, -1 à gauche.
    cote: f64,
    /// Hauteur du raccord d'une branche secondaire au tronc courbe.
    raccord: f64,
}

#[derive(Clone, Copy)]
enum Alignement {
    Gauche,
    Droite,
    Centre,
}

/// Coin haut gauche de la pile d'une branche.
struct Boite {
    x: f64,
    y: f64,
    alignement: Alignement,
    /// Pointe de la flèche de la branche.
    pointe: [f64; 2],
}

/// Le schéma placé, centré sur le carrefour.
struct Placement {
    boites: Vec<Boite>,
    traces: Vec<String>,
    min: [f64; 2],
    max: [f64; 2],
}

struct Schema {
    hb: f64,
    giratoire: bool,
    deux_hautes: bool,
    tronc: Option<TroncCourbe>,
    etats: Vec<Etat>,
}

fn verifier(giratoire: bool, branches: &[Branche]) -> Result<(), String> {
    if branches.is_empty() {
        return Err("Au moins une branche est nécessaire.".into());
    }
    if branches.len() > BRANCHES_MAX {
        return Err(format!("{BRANCHES_MAX} branches au plus."));
    }
    // Un angle qui n'est pas un nombre n'est dans aucun intervalle.
    if !branches
        .iter()
        .all(|b| (-ANGLE_MAX..=ANGLE_MAX).contains(&b.angle))
    {
        return Err(format!(
            "L'angle d'une branche va de -{ANGLE_MAX} à {ANGLE_MAX} degrés."
        ));
    }
    let [debut, fin] = ENTREE_DU_GIRATOIRE;
    if giratoire && branches.iter().any(|b| b.angle > debut && b.angle < fin) {
        return Err(format!(
            "Un giratoire n'a pas de branche au-delà de {:.0}° à gauche : c'est la place de l'entrée.",
            -fin.ceil()
        ));
    }
    for (rang, branche) in branches.iter().enumerate() {
        if branches[..rang]
            .iter()
            .any(|autre| (autre.angle - branche.angle).abs() < ECART_DES_BRANCHES)
        {
            return Err(format!(
                "Deux branches sont à moins de {ECART_DES_BRANCHES}° l'une de l'autre."
            ));
        }
    }
    Ok(())
}

fn mesurer(branche: &Branche, hb_mm: f64) -> Result<Etat, String> {
    let blocs = &branche.blocs;
    if !(1..=BLOCS_MAX).contains(&blocs.len()) {
        return Err(format!("Chaque branche porte de 1 à {BLOCS_MAX} couleurs."));
    }
    let blocs = blocs
        .iter()
        .enumerate()
        .map(|(rang, bloc)| {
            let style = style(bloc.fond);
            if blocs[..rang].iter().any(|autre| autre.fond == bloc.fond) {
                return Err(format!(
                    "Deux blocs {} sur une branche : regroupez leurs destinations.",
                    style.nom
                ));
            }
            let hc = style.hc(hb_mm) * UNITES_PAR_MM;
            let lignes = composer_les_destinations(&bloc.mentions, &style, hc)?;
            let mut mesure = Bloc {
                style,
                hc,
                lignes,
                largeur: 0.0,
                hauteur: 0.0,
            };
            let texte = mesure.lignes.iter().map(Ligne::largeur).fold(0.0, f64::max);
            mesure.largeur = texte + 2.0 * mesure.marge_laterale();
            let marge = if mesure.est_encart() { 0.35 * hc } else { 0.0 };
            mesure.hauteur = mesure.hauteur_du_texte() + 2.0 * marge;
            Ok(mesure)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let ecart = ECART_DES_BLOCS * hb_mm * UNITES_PAR_MM;
    Ok(Etat {
        angle: branche.angle,
        largeur: blocs.iter().map(|b| b.largeur).fold(0.0, f64::max),
        hauteur: blocs.iter().map(|b| b.hauteur).sum::<f64>() + ecart * (blocs.len() - 1) as f64,
        blocs,
        haute: false,
        cote: 1.0,
        raccord: 0.0,
    })
}

impl Schema {
    fn new(giratoire: bool, mut etats: Vec<Etat>, hb: f64) -> Self {
        // La direction principale d'un carrefour, la plus proche de la verticale, courbe le tronc si elle est oblique.
        let principale = (0..etats.len())
            .min_by(|&a, &b| etats[a].angle.abs().total_cmp(&etats[b].angle.abs()))
            .filter(|&i| !giratoire && (5.0..45.0).contains(&etats[i].angle.abs()));
        let tronc = principale.map(|i| TroncCourbe::new(etats[i].angle, hb));
        let axe = principale.map(|i| etats[i].angle);
        for (i, etat) in etats.iter_mut().enumerate() {
            etat.haute = match principale {
                Some(p) => i == p,
                None => etat.angle.abs() < 45.0,
            };
            etat.cote = match axe {
                Some(axe) if etat.angle >= axe => 1.0,
                Some(_) => -1.0,
                None => etat.angle.signum(),
            };
        }
        let deux_hautes = tronc.is_none() && etats.iter().filter(|e| e.haute).count() >= 2;
        let mut schema = Self {
            hb,
            giratoire,
            deux_hautes,
            tronc,
            etats,
        };
        schema.raccorder();
        schema
    }

    /// Hauteurs des raccords au tronc courbe : du côté vers lequel il se courbe, les branches partent sous la courbe ;
    /// en face, à sa fin. D'un même côté, la plus écartée est la plus basse, et les mentions ne se touchent pas.
    fn raccorder(&mut self) {
        let Some(tronc) = &self.tronc else {
            return;
        };
        let hb = self.hb;
        for cote in [-1.0, 1.0] {
            let mut y = if cote == tronc.sens { 4.43 } else { 0.42 } * hb;
            let mut du_cote: Vec<&mut Etat> = self
                .etats
                .iter_mut()
                .filter(|e| !e.haute && e.cote == cote)
                .collect();
            du_cote.sort_by(|a, b| a.angle.abs().total_cmp(&b.angle.abs()));
            // (hauteur de la pointe, hauteur de la mention) de la branche précédente.
            let mut precedente: Option<(f64, f64)> = None;
            for etat in du_cote {
                let cosinus = etat.angle.to_radians().cos();
                if let Some((pointe, hauteur)) = precedente {
                    y += 3.0 * hb;
                    let voulu = pointe + (hauteur + etat.hauteur) / 2.0 + 0.7 * hb;
                    y = y.max(voulu + tronc.longueur_laterale(tronc.y_debut) * cosinus);
                }
                etat.raccord = y;
                precedente = Some((y - tronc.longueur_laterale(y) * cosinus, etat.hauteur));
            }
        }
    }

    /// Place flèches et mentions, les branches hautes rehaussées de `rehausse`.
    fn placer(&self, rehausse: f64) -> Placement {
        let hb = self.hb;
        let [_, r_ext] = ANNEAU.map(|r| r * hb);
        let rayon = if self.giratoire { r_ext } else { hb };
        let mut placement = Placement {
            boites: Vec::new(),
            traces: Vec::new(),
            min: [-rayon; 2],
            max: [rayon; 2],
        };
        for etat in &self.etats {
            let rad = etat.angle.to_radians();
            let [ux, uy] = [rad.sin(), -rad.cos()];
            let extra = if etat.haute { rehausse } else { 0.0 };
            let [xp, yp] = match &self.tronc {
                Some(tronc) if etat.haute => {
                    // Le fût recouvre à peine la fin de la courbe, sans couture visible.
                    let depart = [tronc.x_fin - 0.02 * hb * ux, -0.02 * hb * uy];
                    let fut = FUT_PRINCIPAL * hb + extra;
                    let (d, pointe) = fleche_de_branche(depart, [ux, uy], fut, tronc.largeur, hb);
                    placement.traces.push(d);
                    pointe
                }
                Some(tronc) => {
                    let (traces, pointe) = tronc.laterale(etat.angle, etat.raccord, etat.cote);
                    placement.traces.extend(traces);
                    pointe
                }
                None => {
                    let (depart, largeur, fut) = if self.giratoire {
                        let bord = r_ext - 0.18 * hb;
                        let fut = if self.deux_hautes && etat.haute {
                            3.20
                        } else {
                            2.80
                        };
                        ([bord * ux, bord * uy], LARGEUR_DE_BRANCHE, fut)
                    } else {
                        let tout_droit = etat.angle.abs() < 5.0;
                        let largeur = if tout_droit { 0.85 } else { LARGEUR_DE_BRANCHE };
                        ([0.0, 0.0], largeur, 3.80)
                    };
                    let fut = fut * hb + extra;
                    let (d, pointe) = fleche_de_branche(depart, [ux, uy], fut, largeur * hb, hb);
                    placement.traces.push(d);
                    pointe
                }
            };
            let boite = self.boite(etat, [xp, yp]);
            placement.etendre([xp - 1.1 * hb, yp - 1.1 * hb]);
            placement.etendre([xp + 1.1 * hb, yp + 1.1 * hb]);
            placement.etendre([boite.x, boite.y]);
            placement.etendre([boite.x + etat.largeur, boite.y + etat.hauteur]);
            placement.boites.push(boite);
        }
        placement
    }

    /// La pile d'une branche dont la pointe est en `[xp, yp]`.
    fn boite(&self, etat: &Etat, [xp, yp]: [f64; 2]) -> Boite {
        let (hb, w, h) = (self.hb, etat.largeur, etat.hauteur);
        let au_dessus = yp - 0.70 * hb - h;
        let (x, y, alignement) = if !etat.haute && etat.cote < 0.0 {
            (xp - 0.72 * hb - w, yp - h / 2.0, Alignement::Droite)
        } else if !etat.haute {
            (xp + 0.72 * hb, yp - h / 2.0, Alignement::Gauche)
        } else if self.deux_hautes && etat.angle < 0.0 {
            let x = (xp + 0.30 * hb).min(-0.55 * hb) - w;
            (x, au_dessus, Alignement::Droite)
        } else if self.deux_hautes && etat.angle > 0.0 {
            let x = (xp - 0.30 * hb).max(0.55 * hb);
            (x, au_dessus, Alignement::Gauche)
        } else {
            (xp - w / 2.0, au_dessus, Alignement::Centre)
        };
        Boite {
            x,
            y,
            alignement,
            pointe: [xp, yp],
        }
    }

    /// Placement, les branches hautes rehaussées si elles s'approchent trop des mentions latérales.
    fn disposer(&self) -> Placement {
        let placement = self.placer(0.0);
        let piles = || self.etats.iter().zip(&placement.boites);
        let bas_des_hautes = piles()
            .filter(|(e, _)| e.haute)
            .map(|(e, b)| b.y + e.hauteur)
            .reduce(f64::max);
        let haut_des_laterales = piles()
            .filter(|(e, _)| !e.haute)
            .map(|(_, b)| b.y)
            .reduce(f64::min);
        match (bas_des_hautes, haut_des_laterales) {
            (Some(bas), Some(haut)) if haut - bas < 0.85 * self.hb => {
                self.placer(0.85 * self.hb - (haut - bas) + 0.30 * self.hb)
            }
            _ => placement,
        }
    }

    fn mentions_en_conflit(&self, placement: &Placement) -> bool {
        let piles: Vec<_> = self.etats.iter().zip(&placement.boites).collect();
        piles.iter().enumerate().any(|(rang, (e, b))| {
            piles[..rang].iter().any(|(f, c)| {
                b.x < c.x + f.largeur
                    && c.x < b.x + e.largeur
                    && b.y < c.y + f.hauteur
                    && c.y < b.y + e.hauteur
            })
        })
    }

    /// Bas du schéma et de son tronc d'entrée ; `zone_de_distance` : hauteur réservée en bas à gauche.
    fn bas(&self, placement: &Placement, zone_de_distance: f64) -> f64 {
        let hb = self.hb;
        let minimum = if self.giratoire {
            (ANNEAU[1] + 2.6) * hb
        } else {
            3.4 * hb
        };
        let mut bas = (placement.max[1] + 1.1 * hb).max(minimum);
        if let Some(tronc) = &self.tronc {
            let raccord = self.etats.iter().map(|e| e.raccord).fold(0.0, f64::max);
            bas = bas.max(raccord + 2.2 * hb).max(tronc.y_debut + 1.1 * hb);
        }
        // La distance ne colle pas sous la mention d'une branche de gauche.
        self.etats
            .iter()
            .zip(&placement.boites)
            .filter(|(e, _)| !e.haute && e.cote < 0.0)
            .map(|(e, b)| b.y + e.hauteur + zone_de_distance)
            .fold(bas, f64::max)
    }

    /// Anneau (ouvert en bas à gauche) et tronc d'entrée, jusqu'en `y_bas`.
    fn entree(&self, y_bas: f64) -> Vec<String> {
        let hb = self.hb;
        let mut traces = Vec::new();
        let (haut, largeur) = if self.giratoire {
            let [r_int, r_ext] = ANNEAU.map(|r| r * hb);
            traces.push(anneau(r_int, r_ext));
            (r_ext - 0.18 * hb, LARGEUR_DE_BRANCHE)
        } else if self.etats.iter().any(|e| e.angle.abs() < 5.0) {
            (0.0, 0.85)
        } else {
            (0.0, LARGEUR_DE_BRANCHE)
        };
        let y_bas = y_bas + 1.0;
        traces.push(match &self.tronc {
            Some(tronc) => tronc.chemin(y_bas),
            None => {
                let demi = largeur * hb / 2.0;
                format!(
                    "M {:.1},{haut:.1} H {demi:.1} V {y_bas:.1} H {:.1} Z",
                    -demi, -demi
                )
            }
        });
        traces
    }
}

/// Anneau de giratoire ouvert sur l'entrée, des angles SVG 112,5° à 157,5°.
fn anneau(r_int: f64, r_ext: f64) -> String {
    let point = |r: f64, degres: f64| {
        let a = degres.to_radians();
        format!("{:.1},{:.1}", r * a.cos(), r * a.sin())
    };
    format!(
        "M {} A {r_ext:.1},{r_ext:.1} 0 1 0 {} L {} A {r_int:.1},{r_int:.1} 0 1 1 {} Z",
        point(r_ext, 112.5),
        point(r_ext, 157.5),
        point(r_int, 157.5),
        point(r_int, 112.5),
    )
}

impl Placement {
    fn etendre(&mut self, point: [f64; 2]) {
        for (i, v) in point.into_iter().enumerate() {
            self.min[i] = self.min[i].min(v);
            self.max[i] = self.max[i].max(v);
        }
    }
}

/// Pile des blocs d'une branche, de largeur `largeur`, son coin haut gauche en `[x, y]`.
fn dessiner_pile(
    etat: &Etat,
    alignement: Alignement,
    [x, mut y]: [f64; 2],
    hb: f64,
) -> Vec<String> {
    let mut elements = Vec::new();
    for bloc in &etat.blocs {
        let jeu = etat.largeur - bloc.largeur;
        let x = x + match alignement {
            Alignement::Gauche => 0.0,
            Alignement::Droite => jeu,
            Alignement::Centre => jeu / 2.0,
        };
        if bloc.est_encart() {
            let cadre = rect_arrondi(x, y, bloc.largeur, bloc.hauteur, [0.0; 4]);
            elements.push(plein(bloc.style.fond, &cadre));
        }
        let mut base = y + (bloc.hauteur - bloc.hauteur_du_texte()) / 2.0 + bloc.hc;
        for ligne in &bloc.lignes {
            elements.push(ecrire(
                ligne,
                x + bloc.marge_laterale(),
                base,
                bloc.style.encre,
            ));
            base += bloc.hc + 0.42 * bloc.hc;
        }
        y += bloc.hauteur + ECART_DES_BLOCS * hb;
    }
    elements
}

pub fn composer(
    giratoire: bool,
    branches: &[Branche],
    distance: &str,
    hb_mm: f64,
) -> Result<Compose, String> {
    verifier(giratoire, branches)?;
    let etats = branches
        .iter()
        .map(|b| mesurer(b, hb_mm))
        .collect::<Result<Vec<_>, _>>()?;
    let hb = hb_mm * UNITES_PAR_MM;
    // Distance d'implantation en L4 claire (IISR 1re partie, art. 11 § E), dans une équerre en bas à gauche.
    let distance = vectoriser(Police::L4Clair, saisie(distance, "Distance")?, hb, false)?;
    let [w_equerre, h_equerre] = [distance.largeur() + 1.15 * hb, hb + 0.90 * hb];

    let schema = Schema::new(giratoire, etats, hb);
    let placement = schema.disposer();
    if schema.mentions_en_conflit(&placement) {
        return Err(
            "Les mentions de deux branches se chevauchent : écartez les branches ou réduisez les textes."
                .into(),
        );
    }
    let mut bas = schema.bas(&placement, h_equerre + 0.70 * hb);
    let listel = LISTEL * hb;
    let mut gauche = placement.min[0].min(-w_equerre - 1.3 * hb) - MARGE * hb - listel;
    let mut droite = placement.max[0] + MARGE * hb + listel;
    let mut haut = placement.min[1] - MARGE * hb - listel;

    // Dimensions normalisées, l'espace ajouté réparti à parts égales ; le tronc d'entrée descend jusqu'au bord.
    let [largeur, hauteur] = [droite - gauche, bas + listel - haut];
    let (longueur, hauteurs) = normaliser(
        &[hauteur / UNITES_PAR_MM],
        |_| largeur / UNITES_PAR_MM,
        false,
    );
    let dx = (longueur * UNITES_PAR_MM - largeur) / 2.0;
    let dy = (hauteurs[0] * UNITES_PAR_MM - hauteur) / 2.0;
    gauche -= dx;
    droite += dx;
    haut -= dy;
    bas += dy;

    let [w, h] = [droite - gauche, bas + listel - haut];
    if !(w.is_finite() && h.is_finite()) {
        return Err("Ces branches ne donnent pas de schéma : changez leurs angles.".into());
    }
    let r = RAYON * hb;
    let r_int = (r - listel).max(0.0);
    let mut elements = vec![
        borde(NOIR, &rect_arrondi(0.0, 0.0, w, h, [r; 4])),
        plein(
            BLANC,
            &rect_arrondi(
                listel,
                listel,
                w - 2.0 * listel,
                h - 2.0 * listel,
                [r_int; 4],
            ),
        ),
    ];
    for d in schema.entree(bas).iter().chain(&placement.traces) {
        elements.push(pose(d, -gauche, -haut, NOIR));
    }
    for (etat, boite) in schema.etats.iter().zip(&placement.boites) {
        let coin = [boite.x - gauche, boite.y - haut];
        elements.extend(dessiner_pile(etat, boite.alignement, coin, hb));
    }

    let ep = 0.18 * hb;
    let [ex, ey] = [listel, h - listel - h_equerre];
    let equerre = format!(
        "M {ex:.1},{ey:.1} H {:.1} V {:.1} H {:.1} V {:.1} H {ex:.1} Z",
        ex + w_equerre,
        ey + h_equerre,
        ex + w_equerre - ep,
        ey + ep,
    );
    elements.push(plein(NOIR, &equerre));
    elements.push(ecrire(
        &distance,
        ex + (w_equerre - ep - distance.largeur()) / 2.0,
        ey + ep + (h_equerre - ep + hb) / 2.0,
        NOIR,
    ));
    let mut compose = assembler(w / UNITES_PAR_MM, h / UNITES_PAR_MM, &elements);
    let paires = schema.etats.iter().zip(&placement.boites);
    for (partie, (etat, boite)) in paires.enumerate() {
        let [zone_des_mentions, zone_de_la_fleche] = zones_d_une_branche(etat, boite, hb);
        for [x, y, l, h] in [zone_des_mentions, zone_de_la_fleche] {
            compose.ajouter_une_zone(partie, [x - gauche, y - haut, l, h]);
        }
    }
    Ok(compose)
}

/// Les rectangles cliquables d'une branche, avant le décalage du dessin : ses mentions, puis le bout de sa flèche.
fn zones_d_une_branche(etat: &Etat, boite: &Boite, hb: f64) -> [[f64; 4]; 2] {
    let marge = MARGE_DE_ZONE * hb;
    let mentions = [
        boite.x - marge,
        boite.y - marge,
        etat.largeur + 2.0 * marge,
        etat.hauteur + 2.0 * marge,
    ];
    let angle = etat.angle.to_radians();
    let [xp, yp] = boite.pointe;
    let pied = [
        xp - LONGUEUR_DE_ZONE * hb * angle.sin(),
        yp + LONGUEUR_DE_ZONE * hb * angle.cos(),
    ];
    let demi = DEMI_LARGEUR_DE_ZONE * hb;
    let [x, y] = [xp.min(pied[0]) - demi, yp.min(pied[1]) - demi];
    let fleche = [x, y, xp.max(pied[0]) + demi - x, yp.max(pied[1]) + demi - y];
    [mentions, fleche]
}
