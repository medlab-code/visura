// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Triangles des panneaux à dessiner sur la photo : les ombres d'abord, puis les exemplaires du plus loin au plus
//! proche.

use std::ops::Range;

use crate::points::Vecteur;
use crate::repere::PointLocal;
use crate::simulation::objets::{Dessin, Objet};

use super::{
    Demande, Exemplaire, MARGE_DE_LA_TEXTURE, Plaque, ProfilMat, a_droite_de, avance, exemplaires,
    ombre,
};

pub(super) const FACE: f32 = 0.0;
pub(super) const DOS: f32 = 1.0;
pub(super) const MAT: f32 = 2.0;
pub(super) const CYLINDRE: f32 = 3.0;
pub(super) const MAT_RECT: f32 = 4.0;
pub(super) const OMBRE_DE_DESSIN: f32 = 5.0;
pub(super) const OMBRE_DE_MAT: f32 = 6.0;
pub(super) const MAT_CARRE: f32 = 7.0;

/// Demi-largeur du quadrilatère d'un mât, en rayons : choix de Visura. Plus d'un pixel jusqu'au bout de la simulation,
/// sans quoi le mât serait haché ; ce qui dépasse du tube est transparent.
pub(super) const BORD_DU_MAT: f64 = 3.0;
/// Éclairement d'une face : part fixe et part du soleil, puis sans soleil ; mâts et cylindres. Choix de Visura, réglés
/// à l'écran.
const LUMIERE_AMBIANTE: f64 = 0.72;
const LUMIERE_DU_SOLEIL: f64 = 0.28;
const LUMIERE_SANS_SOLEIL: f32 = 0.9;
const LUMIERE_DU_METAL: f32 = 0.9;

/// Sommet du maillage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SommetPanneau {
    /// Depuis la caméra, repère de la photo, en mètres, non normalisée.
    pub direction: [f32; 3],
    /// Dessin : de 0 à 1 dans sa texture, marge comprise, depuis le haut gauche de la face. Mât : x en demi-largeurs
    /// apparentes depuis son axe (±1 : bords du mât), y en mètres au-dessus du pied.
    pub uv: [f32; 2],
    /// 0 face, 1 dos, 2 mât rond, 3 cylindre, 4 mât rectangulaire 40 × 80, 5 ombre d'un dessin, 6 ombre d'un mât.
    pub nature: f32,
    pub lumiere: f32,
    /// Mât uniquement (`[0.0; 3]` sinon) : composante horizontale du soleil vers la droite et vers la caméra, et sinus
    /// du biais de vue de la face de 40 mm.
    pub repere_mat: [f32; 3],
    /// Mât uniquement (`[0.0; 2]` sinon) : hauteur du bas de la pile de dessins et hauteur totale du mât (m).
    pub bornes_mat: [f32; 2],
}

/// Triangles d'un même dessin (`None` : mât).
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub dessin: Option<Dessin>,
    pub indices: Range<u32>,
}

/// Panneaux à dessiner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScenePanneaux {
    pub sommets: Vec<SommetPanneau>,
    pub indices: Vec<u32>,
    /// À dessiner avant tous les éléments.
    pub ombres: Vec<Element>,
    /// Dans l'ordre du dessin.
    pub elements: Vec<Element>,
}

/// Maillage en cours.
pub(super) struct Chantier<'a> {
    pub(super) scene: ScenePanneaux,
    vers_la_photo: &'a dyn Fn(PointLocal, f64) -> Vecteur,
}

impl Chantier<'_> {
    /// Grille de `rangs` × `colonnes` sommets (point du sol, uv), en mailles de deux triangles ; `garde` écarte des
    /// mailles. Rend leurs indices.
    pub(super) fn grille(
        &mut self,
        dimensions: (usize, usize),
        habit: (f32, f32),
        sommet: impl Fn(usize, usize) -> (Vecteur, [f64; 2]),
        garde: impl Fn(Vecteur) -> bool,
    ) -> Range<u32> {
        self.grille_avec_mat(dimensions, habit, ([0.0; 3], [0.0; 2]), sommet, garde)
    }

    fn grille_avec_mat(
        &mut self,
        (rangs, colonnes): (usize, usize),
        (nature, lumiere): (f32, f32),
        (repere_mat, bornes_mat): ([f32; 3], [f32; 2]),
        sommet: impl Fn(usize, usize) -> (Vecteur, [f64; 2]),
        garde: impl Fn(Vecteur) -> bool,
    ) -> Range<u32> {
        let premier = self.scene.sommets.len() as u32;
        let debut = self.scene.indices.len() as u32;
        let mut gardes = Vec::with_capacity(rangs * colonnes);
        for rang in 0..rangs {
            for colonne in 0..colonnes {
                let ([est, nord, altitude], uv) = sommet(rang, colonne);
                gardes.push(garde([est, nord, altitude]));
                let direction = (self.vers_la_photo)(PointLocal { est, nord }, altitude);
                self.scene.sommets.push(SommetPanneau {
                    direction: direction.map(|x| x as f32),
                    uv: uv.map(|x| x as f32),
                    nature,
                    lumiere,
                    repere_mat,
                    bornes_mat,
                });
            }
        }
        for rang in 0..rangs - 1 {
            for colonne in 0..colonnes - 1 {
                let a = rang * colonnes + colonne;
                let b = a + colonnes;
                if [a, a + 1, b, b + 1].iter().all(|&i| gardes[i]) {
                    let maille = [a, a + 1, b, a + 1, b + 1, b];
                    self.scene
                        .indices
                        .extend(maille.map(|i| premier + i as u32));
                }
            }
        }
        debut..self.scene.indices.len() as u32
    }
}

