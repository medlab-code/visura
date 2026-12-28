// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Géométrie des panneaux posés : pied, orientation, pile des dessins et mâts, dans le repère du sol (est, nord,
//! altitude) ; silhouettes pour la saisie. Le maillage à dessiner est dans `maillage`, les ombres dans `ombre`.

use crate::hauteur::Direction;
use crate::points::Vecteur;
use crate::repere::PointLocal;
use crate::simulation::courbe::Courbe;
use crate::simulation::modeles::{Format, Gamme};
use crate::simulation::objets::{Dessin, ObjetPose, Panneau};
use crate::simulation::reference::Reference;
use crate::simulation::sol::SolSimulation;
use crate::simulation::soleil::Soleil;

mod maillage;
mod ombre;

#[cfg(test)]
mod essais;

pub use maillage::{Element, ScenePanneaux, SommetPanneau};

/// Marge transparente de chaque côté d'une texture de dessin, en part de la texture : choix de Visura, la place de
/// l'anticrénelage.
pub const MARGE_DE_LA_TEXTURE: f64 = 1.0 / 32.0;
/// Jour (m) entre deux dessins d'un support : choix de Visura.
const JOUR: f64 = 0.02;
/// Rayon (m) d'un mât : tube de 60,3 mm (IISR 1re partie, art. 6).
const RAYON_DU_MAT: f64 = 0.030;
/// De l'axe du mât à la face (m) : choix de Visura.
const AXE_DERRIERE_LA_FACE: f64 = 0.05;
/// Le mât s'arrête sous le haut du dessin supérieur (m) : choix de Visura.
const MAT_SOUS_LE_HAUT: f64 = 0.05;
/// Largeur (m) d'un dessin au-delà de laquelle il faut deux mâts, et leur écart à l'axe en part de cette largeur :
/// choix de Visura.
const LARGEUR_A_DEUX_MATS: f64 = 1.30;
const ECART_DES_DEUX_MATS: f64 = 0.3;
/// Exemplaires au plus d'une série : choix de Visura.
const EXEMPLAIRES_MAX: u32 = 30;
/// Demi-pas (m) de la tangente à la référence : choix de Visura.
const DEMI_PAS_DE_TANGENTE: f64 = 0.5;

/// Ce qu'il faut pour placer les panneaux d'une photo.
pub struct Demande<'a> {
    pub sol: &'a SolSimulation,
    pub reference: &'a Reference,
    /// Décalage (m) du milieu de la chaussée à une abscisse : il dit de quel côté est un panneau.
    pub milieu: &'a dyn Fn(f64) -> f64,
    pub objets: &'a [ObjetPose],
    /// (largeur, hauteur) en mètres des dessins importés, à leur rang.
    pub dimensions_importees: &'a [[f64; 2]],
    /// `None` : pas d'ombre.
    pub soleil: Option<Soleil>,
}

/// Un dessin à sa place sur le support.
#[derive(Clone, Copy, Debug)]
struct Plaque {
    dessin: Dessin,
    largeur: f64,
    hauteur: f64,
    /// Du pied au bas du dessin (m).
    bas: f64,
}

/// Un exemplaire d'un panneau posé.
#[derive(Clone, Debug)]
struct Exemplaire {
    pied: PointLocal,
    /// Du pied, dans le repère du sol (m).
    altitude: f64,
    /// Normale unitaire horizontale de la face.
    face: PointLocal,
    /// De haut en bas ; une seule pour un cylindre.
    plaques: Vec<Plaque>,
    cylindre: bool,
}

/// `p` déplacé de `k` fois `v`.
fn avance(p: PointLocal, v: PointLocal, k: f64) -> PointLocal {
    PointLocal {
        est: p.est + k * v.est,
        nord: p.nord + k * v.nord,
    }
}

/// Unitaire horizontal à droite de qui regarde le long de `v`.
fn a_droite_de(v: PointLocal) -> PointLocal {
    let n = v.est.hypot(v.nord).max(1e-12);
    PointLocal {
        est: v.nord / n,
        nord: -v.est / n,
    }
}

fn dimensions(dessin: Dessin, gamme: Gamme, importees: &[[f64; 2]]) -> Option<(f64, f64)> {
    match dessin {
        Dessin::Modele(modele) => Some(modele.dimensions(gamme)),
        Dessin::Importe(rang) => importees.get(rang as usize).map(|&[l, h]| (l, h)),
    }
}

fn est_cylindre(dessin: Dessin) -> bool {
    matches!(dessin, Dessin::Modele(m) if m.fiche().format == Format::Cylindre)
}

