// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Géométrie des panneaux posés : pied, orientation, pile des dessins et mâts, dans le repère du sol (est, nord,
//! altitude) ; silhouettes pour la saisie. Le maillage à dessiner est dans `maillage`, les ombres dans `ombre`.

use geo::geodesie::LonLat;

use crate::hauteur::Direction;
use crate::points::Vecteur;
use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::simulation::courbe::Courbe;
use crate::simulation::modeles::{Format, Gamme};
use crate::simulation::objets::{
    AuCarrefour, Dessin, NombreDeMats, ObjetPose, Panneau, SectionDeMat, TypeSupport,
    dans_l_etendue,
};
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
/// Rayons (m) des mâts ronds normalisés (Ø 60,3 / 76 / 90 / 114 / 140 / 168 mm).
pub(super) const RAYON_MAT_60: f64 = 0.03015;
pub(super) const RAYON_MAT_76: f64 = 0.038;
pub(super) const RAYON_MAT_90: f64 = 0.045;
pub(super) const RAYON_MAT_114: f64 = 0.057;
pub(super) const RAYON_MAT_140: f64 = 0.070;
pub(super) const RAYON_MAT_168: f64 = 0.084;

/// Profil retenu pour dessiner les mâts d'un exemplaire.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ProfilMat {
    Rectangulaire { largeur: f64, profondeur: f64 },
    Rond { rayon: f64 },
}
/// De l'axe du mât à la face (m) : choix de Visura.
const AXE_DERRIERE_LA_FACE: f64 = 0.05;
/// Le mât s'arrête sous le haut du dessin supérieur (m) : choix de Visura.
const MAT_SOUS_LE_HAUT: f64 = 0.05;
/// Largeur (m) d'un dessin au-delà de laquelle il faut deux mâts, et leur écart à l'axe en part de cette largeur :
/// choix de Visura.
const LARGEUR_A_DEUX_MATS: f64 = 1.30;
const ECART_DES_DEUX_MATS: f64 = 0.3;
/// Demi-pas (m) de la tangente à la référence : choix de Visura.
const DEMI_PAS_DE_TANGENTE: f64 = 0.5;
/// Bornes (m) de la distance d'un panneau au carrefour quand on le déplace : choix de Visura.
pub const DISTANCE_AU_CARREFOUR: [f64; 2] = [2.0, 100.0];
/// Plus près (m), le panneau serait dans le véhicule : il n'est pas dressé.
const DISTANCE_DRESSEE_MIN: f64 = 0.5;
/// Écart (degrés) d'azimut qu'un glissement en travers peut faire d'un coup au carrefour : choix de Visura.
const ECART_D_AZIMUT: f64 = 60.0;
/// Tolérance (m) d'un pied mis exactement à la portée.
const TOLERANCE_DE_PORTEE: f64 = 0.01;

/// Cap (degrés) de `p` vu de la caméra, à l'origine.
fn azimut_de(p: PointLocal) -> f64 {
    p.est.atan2(p.nord).to_degrees()
}

/// Les coordonnées sont polaires autour de la caméra (distance, azimut) : déplacer le panneau ne change pas l'angle
/// dont il est tourné, et rien ne dérive.
impl AuCarrefour {
    /// Au pied `pied`, la face tournée vers la caméra.
    pub fn face_a(pied: LonLat, camera: LonLat) -> Self {
        let cap = (azimut_de(vers_local(pied, camera)) + 180.0).rem_euclid(360.0);
        Self { pied, cap }
    }

    /// (distance, azimut) du pied depuis la caméra.
    fn polaire(&self, camera: LonLat) -> (f64, f64) {
        let p = vers_local(self.pied, camera);
        (p.est.hypot(p.nord), azimut_de(p))
    }

    /// Distance (m) de la caméra au pied.
    pub fn distance(&self, camera: LonLat) -> f64 {
        self.polaire(camera).0
    }

    /// Degrés dont la face est tournée par rapport à « face à la caméra », dans ]−180, 180].
    pub fn tourne(&self, camera: LonLat) -> f64 {
        let ecart = self.cap - (self.polaire(camera).1 + 180.0);
        180.0 - (180.0 - ecart).rem_euclid(360.0)
    }