/// Le quadrilatère d'un dessin, agrandi de la marge de sa texture : `coin(x, z)` place un point à `x` m de l'axe et
/// `z` m au-dessus du pied. Rend (point, uv) pour la maille `(rang, colonne)` d'un découpage en `parts`,
/// `debord` : ce qui dépasse de la texture de chaque côté, en part de celle-ci.
pub(super) fn maille_du_dessin(
    plaque: &Plaque,
    (parts, debord): (usize, f64),
    (rang, colonne): (usize, usize),
    coin: impl Fn(f64, f64) -> Vecteur,
) -> (Vecteur, [f64; 2]) {
    let agrandi = 1.0 / (1.0 - 2.0 * MARGE_DE_LA_TEXTURE);
    let place = |k: usize| (1.0 + 2.0 * debord) * k as f64 / parts as f64 - debord;
    let (u, v) = (place(colonne), place(rang));
    let x = (u - 0.5) * plaque.largeur * agrandi;
    let z = plaque.bas + plaque.hauteur / 2.0 + (0.5 - v) * plaque.hauteur * agrandi;
    (coin(x, z), [u, v])
}

/// Quadrilatère d'un tube : `centre` son pied en plan, `travers` sa largeur, `bord` sa demi-largeur en
/// rayons du tube, `rayon` le rayon (m) du tube, à `z` m au-dessus de `altitude`.
pub(super) fn coin_du_tube(
    centre: PointLocal,
    travers: PointLocal,
    altitude: f64,
    (colonne, bord): (usize, f64),
    rayon: f64,
    z: f64,
) -> (Vecteur, [f64; 2]) {
    let x = if colonne == 0 { -bord } else { bord };
    let p = avance(centre, travers, x * rayon);
    ([p.est, p.nord, altitude + z], [x, z])
}

/// Éclairement d'une face vue du côté de la normale `normale`.
fn lumiere_de_la_face(normale: PointLocal, soleil: Option<Vecteur>) -> f32 {
    soleil.map_or(LUMIERE_SANS_SOLEIL, |s| {
        let incidence = (normale.est * s[0] + normale.nord * s[1]).max(0.0);
        (LUMIERE_AMBIANTE + LUMIERE_DU_SOLEIL * incidence) as f32
    })
}

fn mats(chantier: &mut Chantier, exemplaire: &Exemplaire, soleil: Option<Vecteur>) {
    let profil = exemplaire.profil_mat();
    let rectangulaire = matches!(profil, ProfilMat::Rectangulaire { .. });
    let echelle = exemplaire.echelle();
    let rayon = exemplaire.rayon_du_mat();
    let haut = exemplaire.haut_des_mats();
    let bas = exemplaire.bas_de_la_pile();
    let bornes_mat = [bas as f32, haut as f32];
    for ecart in exemplaire.mats() {
        let centre = avance(exemplaire.pied, exemplaire.travers(), ecart);
        let travers = a_droite_de(centre);
        let dist = centre.est.hypot(centre.nord).max(1e-12);
        let vers_camera = PointLocal {
            est: -centre.est / dist,
            nord: -centre.nord / dist,
        };
        let (sx, sz) = soleil.map_or((0.0, 0.0), |s| {
            (
                s[0] * travers.est + s[1] * travers.nord,
                s[0] * vers_camera.est + s[1] * vers_camera.nord,
            )
        });
        let (nature, demi_largeur, biais_sin) = match profil {
            ProfilMat::Rectangulaire {
                largeur,
                profondeur,
            } => {
                let c_brut =
                    exemplaire.face.est * vers_camera.est + exemplaire.face.nord * vers_camera.nord;
                let n_face = if c_brut >= 0.0 {
                    exemplaire.face
                } else {
                    PointLocal {
                        est: -exemplaire.face.est,
                        nord: -exemplaire.face.nord,
                    }
                };
                let biais_cos =
                    (n_face.est * vers_camera.est + n_face.nord * vers_camera.nord).clamp(0.0, 1.0);
                let biais_sin =
                    (n_face.est * travers.est + n_face.nord * travers.nord).clamp(-1.0, 1.0);
                let demi = 0.5 * echelle * (largeur * biais_cos + profondeur * biais_sin.abs());
                let nature = if (largeur - profondeur).abs() < 1e-6 {
                    MAT_CARRE
                } else {
                    MAT_RECT
                };
                (nature, demi, biais_sin)
            }
            ProfilMat::Rond { .. } => (MAT, rayon, 0.0),
        };
        let repere_mat = [sx as f32, sz as f32, biais_sin as f32];
        let indices = chantier.grille_avec_mat(
            (2, 2),
            (nature, LUMIERE_DU_METAL),
            (repere_mat, bornes_mat),
            |rang, colonne| {
                let z = if rang == 0 { haut } else { 0.0 };
                let (p, uv) = if rectangulaire {
                    let x = if colonne == 0 {
                        -BORD_DU_MAT
                    } else {
                        BORD_DU_MAT
                    };
                    let q = avance(centre, travers, x * demi_largeur);
                    ([q.est, q.nord, exemplaire.altitude + z], [x, z])
                } else {
                    coin_du_tube(
                        centre,
                        travers,
                        exemplaire.altitude,
                        (colonne, BORD_DU_MAT),
                        rayon,
                        z,
                    )
                };
                (exemplaire.penche(p), uv)
            },
            |_| true,
        );
        chantier.scene.elements.push(Element {
            dessin: None,
            indices,
        });
    }
}