/// Les dessins à leur hauteur, de haut en bas. Un cylindre en tête de pile est seul, posé au sol.
fn pile(panneau: &Panneau, importees: &[[f64; 2]]) -> (Vec<Plaque>, bool) {
    let mut plaques: Vec<Plaque> = panneau
        .dessins
        .iter()
        .flatten()
        .filter_map(|&dessin| {
            let (largeur, hauteur) = dimensions(dessin, panneau.gamme, importees)?;
            Some(Plaque {
                dessin,
                largeur,
                hauteur,
                bas: 0.0,
            })
        })
        .collect();
    let cylindre = plaques.first().is_some_and(|p| est_cylindre(p.dessin));
    if cylindre {
        plaques.truncate(1);
        return (plaques, true);
    }
    let mut bas = panneau.hauteur;
    for plaque in plaques.iter_mut().rev() {
        plaque.bas = bas;
        bas += plaque.hauteur + JOUR;
    }
    (plaques, false)
}

/// Normale de la face d'un panneau à droite ou à gauche de la chaussée, la référence allant selon `tangente`.
fn normale_de_la_face(panneau: &Panneau, tangente: PointLocal, a_droite: bool) -> PointLocal {
    let cote = if a_droite { 1.0 } else { -1.0 };
    let droite = a_droite_de(tangente);
    // À droite de la chaussée, la face regarde ceux qui avancent dans le sens de la référence
    let sens = if a_droite != panneau.retourne {
        -1.0
    } else {
        1.0
    };
    let (sin, cos) = panneau.rotation.to_radians().sin_cos();
    PointLocal {
        est: sens * cos * tangente.est + sin * cote * droite.est,
        nord: sens * cos * tangente.nord + sin * cote * droite.nord,
    }
}

fn tangente(courbe: &Courbe, s: f64) -> PointLocal {
    let avant = courbe.point(s - DEMI_PAS_DE_TANGENTE, 0.0);
    let apres = courbe.point(s + DEMI_PAS_DE_TANGENTE, 0.0);
    let (est, nord) = (apres.est - avant.est, apres.nord - avant.nord);
    let n = est.hypot(nord).max(1e-12);
    PointLocal {
        est: est / n,
        nord: nord / n,
    }
}

/// Abscisses sur la courbe des exemplaires : le premier ramené à ses bouts, les suivants omis s'ils en sortent.
fn abscisses(panneau: &Panneau, droit: f64, longueur: f64) -> Vec<f64> {
    let premiere = (droit + panneau.abscisse).clamp(0.0, longueur);
    let Some(repetition) = panneau.repetition else {
        return vec![premiere];
    };
    let suivantes = (1..repetition.nombre.min(EXEMPLAIRES_MAX))
        .map(|k| droit + panneau.abscisse + f64::from(k) * repetition.intervalle)
        .filter(|s| (0.0..=longueur).contains(s));
    std::iter::once(premiere).chain(suivantes).collect()
}

/// Les exemplaires d'un panneau ; aucun s'il n'a pas de dessin connu.
fn exemplaires(demande: &Demande, panneau: &Panneau) -> Vec<Exemplaire> {
    let (plaques, cylindre) = pile(panneau, demande.dimensions_importees);
    if plaques.is_empty() {
        return Vec::new();
    }
    let courbe = demande.reference.courbe();
    let droit = courbe
        .projeter(PointLocal {
            est: 0.0,
            nord: 0.0,
        })
        .0;
    abscisses(panneau, droit, courbe.longueur())
        .into_iter()
        .map(|s| {
            let pied = courbe.point(s, panneau.decalage);
            let a_droite = panneau.decalage >= (demande.milieu)(s - droit);
            Exemplaire {
                pied,
                altitude: demande.sol.altitude(pied) + panneau.pied,
                face: normale_de_la_face(panneau, tangente(courbe, s), a_droite),
                plaques: plaques.clone(),
                cylindre,
            }
        })
        .collect()
}

impl Exemplaire {
    /// Vers la droite de qui lit la face.
    fn travers(&self) -> PointLocal {
        let vers_le_panneau = PointLocal {
            est: -self.face.est,
            nord: -self.face.nord,
        };
        a_droite_de(vers_le_panneau)
    }

    /// Point du plan des dessins : `x` m à droite de l'axe pour qui lit la face, `z` m au-dessus du pied.
    fn point_de_face(&self, x: f64, z: f64) -> Vecteur {
        self.point(x, z, AXE_DERRIERE_LA_FACE)
    }