    pub fn tourner(&mut self, camera: LonLat, degres: f64) {
        self.cap = (self.polaire(camera).1 + 180.0 + degres).rem_euclid(360.0);
    }

    /// Le même, à `distance` m (bornée par [`DISTANCE_AU_CARREFOUR`]) au cap `azimut` de la caméra, aussi tourné.
    #[must_use]
    pub fn deplacer(&self, camera: LonLat, distance: f64, azimut: f64) -> Self {
        let [min, max] = DISTANCE_AU_CARREFOUR;
        let distance = distance.clamp(min, max);
        let (sin, cos) = azimut.to_radians().sin_cos();
        let pied = PointLocal {
            est: distance * sin,
            nord: distance * cos,
        };
        let mut deplace = Self {
            pied: vers_geographique(pied, camera),
            cap: self.cap,
        };
        deplace.tourner(camera, self.tourne(camera));
        deplace
    }

    /// Les flèches du clavier : `avant` m de plus en distance, `droite` m en travers.
    #[must_use]
    pub fn pousser(&self, camera: LonLat, droite: f64, avant: f64) -> Self {
        let (distance, azimut) = self.polaire(camera);
        let de_cote = (droite / distance.max(DISTANCE_DRESSEE_MIN)).to_degrees();
        self.deplacer(camera, distance + avant, azimut + de_cote)
    }
}

/// Ce qu'il faut pour placer les panneaux d'une photo.
pub struct Demande<'a> {
    pub sol: &'a SolSimulation,
    /// `None` : seuls les panneaux au carrefour se placent.
    pub reference: Option<&'a Reference>,
    /// Position de la caméra, origine du repère du sol.
    pub position: LonLat,
    /// Décalage (m) du milieu de la chaussée à une abscisse : il dit de quel côté est un panneau.
    pub milieu: &'a dyn Fn(f64) -> f64,
    pub objets: &'a [ObjetPose],
    /// (largeur, hauteur) en mètres des dessins importés, à leur rang.
    pub dimensions_importees: &'a [[f64; 2]],
    /// Hauteur (m) que prend le cartouche en haut de chaque dessin importé, parallèle aux dimensions.
    pub cartouches_importes: &'a [f64],
    /// Famille officielle de support de chaque dessin importé, parallèle aux dimensions.
    pub supports_importes: &'a [TypeSupport],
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
    /// Hauteur (m) prise en haut du dessin par le cartouche de route.
    cartouche: f64,
    support: TypeSupport,
}

/// Un exemplaire d'un panneau posé.
#[derive(Clone, Debug)]
struct Exemplaire {
    pied: PointLocal,
    /// Du pied, dans le repère du sol (m).
    altitude: f64,
    /// Normale unitaire horizontale de la face.
    face: PointLocal,
    /// Sinus et cosinus de l'inclinaison.
    inclinaison: (f64, f64),
    /// De haut en bas ; une seule pour un cylindre.
    plaques: Vec<Plaque>,
    cylindre: bool,
    nombre_de_mats: NombreDeMats,
    section_de_mat: SectionDeMat,
    echelle: f64,
}