fn dessins(chantier: &mut Chantier, exemplaire: &Exemplaire, soleil: Option<Vecteur>) {
    let de_face = exemplaire.vu_de_face();
    let cote = if de_face { 1.0 } else { -1.0 };
    let normale = PointLocal {
        est: cote * exemplaire.face.est,
        nord: cote * exemplaire.face.nord,
    };
    let habit = if exemplaire.cylindre {
        (CYLINDRE, LUMIERE_DU_METAL)
    } else {
        let nature = if de_face { FACE } else { DOS };
        (nature, lumiere_de_la_face(normale, soleil))
    };
    let travers = a_droite_de(exemplaire.pied);
    for plaque in &exemplaire.plaques {
        // Les uv tiennent à la plaque : de dos, la silhouette se retourne d'elle-même
        let coin = |x: f64, z: f64| {
            exemplaire.penche(if exemplaire.cylindre {
                let p = avance(exemplaire.pied, travers, x);
                [p.est, p.nord, exemplaire.altitude + z]
            } else {
                exemplaire.point_de_face(x, z)
            })
        };
        let indices = chantier.grille(
            (2, 2),
            habit,
            |rang, colonne| maille_du_dessin(plaque, (1, 0.0), (rang, colonne), coin),
            |_| true,
        );
        chantier.scene.elements.push(Element {
            dessin: Some(plaque.dessin),
            indices,
        });
    }
}

/// Tous les exemplaires visibles, du plus loin au plus proche.
fn tous_les_exemplaires(demande: &Demande) -> Vec<Exemplaire> {
    let mut tous: Vec<Exemplaire> = demande
        .objets
        .iter()
        .filter(|pose| pose.visible)
        .filter_map(|pose| match pose.objet {
            Objet::Panneau(panneau) => Some(panneau),
            Objet::Bande(_) | Objet::Ligne(_) | Objet::Marque(_) | Objet::Aplat(_) => None,
        })
        .flat_map(|panneau| exemplaires(demande, &panneau))
        .collect();
    let distance = |e: &Exemplaire| e.pied.est.hypot(e.pied.nord);
    tous.sort_by(|a, b| distance(b).total_cmp(&distance(a)));
    tous
}

impl ScenePanneaux {
    /// Maillage des panneaux visibles.
    pub fn nouvelle(demande: &Demande) -> Self {
        let vers_la_photo = demande.sol.vers_la_photo_3d();
        let mut chantier = Chantier {
            scene: Self::default(),
            vers_la_photo: &vers_la_photo,
        };
        let soleil = demande.soleil.map(|s| s.direction());
        for exemplaire in tous_les_exemplaires(demande) {
            if let Some(soleil) = demande.soleil {
                ombre::porter(&mut chantier, demande.sol, &exemplaire, soleil);
            }
            if exemplaire.vu_de_face() {
                mats(&mut chantier, &exemplaire, soleil);
                dessins(&mut chantier, &exemplaire, soleil);
            } else {
                dessins(&mut chantier, &exemplaire, soleil);
                mats(&mut chantier, &exemplaire, soleil);
            }
        }
        chantier.scene
    }

    pub fn vide(&self) -> bool {
        self.elements.is_empty()
    }
}