    /// Point à `x` m à droite de l'axe du support, `z` m au-dessus du pied et `devant` m devant cet axe.
    fn point(&self, x: f64, z: f64, devant: f64) -> Vecteur {
        let axe = avance(self.pied, self.face, devant);
        let p = avance(axe, self.travers(), x);
        [p.est, p.nord, self.altitude + z]
    }

    /// La caméra (à l'origine en plan) voit la face.
    fn vu_de_face(&self) -> bool {
        let axe = avance(self.pied, self.face, AXE_DERRIERE_LA_FACE);
        -(axe.est * self.face.est + axe.nord * self.face.nord) > 0.0
    }

    /// Écarts à l'axe (m) des mâts : un, ou deux sous un dessin très large.
    fn mats(&self) -> Vec<f64> {
        if self.cylindre {
            return Vec::new();
        }
        let largeur = self.plaques.iter().map(|p| p.largeur).fold(0.0, f64::max);
        if largeur > LARGEUR_A_DEUX_MATS {
            let ecart = ECART_DES_DEUX_MATS * largeur;
            vec![-ecart, ecart]
        } else {
            vec![0.0]
        }
    }

    fn haut_des_mats(&self) -> f64 {
        self.plaques
            .first()
            .map_or(0.0, |p| p.bas + p.hauteur - MAT_SOUS_LE_HAUT)
    }

    /// Du pied au bas du dernier dessin (m).
    fn bas_de_la_pile(&self) -> f64 {
        self.plaques.last().map_or(0.0, |p| p.bas)
    }

    /// Contour (x à droite, z au-dessus du pied) de la pile et de ses mâts, d'un seul tour.
    fn silhouette(&self) -> Vec<[f64; 2]> {
        let mats = self.mats();
        let bas = self.bas_de_la_pile();
        let (gauche, droite) = (mats[0], mats[mats.len() - 1]);
        let mut contour = vec![[gauche - RAYON_DU_MAT, 0.0], [gauche - RAYON_DU_MAT, bas]];
        for p in self.plaques.iter().rev() {
            contour.push([-p.largeur / 2.0, p.bas]);
            contour.push([-p.largeur / 2.0, p.bas + p.hauteur]);
        }
        for p in &self.plaques {
            contour.push([p.largeur / 2.0, p.bas + p.hauteur]);
            contour.push([p.largeur / 2.0, p.bas]);
        }
        contour.extend([[droite + RAYON_DU_MAT, bas], [droite + RAYON_DU_MAT, 0.0]]);
        // Deux mâts : le vide entre eux remonte au bas de la pile
        if mats.len() == 2 {
            contour.extend([
                [droite - RAYON_DU_MAT, 0.0],
                [droite - RAYON_DU_MAT, bas],
                [gauche + RAYON_DU_MAT, bas],
                [gauche + RAYON_DU_MAT, 0.0],
            ]);
        }
        contour
    }

    /// Contour dans le repère du sol.
    fn contour(&self) -> Vec<Vecteur> {
        if self.cylindre {
            let p = &self.plaques[0];
            let droite = a_droite_de(self.pied);
            let coin = |x: f64, z: f64| {
                let q = avance(self.pied, droite, x * p.largeur / 2.0);
                [q.est, q.nord, self.altitude + z * p.hauteur]
            };
            return vec![
                coin(-1.0, 0.0),
                coin(-1.0, 1.0),
                coin(1.0, 1.0),
                coin(1.0, 0.0),
            ];
        }
        self.silhouette()
            .into_iter()
            .map(|[x, z]| {
                // Au pied, le contour suit le mât, derrière la face
                let devant = if z > 0.0 { AXE_DERRIERE_LA_FACE } else { 0.0 };
                self.point(x, z, devant)
            })
            .collect()
    }
}

/// Silhouettes (directions brutes) des exemplaires d'un panneau, un polygone chacun, pour le survol et la saisie.
pub fn contours(demande: &Demande, panneau: &Panneau) -> Vec<Vec<Direction>> {
    exemplaires(demande, panneau)
        .iter()
        .filter_map(|exemplaire| {
            exemplaire
                .contour()
                .into_iter()
                .map(|[est, nord, altitude]| {
                    demande
                        .sol
                        .direction_du_point_3d(PointLocal { est, nord }, altitude)
                })
                .collect()
        })
        .collect()
}

/// Direction brute du pied du premier exemplaire : la saisie s'y accroche, et
/// [`SolSimulation::point_a_hauteur`] avec `panneau.pied` en revient au sol.
pub fn direction_du_pied(demande: &Demande, panneau: &Panneau) -> Option<Direction> {
    let premier = exemplaires(demande, panneau).into_iter().next()?;
    demande
        .sol
        .direction_du_point_3d(premier.pied, premier.altitude)
}