fn echelle_valide(echelle: f64) -> f64 {
    echelle.clamp(0.5, 1.5)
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
fn pile(
    panneau: &Panneau,
    importees: &[[f64; 2]],
    cartouches: &[f64],
    supports: &[TypeSupport],
) -> (Vec<Plaque>, bool) {
    let echelle = echelle_valide(panneau.echelle);
    let mut plaques: Vec<Plaque> = panneau
        .dessins
        .iter()
        .flatten()
        .filter_map(|&dessin| {
            let (largeur, hauteur) = dimensions(dessin, panneau.gamme, importees)?;
            let support = match dessin {
                Dessin::Modele(_) => TypeSupport::Sp,
                Dessin::Importe(rang) => {
                    supports
                        .get(rang as usize)
                        .copied()
                        .unwrap_or(if largeur > 2.50 {
                            TypeSupport::Sd3
                        } else {
                            TypeSupport::Sd2
                        })
                }
            };
            Some(Plaque {
                dessin,
                largeur: largeur * echelle,
                hauteur: hauteur * echelle,
                bas: 0.0,
                cartouche: match dessin {
                    Dessin::Importe(rang) => {
                        cartouches.get(rang as usize).copied().unwrap_or(0.0) * echelle
                    }
                    Dessin::Modele(_) => 0.0,
                },
                support,
            })
        })
        .collect();
    let cylindre = plaques.first().is_some_and(|p| est_cylindre(p.dessin));
    if cylindre {
        plaques.truncate(1);
        return (plaques, true);
    }
    let mut bas = panneau.hauteur * echelle;
    for plaque in plaques.iter_mut().rev() {
        plaque.bas = bas;
        bas += plaque.hauteur + JOUR * echelle;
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

/// Abscisses sur la courbe des exemplaires ; ceux qui sortent de ses bouts sont omis.
fn abscisses(panneau: &Panneau, droit: f64, longueur: f64) -> impl Iterator<Item = f64> {
    panneau
        .abscisses()
        .map(move |a| droit + a)
        .filter(move |&s| dans_l_etendue(s, 0.0, longueur))
}

/// Les exemplaires d'un panneau ; aucun s'il n'a pas de dessin connu.
fn exemplaires(demande: &Demande, panneau: &Panneau) -> Vec<Exemplaire> {
    let (plaques, cylindre) = pile(
        panneau,
        demande.dimensions_importees,
        demande.cartouches_importes,
        demande.supports_importes,
    );
    if plaques.is_empty() {
        return Vec::new();
    }
    if let Some(carrefour) = panneau.carrefour {
        let pied = vers_local(carrefour.pied, demande.position);
        let distance = pied.est.hypot(pied.nord);
        let portee = DISTANCE_AU_CARREFOUR[1] + TOLERANCE_DE_PORTEE;
        if !(DISTANCE_DRESSEE_MIN..=portee).contains(&distance) {
            return Vec::new();
        }
        let (est, nord) = carrefour.cap.to_radians().sin_cos();
        return vec![Exemplaire {
            pied,
            altitude: demande.sol.altitude(pied) + panneau.pied,
            face: PointLocal { est, nord },
            inclinaison: panneau.inclinaison.to_radians().sin_cos(),
            plaques,
            cylindre,
            nombre_de_mats: panneau.nombre_de_mats,
            section_de_mat: panneau.section_de_mat,
            echelle: echelle_valide(panneau.echelle),
        }];
    }
    let Some(reference) = demande.reference else {
        return Vec::new();
    };
    let courbe = reference.courbe();
    let droit = courbe
        .projeter(PointLocal {
            est: 0.0,
            nord: 0.0,
        })
        .0;
    abscisses(panneau, droit, courbe.longueur())
        .map(|s| {
            let pied = courbe.point(s, panneau.decalage);
            let a_droite = panneau.decalage >= (demande.milieu)(s - droit);
            Exemplaire {
                pied,
                altitude: demande.sol.altitude(pied) + panneau.pied,
                face: normale_de_la_face(panneau, tangente(courbe, s), a_droite),
                inclinaison: panneau.inclinaison.to_radians().sin_cos(),
                plaques: plaques.clone(),
                cylindre,
                nombre_de_mats: panneau.nombre_de_mats,
                section_de_mat: panneau.section_de_mat,
                echelle: echelle_valide(panneau.echelle),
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
        self.point(x, z, AXE_DERRIERE_LA_FACE * self.echelle)
    }

    /// Point à `x` m à droite de l'axe du support, `z` m au-dessus du pied et `devant` m devant cet axe.
    fn point(&self, x: f64, z: f64, devant: f64) -> Vecteur {
        let axe = avance(self.pied, self.face, devant);
        let p = avance(axe, self.travers(), x);
        [p.est, p.nord, self.altitude + z]
    }

    /// Un point de l'exemplaire d'aplomb, penché avec lui : il tourne autour du pied, face à la caméra (à l'origine en
    /// plan). L'ombre reste celle du panneau d'aplomb.
    fn penche(&self, [est, nord, altitude]: Vecteur) -> Vecteur {
        let (sin, cos) = self.inclinaison;
        let droite = a_droite_de(self.pied);
        let x = (est - self.pied.est) * droite.est + (nord - self.pied.nord) * droite.nord;
        let z = altitude - self.altitude;
        let p = avance(PointLocal { est, nord }, droite, x * (cos - 1.0) + z * sin);
        [p.est, p.nord, self.altitude + z * cos - x * sin]
    }

    /// La caméra (à l'origine en plan) voit la face.
    fn vu_de_face(&self) -> bool {
        let axe = avance(self.pied, self.face, AXE_DERRIERE_LA_FACE);
        -(axe.est * self.face.est + axe.nord * self.face.nord) > 0.0
    }

    /// Écarts à l'axe (m) des mâts : un, ou deux selon le choix de l'utilisateur ou la largeur du panneau.
    fn mats(&self) -> Vec<f64> {
        if self.cylindre {
            return Vec::new();
        }
        let largeur = self.plaques.iter().map(|p| p.largeur).fold(0.0, f64::max);
        let deux = match self.nombre_de_mats {
            NombreDeMats::Auto => largeur / self.echelle > LARGEUR_A_DEUX_MATS,
            NombreDeMats::Un => false,
            NombreDeMats::Deux => true,
        };
        if deux {
            let ecart = ECART_DES_DEUX_MATS * largeur;
            vec![-ecart, ecart]
        } else {
            vec![0.0]
        }
    }

    /// Profil des mâts : choix explicite (s'il convient à la famille du panneau) ou règle automatique officielle.
    pub(super) fn profil_mat(&self) -> ProfilMat {
        let support = self
            .plaques
            .iter()
            .map(|p| p.support)
            .max()
            .unwrap_or(TypeSupport::Sp);
        let largeur = self.plaques.iter().map(|p| p.largeur).fold(0.0, f64::max) / self.echelle;
        let deux_mats = self.mats().len() == 2;
        let section = if self.section_de_mat != SectionDeMat::Auto
            && support.sections().contains(&self.section_de_mat)
        {
            self.section_de_mat
        } else {
            support.section_auto(largeur, deux_mats)
        };
        match section {
            SectionDeMat::Carre40x40 => ProfilMat::Rectangulaire {
                largeur: 0.040,
                profondeur: 0.040,
            },
            SectionDeMat::Rectangulaire40x80 => ProfilMat::Rectangulaire {
                largeur: 0.080,
                profondeur: 0.040,
            },
            SectionDeMat::Carre80x80 => ProfilMat::Rectangulaire {
                largeur: 0.080,
                profondeur: 0.080,
            },
            SectionDeMat::Rond60 => ProfilMat::Rond {
                rayon: RAYON_MAT_60,
            },
            SectionDeMat::Rond76 => ProfilMat::Rond {
                rayon: RAYON_MAT_76,
            },
            SectionDeMat::Rond90 => ProfilMat::Rond {
                rayon: RAYON_MAT_90,
            },
            SectionDeMat::Rond114 => ProfilMat::Rond {
                rayon: RAYON_MAT_114,
            },
            SectionDeMat::Rond140 => ProfilMat::Rond {
                rayon: RAYON_MAT_140,
            },
            SectionDeMat::Rond168 => ProfilMat::Rond {
                rayon: RAYON_MAT_168,
            },
            SectionDeMat::Auto => unreachable!("section déjà résolue"),
        }
    }

    /// Facteur d'échelle global de l'ensemble.
    pub(super) fn echelle(&self) -> f64 {
        self.echelle
    }

    /// Rayon (m) retenu pour le tube rond, ou demi-largeur de base pour la silhouette.
    pub(super) fn rayon_du_mat(&self) -> f64 {
        let base = match self.profil_mat() {
            ProfilMat::Rectangulaire { largeur, .. } => largeur / 2.0,
            ProfilMat::Rond { rayon } => rayon,
        };
        base * self.echelle
    }

    /// Avec deux mâts, écartés, un cartouche plus étroit qu'eux les laisserait dépasser : ils s'arrêtent sous lui. Un
    /// seul mât le porte par derrière.
    fn haut_des_mats(&self) -> f64 {
        let deux = self.mats().len() == 2;
        self.plaques.first().map_or(0.0, |p| {
            let cartouche = if deux { p.cartouche } else { 0.0 };
            p.bas + p.hauteur - cartouche - MAT_SOUS_LE_HAUT * self.echelle
        })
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
        let r = self.rayon_du_mat();
        let mut contour = vec![[gauche - r, 0.0], [gauche - r, bas]];
        for p in self.plaques.iter().rev() {
            contour.push([-p.largeur / 2.0, p.bas]);
            contour.push([-p.largeur / 2.0, p.bas + p.hauteur]);
        }
        for p in &self.plaques {
            contour.push([p.largeur / 2.0, p.bas + p.hauteur]);
            contour.push([p.largeur / 2.0, p.bas]);
        }
        contour.extend([[droite + r, bas], [droite + r, 0.0]]);
        // Deux mâts : le vide entre eux remonte au bas de la pile
        if mats.len() == 2 {
            contour.extend([
                [droite - r, 0.0],
                [droite - r, bas],
                [gauche + r, bas],
                [gauche + r, 0.0],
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
            return [
                coin(-1.0, 0.0),
                coin(-1.0, 1.0),
                coin(1.0, 1.0),
                coin(1.0, 0.0),
            ]
            .map(|p| self.penche(p))
            .to_vec();
        }
        self.silhouette()
            .into_iter()
            .map(|[x, z]| {
                // Au pied, le contour suit le mât, derrière la face
                let devant = if z > 0.0 { AXE_DERRIERE_LA_FACE } else { 0.0 };
                self.penche(self.point(x, z, devant))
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
/// [`SolSimulation::point_a_hauteur`] avec `panneau.pied` en revient au sol. `None` s'il est hors de la ligne ou de
/// portée.
pub fn direction_du_pied(demande: &Demande, panneau: &Panneau) -> Option<Direction> {
    if panneau.carrefour.is_none() {
        let courbe = demande.reference?.courbe();
        let camera = PointLocal {
            est: 0.0,
            nord: 0.0,
        };
        let premiere = courbe.projeter(camera).0 + panneau.abscisse;
        if !dans_l_etendue(premiere, 0.0, courbe.longueur()) {
            return None;
        }
    }
    let premier = exemplaires(demande, panneau).into_iter().next()?;
    demande
        .sol
        .direction_du_point_3d(premier.pied, premier.altitude)
}

/// Lieu où le premier exemplaire est dressé ; `None` s'il ne l'est pas.
pub fn lieu_du_pied(demande: &Demande, panneau: &Panneau) -> Option<LonLat> {
    let premier = exemplaires(demande, panneau).into_iter().next()?;
    Some(vers_geographique(premier.pied, demande.position))
}

/// Ce qu'un glissement change de la place d'un panneau ou d'une marque, l'autre valeur gardée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glissement {
    /// Le long de la route : l'abscisse.
    EnLong,
    /// Par rapport à la chaussée : le décalage.
    EnTravers,
}

/// Places essayées avant d'affiner, et moitiés de l'affinage : choix de Visura, le millimètre sur toute la ligne.
const ESSAIS_DU_GLISSEMENT: u32 = 48;
const AFFINAGES: usize = 32;
/// Poids de l'écart dans l'autre sens de l'image : choix de Visura. En long, le pied suit surtout la hauteur de la souris
/// (il glisse beaucoup de côté en s'éloignant) ; en travers, surtout son mouvement de côté.
const POIDS_DE_L_AUTRE_SENS: f64 = 0.1;

/// `panneau` glissé pour que son pied soit au plus près de `visee` ([`glisser`]). Le long de la route, `bornes` sont
/// celles de la valeur cherchée, arrondie au centimètre ; au carrefour elles sont ignorées : la distance est cherchée
/// entre [`DISTANCE_AU_CARREFOUR`], l'azimut à moins de 60° de l'actuel.
pub fn glisser_le_pied(
    demande: &Demande,
    panneau: &Panneau,
    visee: Direction,
    glissement: Glissement,
    bornes: [f64; 2],
) -> Option<Panneau> {
    let au_carrefour = panneau.carrefour.map(|carrefour| {
        let (distance, azimut) = carrefour.polaire(demande.position);
        (carrefour, distance, azimut)
    });
    let bornes = match (au_carrefour, glissement) {
        (Some(_), Glissement::EnLong) => DISTANCE_AU_CARREFOUR,
        (Some(_), Glissement::EnTravers) => [-ECART_D_AZIMUT, ECART_D_AZIMUT],
        (None, _) => bornes,
    };
    let avec = |valeur: f64| {
        let mut essai = *panneau;
        match (au_carrefour, glissement) {
            (Some((carrefour, _, azimut)), Glissement::EnLong) => {
                essai.carrefour = Some(carrefour.deplacer(demande.position, valeur, azimut));
            }
            (Some((carrefour, distance, azimut)), Glissement::EnTravers) => {
                let azimut = azimut + valeur;
                essai.carrefour = Some(carrefour.deplacer(demande.position, distance, azimut));
            }
            (None, Glissement::EnLong) => essai.abscisse = valeur,
            (None, Glissement::EnTravers) => essai.decalage = valeur,
        }
        essai
    };
    let pied = |valeur: f64| direction_du_pied(demande, &avec(valeur));
    let valeur = glisser(pied, visee, glissement, bornes)?;
    Some(avec(if au_carrefour.is_some() {
        valeur
    } else {
        (valeur * 100.0).round() / 100.0
    }))
}

/// L'abscisse ou le décalage, entre `bornes`, dont la direction brute (`vers`) est au plus près de `visee`, surtout en
/// hauteur le long de la route et en cap en travers. `None` si aucun ne se voit.
pub fn glisser(
    vers: impl Fn(f64) -> Option<Direction>,
    visee: Direction,
    glissement: Glissement,
    bornes: [f64; 2],
) -> Option<f64> {
    let [en_cap, en_hauteur] = match glissement {
        Glissement::EnLong => [POIDS_DE_L_AUTRE_SENS, 1.0],
        Glissement::EnTravers => [1.0, POIDS_DE_L_AUTRE_SENS],
    };
    let ecart = |valeur: f64| {
        vers(valeur).map_or(f64::INFINITY, |d| {
            let cap = (d.cap - visee.cap + 180.0).rem_euclid(360.0) - 180.0;
            let cap = cap * visee.elevation.to_radians().cos();
            en_cap * cap.powi(2) + en_hauteur * (d.elevation - visee.elevation).powi(2)
        })
    };
    // Plus serrés près de zéro : une même longueur s'y voit bien plus grande
    let place = |k: u32| {
        let part = 2.0 * f64::from(k) / f64::from(ESSAIS_DU_GLISSEMENT) - 1.0;
        let portee = bornes[0].abs().max(bornes[1].abs());
        (portee * part * part.abs()).clamp(bornes[0], bornes[1])
    };
    let meilleur = (0..=ESSAIS_DU_GLISSEMENT)
        .map(|k| (ecart(place(k)), k))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|&(e, _)| e.is_finite())?
        .1;
    // Des places se confondent contre les bornes : l'affinage va jusqu'à la première différente de chaque côté
    let ici = place(meilleur);
    let mut bas = (0..meilleur)
        .rev()
        .map(place)
        .find(|&p| p < ici)
        .unwrap_or(ici);
    let mut haut = (meilleur + 1..=ESSAIS_DU_GLISSEMENT)
        .map(place)
        .find(|&p| p > ici)
        .unwrap_or(ici);
    for _ in 0..AFFINAGES {
        let (a, b) = (bas + (haut - bas) / 3.0, haut - (haut - bas) / 3.0);
        if ecart(a) <= ecart(b) {
            haut = b;
        } else {
            bas = a;
        }
    }
    Some(f64::midpoint(bas, haut))
}
