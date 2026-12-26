// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! « Masquer le véhicule » dans la visionneuse : ce que chaque photo voisine donne du sol que cache le véhicule de la photo
//! affichée. Le shader (`masque.wgsl`) applique les mêmes formules. Affichage seulement : aucune mesure ne s'appuie dessus.
//!
//! La vue du dessus prend, en chaque point, la voisine la plus proche ([`crate::dessus::source::choisir_source`]). Vues de
//! la caméra, les frontières de ce choix font des taches près des rétroviseurs et des croissants sous la caméra. Ici, un
//! point vient de la voisine située à son opposé : devant le véhicule la photo de derrière, derrière celle de devant. Il
//! n'y a donc qu'un raccord, sous la caméra. Les transitions sont fondues, et la couleur de chaque voisine est accordée à
//! celle de la photo affichée autour du véhicule.
//!
//! Le sol est le relief lu autour de la photo affichée, plat s'il n'est pas connu ; les positions sont en mètres (est, nord)
//! depuis sa caméra.

use geo::geodesie::LonLat;

use crate::dessus::source::{DEBORD_D_UNE_VOISINE, PORTEE_VOISINE, PhotoDessus, Photos, Source};
use crate::largeur::Droite;
use crate::points::Vecteur;
use crate::repere::{PointLocal, vers_local};

/// Voisines au plus : la précédente et la suivante.
pub const VOISINES_MAX: usize = 2;
/// Largeur (degrés) du fondu entre la photo affichée et le sol reconstitué, hors du contour du véhicule : dedans, la photo
/// affichée ne montre que la carrosserie. Choix de Visura, à l'œil.
pub const FONDU_DU_CONTOUR: f64 = 6.0;
/// Largeur (degrés) sur laquelle une voisine s'efface à l'approche de son propre véhicule. Choix de Visura, à l'œil.
pub const FONDU_D_UNE_VOISINE: f64 = 4.0;
/// Demi-largeur (m) du fondu entre les deux voisines, de part et d'autre de la caméra. Choix de Visura, à l'œil.
pub const DEMI_RACCORD: f64 = 1.0;
/// Écart (m) gardé entre une droite de largeur et le sol reconstitué : le trait et le bord de route qu'il croise. Choix de
/// Visura.
pub const MARGE_DE_LA_DROITE: f64 = 0.25;
/// Distance (m) à la caméra où l'accord des couleurs passe de celui du raccord à celui du bout du véhicule.
pub const LONGUEUR_DE_L_ACCORD: f64 = 4.0;
/// Ajouté aux couleurs (0 à 1) avant leur rapport : même valeur que `PLANCHER` de `teinte.wgsl`.
pub const PLANCHER: f32 = 0.02;

/// Plus grande étendue (m) de sol que personne ne voit, comblée en étirant le sol vu juste à côté : sur une bosse, une bande
/// reste cachée sous la caméra. Au-delà, le véhicule reste. Choix de Visura, à l'œil.
pub const ETIREMENT_MAX: f64 = 0.5;
/// Pas (m) de la recherche du sol vu le plus proche.
const PAS_DE_L_ETIREMENT: f64 = 0.05;
/// Pas (m) de la recherche du sol le long d'un rayon : la moitié d'une maille du terrain.
const PAS_DU_RAYON: f64 = 0.5;
/// Resserrements de l'intervalle où le rayon touche le sol : moins de 1 mm sur un relief de route.
const RESSERREMENTS: usize = 4;

/// Colonnes et marges (degrés hors du contour) des points où les couleurs se comparent.
const COLONNES_COMPAREES: usize = 128;
const MARGES_COMPAREES: [f64; 5] = [1.0, 2.5, 4.0, 5.5, 7.0];
/// Points comparés au moins pour accorder une couleur.
const POINTS_MIN: usize = 12;
/// Plus grande correction d'un canal (logarithme) : un facteur 2.
const CORRECTION_MAX: f32 = std::f32::consts::LN_2;

/// Accord de la couleur d'une voisine à la photo affichée : logarithme du facteur de chaque canal, au raccord (sous la
/// caméra) et au bout du véhicule. Les photos ont plusieurs objectifs : l'écart n'est pas le même devant et de côté.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Accord {
    pub au_raccord: [f32; 3],
    pub au_bout: [f32; 3],
}

/// Le sol sous le véhicule de la photo affichée, tel que ses voisines le donnent.
#[derive(Clone, Copy, Debug)]
pub struct SousLeVehicule<'a> {
    pub photos: Photos<'a>,
    /// Pendant une mesure de largeur : là où le sol reconstitué s'arrête.
    pub limite: Option<Limite>,
}

/// Ce que les voisines donnent d'un point du sol.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reconstitution {
    /// Part de chaque voisine dans la couleur du point ; le reste vient de la photo affichée.
    pub parts: [f64; VOISINES_MAX],
    /// Distance (m) à laquelle chaque voisine se lit au-delà du point, en s'éloignant d'elle : nulle si elle le voit.
    pub etirements: [f64; VOISINES_MAX],
}

/// Limite du sol reconstitué pendant une mesure de largeur : la droite et ses poignées restent sur la photo affichée, même
/// là où elle montre la carrosserie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limite {
    /// Sens (est, nord ; unitaire) de la caméra vers la droite, perpendiculaire à celle-ci.
    pub sens: [f64; 2],
    /// Distance (m) à la caméra dans ce sens.
    pub distance: f64,
}

impl Limite {
    /// Limite à [`MARGE_DE_LA_DROITE`] de `droite`, du côté de la photo prise en `camera`.
    pub fn avant_la_droite(droite: &Droite, camera: LonLat) -> Self {
        let centre = vers_local(droite.centre, camera);
        let (sin, cos) = droite.cap.to_radians().sin_cos();
        let distance = centre.est * sin + centre.nord * cos;
        Self {
            sens: [sin, cos].map(|v| v * distance.signum()),
            distance: distance.abs() - MARGE_DE_LA_DROITE,
        }
    }

    fn permet(&self, point: PointLocal) -> bool {
        self.sens[0] * point.est + self.sens[1] * point.nord < self.distance
    }
}

fn smoothstep(bas: f64, haut: f64, x: f64) -> f64 {
    let t = ((x - bas) / (haut - bas)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mediane_en_place(valeurs: &mut [f32]) -> f32 {
    let milieu = valeurs.len() / 2;
    *valeurs.select_nth_unstable_by(milieu, f32::total_cmp).1
}

impl SousLeVehicule<'_> {
    fn voisines_utiles(&self) -> &[PhotoDessus<'_>] {
        let nombre = self.photos.voisines.len().min(VOISINES_MAX);
        &self.photos.voisines[..nombre]
    }

    /// Hauteur (m) du sol au point, au-dessus de celui de la photo affichée ; nulle sans relief connu.
    pub fn hauteur_du_sol(&self, point: PointLocal) -> f64 {
        match (self.photos.sol, self.photos.affichee.pose.niveau_sol) {
            (Some(grille), Some(niveau)) => grille.altitude(point.est, point.nord) - niveau,
            _ => 0.0,
        }
    }

    /// Direction (est, nord, haut) de la caméra de `photo` au point du sol.
    pub fn rayon(&self, photo: &PhotoDessus, point: PointLocal) -> Vecteur {
        self.rayon_a_hauteur(photo, point, self.hauteur_du_sol(point))
    }

    fn rayon_a_hauteur(&self, photo: &PhotoDessus, point: PointLocal, hauteur: f64) -> Vecteur {
        let [est, nord, haut] = self.photos.camera_dans_les_sommets(photo);
        [point.est - est, point.nord - nord, hauteur - haut]
    }

    /// Sens (est, nord ; unitaire) du sol que la voisine `rang` donne de préférence : à l'opposé d'elle.
    pub fn cote_de_la_voisine(&self, rang: usize) -> [f64; 2] {
        let voisines = self.voisines_utiles();
        let Some(voisine) = voisines.get(rang) else {
            return [0.0, 1.0];
        };
        let position = voisine.position;
        let autre = match voisines.len() {
            2 => voisines[1 - rang].position,
            _ => PointLocal {
                est: 0.0,
                nord: 0.0,
            },
        };
        let (est, nord) = (autre.est - position.est, autre.nord - position.nord);
        let longueur = est.hypot(nord).max(0.01);
        [est / longueur, nord / longueur]
    }

    /// Directions préférées précalculées pour toutes les voisines utiles.
    pub(crate) fn cotes_des_voisines(&self) -> [[f64; 2]; VOISINES_MAX] {
        std::array::from_fn(|rang| self.cote_de_la_voisine(rang))
    }

    /// Ce que la voisine `rang` voit du point, de 0 (rien : son véhicule le cache, ou il est trop loin) à 1.
    #[cfg(test)]
    fn vue_de_la_voisine(&self, rang: usize, point: PointLocal) -> f64 {
        self.vue_de_la_voisine_a_hauteur(rang, point, self.hauteur_du_sol(point))
    }

    fn vue_de_la_voisine_a_hauteur(&self, rang: usize, point: PointLocal, hauteur: f64) -> f64 {
        let voisine = &self.voisines_utiles()[rang];
        let rayon = self.rayon_a_hauteur(voisine, point, hauteur);
        if rayon[0].hypot(rayon[1]) > PORTEE_VOISINE {
            return 0.0;
        }
        let marge = voisine.marge_du_vehicule(rayon) + DEBORD_D_UNE_VOISINE;
        (marge / (FONDU_D_UNE_VOISINE + DEBORD_D_UNE_VOISINE))
            .clamp(0.0, 1.0)
            .powi(2)
    }

    /// Le point, `etirement` m plus loin de la voisine `rang`.
    pub fn point_etire(&self, rang: usize, point: PointLocal, etirement: f64) -> PointLocal {
        let position = self.voisines_utiles()[rang].position;
        let (est, nord) = (point.est - position.est, point.nord - position.nord);
        let facteur = etirement / est.hypot(nord).max(0.01);
        PointLocal {
            est: point.est + facteur * est,
            nord: point.nord + facteur * nord,
        }
    }

    /// Étirement qui amène le point, que cache le véhicule de la voisine `rang`, au premier sol qu'elle voit ; `None` au-delà
    /// de [`ETIREMENT_MAX`].
    fn etirement(&self, rang: usize, point: PointLocal) -> Option<f64> {
        let position = self.voisines_utiles()[rang].position;
        let (est, nord) = (point.est - position.est, point.nord - position.nord);
        let longueur = est.hypot(nord).max(0.01);
        let (ux, uy) = (est / longueur, nord / longueur);
        let pas = (ETIREMENT_MAX / PAS_DE_L_ETIREMENT).round() as usize;
        (1..=pas)
            .map(|k| k as f64 * PAS_DE_L_ETIREMENT)
            .find(|&etirement| {
                let lu = PointLocal {
                    est: point.est + etirement * ux,
                    nord: point.nord + etirement * uy,
                };
                self.vue_de_la_voisine_a_hauteur(rang, lu, self.hauteur_du_sol(lu)) > 0.0
            })
    }

    /// Le point qu'aucune voisine ne voit, comblé par le sol voisin s'il est entre ce que voient l'une et l'autre : d'autant
    /// plus par une voisine qu'elle en voit plus près.
    fn comble(&self, point: PointLocal) -> Reconstitution {
        let etirement = |rang| self.etirement(rang, point);
        if self.voisines_utiles().len() < VOISINES_MAX {
            return Reconstitution::default();
        }
        let (Some(premier), Some(second)) = (etirement(0), etirement(1)) else {
            return Reconstitution::default();
        };
        Reconstitution {
            parts: [second, premier].map(|autre| autre / (premier + second)),
            etirements: [premier, second],
        }
    }

    /// Part de chaque voisine dans la couleur du point : [`SousLeVehicule::reconstitution`].
    pub fn parts(&self, point: PointLocal) -> [f64; VOISINES_MAX] {
        self.reconstitution(point).parts
    }

    /// Ce que les voisines donnent du point.
    pub fn reconstitution(&self, point: PointLocal) -> Reconstitution {
        let hauteur = self.hauteur_du_sol(point);
        let cotes = self.cotes_des_voisines();
        self.reconstitution_avec_hauteur(point, hauteur, &cotes)
    }

    pub(crate) fn reconstitution_avec_hauteur(
        &self,
        point: PointLocal,
        hauteur: f64,
        cotes: &[[f64; 2]; VOISINES_MAX],
    ) -> Reconstitution {
        let mut parts = [0.0; VOISINES_MAX];
        let marge = self.photos.affichee.marge_du_vehicule(self.rayon_a_hauteur(
            &self.photos.affichee,
            point,
            hauteur,
        ));
        let permis = self.limite.is_none_or(|limite| limite.permet(point));
        if marge >= FONDU_DU_CONTOUR || !permis {
            return Reconstitution::default();
        }
        let nombre = self.voisines_utiles().len();
        let mut vues = [0.0; VOISINES_MAX];
        let mut preferences = [0.0; VOISINES_MAX];
        for (rang, cote) in cotes.iter().enumerate().take(nombre) {
            let avance = cote[0] * point.est + cote[1] * point.nord;
            vues[rang] = self.vue_de_la_voisine_a_hauteur(rang, point, hauteur);
            preferences[rang] = if nombre == 1 {
                1.0
            } else {
                smoothstep(-DEMI_RACCORD, DEMI_RACCORD, avance)
            };
        }
        // Une voisine remplace l'autre dans la mesure où celle-ci ne voit pas le point.
        for rang in 0..nombre {
            let autre = 1 - rang;
            parts[rang] =
                vues[rang] * (preferences[rang] + preferences[autre] * (1.0 - vues[autre]));
        }
        let total: f64 = parts.iter().sum();
        if total <= 0.0 {
            // Hors du contour, la photo affichée montre le sol : rien à combler.
            return if marge < 0.0 {
                self.comble(point)
            } else {
                Reconstitution::default()
            };
        }
        let opacite = 1.0 - smoothstep(0.0, FONDU_DU_CONTOUR, marge);
        Reconstitution {
            parts: parts.map(|part| opacite * part / total),
            ..Reconstitution::default()
        }
    }

    /// Accord de la couleur de chaque voisine, d'après le sol que la photo affichée et elle voient toutes deux autour du
    /// véhicule. `couleur` : couleur (0 à 1) d'une photo à une place normalisée de son panorama. La médiane écarte ce qui
    /// n'est pas au même endroit dans les deux photos : ombre, trottoir, talus.
    pub fn accords(&self, couleur: impl Fn(Source, (f64, f64)) -> [f32; 3]) -> Vec<Accord> {
        let affichee = &self.photos.affichee;
        let points: Vec<_> = (0..COLONNES_COMPAREES)
            .flat_map(|colonne| MARGES_COMPAREES.map(|marge| (colonne, marge)))
            .filter_map(|(colonne, marge)| {
                let u = (colonne as f64 + 0.5) / COLONNES_COMPAREES as f64;
                let place = (u, 0.5 - (affichee.contour.elevation(u)? + marge) / 180.0);
                Some((self.point_vu(place)?, couleur(Source::Affichee, place)))
            })
            .collect();
        (0..self.voisines_utiles().len())
            .map(|rang| self.accord_de_la_voisine(rang, &points, &couleur))
            .collect()
    }

    fn accord_de_la_voisine(
        &self,
        rang: usize,
        points: &[(PointLocal, [f32; 3])],
        couleur: &impl Fn(Source, (f64, f64)) -> [f32; 3],
    ) -> Accord {
        let voisine = &self.voisines_utiles()[rang];
        let cote = self.cote_de_la_voisine(rang);
        // (distance le long de la route, écart de chaque canal)
        let ecarts: Vec<(f64, [f32; 3])> = points
            .iter()
            .filter_map(|(point, vue)| {
                let hauteur = self.hauteur_du_sol(*point);
                if self.vue_de_la_voisine_a_hauteur(rang, *point, hauteur) <= 0.5 {
                    return None;
                }
                let place = voisine
                    .projection()
                    .pixel(self.rayon_a_hauteur(voisine, *point, hauteur));
                let lue = couleur(Source::Voisine(rang), place);
                let ecart =
                    std::array::from_fn(|c| ((vue[c] + PLANCHER) / (lue[c] + PLANCHER)).ln());
                Some((cote[0] * point.est + cote[1] * point.nord, ecart))
            })
            .collect();
        let mut tampon = Vec::with_capacity(ecarts.len());
        let mut median = |garder: &dyn Fn(f64) -> bool| -> Option<[f32; 3]> {
            let compte = ecarts.iter().filter(|(avance, _)| garder(*avance)).count();
            if compte < POINTS_MIN {
                return None;
            }
            Some(std::array::from_fn(|c| {
                tampon.clear();
                tampon.extend(
                    ecarts
                        .iter()
                        .filter(|(avance, _)| garder(*avance))
                        .map(|(_, ecart)| ecart[c]),
                );
                mediane_en_place(&mut tampon).clamp(-CORRECTION_MAX, CORRECTION_MAX)
            }))
        };
        let au_raccord = median(&|avance| avance.abs() < 0.4 * LONGUEUR_DE_L_ACCORD);
        let au_bout = median(&|avance| avance > 0.6 * LONGUEUR_DE_L_ACCORD);
        Accord {
            au_raccord: au_raccord.or(au_bout).unwrap_or_default(),
            au_bout: au_bout.or(au_raccord).unwrap_or_default(),
        }
    }

    /// Point du sol que montre la photo affichée à la place normalisée (`x`, `y`) de son panorama ; `None` si elle n'y montre
    /// pas le sol, ou s'il est trop loin.
    pub fn point_vu(&self, (x, y): (f64, f64)) -> Option<PointLocal> {
        self.point_du_sol(self.photos.affichee.projection().direction_vraie(x, y))
    }

    /// Premier point du sol dans la direction `rayon` (unitaire) depuis la photo affichée, à [`PORTEE_VOISINE`] au plus. Le
    /// rayon est suivi pas à pas, ce qui ne manque ni une bosse ni un talus, puis l'intervalle trouvé est resserré.
    fn point_du_sol(&self, rayon: Vecteur) -> Option<PointLocal> {
        let [_, _, haut] = self.photos.camera_dans_les_sommets(&self.photos.affichee);
        if haut <= 0.0 {
            return None;
        }
        let point = |portee: f64| PointLocal {
            est: portee * rayon[0],
            nord: portee * rayon[1],
        };
        if self.photos.sol.is_none() || self.photos.affichee.pose.niveau_sol.is_none() {
            if rayon[2] >= 0.0 {
                return None;
            }
            let portee = -haut / rayon[2];
            return (portee <= PORTEE_VOISINE).then(|| point(portee));
        }
        let au_dessus = |portee: f64| haut + portee * rayon[2] - self.hauteur_du_sol(point(portee));
        let pas = (PORTEE_VOISINE / PAS_DU_RAYON) as usize;
        let mut avant = (0.0, au_dessus(0.0));
        if avant.1 <= 0.0 {
            return None;
        }
        for rang in 1..=pas {
            let portee = rang as f64 * PAS_DU_RAYON;
            let mut apres = (portee, au_dessus(portee));
            if apres.1 > 0.0 {
                avant = apres;
                continue;
            }
            let mut cote_precedent = 0i8;
            for _ in 0..RESSERREMENTS {
                let portee = croisement(avant, apres);
                let ecart = au_dessus(portee);
                let cote = if ecart > 0.0 {
                    avant = (portee, ecart);
                    1
                } else {
                    apres = (portee, ecart);
                    -1
                };
                if cote == cote_precedent {
                    let milieu = 0.5 * (avant.0 + apres.0);
                    let ecart_milieu = au_dessus(milieu);
                    if ecart_milieu > 0.0 {
                        avant = (milieu, ecart_milieu);
                    } else {
                        apres = (milieu, ecart_milieu);
                    }
                    cote_precedent = 0;
                } else {
                    cote_precedent = cote;
                }
            }
            return Some(point(croisement(avant, apres)));
        }
        None
    }
}

/// Portée où s'annule l'écart entre deux couples (portée, écart), le premier positif, le second nul ou négatif.
fn croisement(avant: (f64, f64), apres: (f64, f64)) -> f64 {
    let denom = avant.1 - apres.1;
    if denom <= 0.0 {
        return avant.0;
    }
    avant.0 + (apres.0 - avant.0) * avant.1 / denom
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::contour::{CAPTUR, CLIO_5_BLANCHE, Contour};
    use crate::dessus::pose::PoseDessus;
    use crate::dessus::scenes::{self, une_pose};
    use crate::largeur::{BUTEE_PROCHE, ROTATION_MAX};
    use crate::repere::vers_geographique;

    const CLIO: (Contour, f64) = (Contour::Releve(&CLIO_5_BLANCHE), 1.9);
    const RENAULT_CAPTUR: (Contour, f64) = (Contour::Releve(&CAPTUR), 2.04);

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    /// Appelle `essai` sur une route plate vers le nord : photo affichée à l'origine, voisines à `avances` m devant elle.
    fn sur_la_route<T>(
        (contour, hauteur): (Contour, f64),
        avances: &[f64],
        essai: impl FnOnce(&SousLeVehicule) -> T,
    ) -> T {
        let pose: PoseDessus = une_pose(hauteur, 0.0, 0.0, 0.0);
        let photo = |nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour);
        let voisines: Vec<_> = avances.iter().map(|&avance| photo(avance)).collect();
        essai(&SousLeVehicule {
            photos: Photos {
                affichee: photo(0.0),
                voisines: &voisines,
                sol: None,
            },
            limite: None,
        })
    }

    /// Points d'une grille de 0,1 m à 7 m au plus de la caméra, de part et d'autre.
    fn points() -> impl Iterator<Item = PointLocal> {
        (-70..=70)
            .flat_map(|i| (-70..=70).map(move |j| point(f64::from(j) * 0.1, f64::from(i) * 0.1)))
    }

    #[test]
    fn devant_tout_vient_de_la_photo_de_derriere_et_derriere_de_celle_de_devant() {
        for vehicule in [CLIO, RENAULT_CAPTUR] {
            for avances in [[-5.0, 5.0], [-7.0, 7.0], [-10.0, 6.0]] {
                sur_la_route(vehicule, &avances, |sol| {
                    let mut taches_de_la_vue_du_dessus = 0;
                    for p in points().filter(|p| p.nord.abs() > 1.5 * DEMI_RACCORD) {
                        let (loin, pres) = if p.nord > 0.0 { (0, 1) } else { (1, 0) };
                        if p.est.hypot(p.nord - avances[loin]) > PORTEE_VOISINE {
                            continue;
                        }
                        assert_eq!(sol.parts(p)[pres], 0.0, "{avances:?} {p:?}");
                        if sol.photos.affichee.cache(p, None) {
                            assert!((sol.parts(p)[loin] - 1.0).abs() < 1e-9, "{avances:?} {p:?}");
                            taches_de_la_vue_du_dessus +=
                                usize::from(sol.photos.source(p) == Source::Voisine(pres));
                        }
                    }
                    assert!(taches_de_la_vue_du_dessus > 20, "le défaut corrigé");
                });
            }
        }
    }

    #[test]
    fn le_bord_du_vehicule_est_fondu_vers_l_exterieur_seulement() {
        sur_la_route(CLIO, &[-5.0, 5.0], |sol| {
            for sens in [(0.0, 1.0), (1.0, 0.0), (0.6, -0.8), (-0.8, 0.6)] {
                let mut avant = 1.0;
                for pas in 100..900 {
                    let r = f64::from(pas) * 0.01;
                    let p = point(r * sens.0, r * sens.1);
                    let opacite: f64 = sol.parts(p).iter().sum();
                    if sol.photos.affichee.cache(p, None) {
                        assert!(
                            (opacite - 1.0).abs() < 1e-9,
                            "{p:?} : la carrosserie se voit"
                        );
                    }
                    assert!(opacite <= avant + 1e-9, "{p:?}");
                    assert!(
                        avant - opacite < 0.06,
                        "{p:?} : saut de {}",
                        avant - opacite
                    );
                    avant = opacite;
                }
                assert_eq!(avant, 0.0);
            }
        });
    }

    #[test]
    fn sous_la_camera_les_deux_voisines_se_fondent_l_une_dans_l_autre() {
        // À 7 m, les deux voient tout le sol sous la caméra
        sur_la_route(CLIO, &[-7.0, 7.0], |sol| {
            let part = |nord| sol.parts(point(0.3, nord))[0];
            assert!((part(0.0) - 0.5).abs() < 1e-9);
            assert_eq!((part(-1.0), part(1.0)), (0.0, 1.0));
            for pas in -100..100 {
                let saut = part(f64::from(pas + 1) * 0.01) - part(f64::from(pas) * 0.01);
                assert!((0.0..0.01).contains(&saut), "{saut}");
            }
        });
    }

    #[test]
    fn une_voisine_cachee_laisse_la_place_a_l_autre_et_sans_vue_le_vehicule_reste() {
        // Voisine de derrière à 3 m : son capot cache le sol jusqu'à 1,5 m devant la caméra, celle de devant le voit
        sur_la_route(CLIO, &[-3.0, 8.0], |sol| {
            assert_eq!(sol.parts(point(0.0, 0.8)), [0.0, 1.0]);
            assert_eq!(sol.parts(point(0.0, 3.5))[0], 1.0);
        });
        sur_la_route(CLIO, &[-3.0], |sol| {
            assert_eq!(sol.parts(point(0.0, 0.8)), [0.0, 0.0]);
            assert_eq!(sol.parts(point(0.0, 3.5)), [1.0, 0.0]);
        });
        sur_la_route(CLIO, &[], |sol| {
            assert_eq!(sol.parts(point(0.0, 1.2)), [0.0, 0.0]);
        });
    }

    #[test]
    fn a_5_m_d_ecart_aucun_filet_de_carrosserie_ne_reste_sous_la_camera() {
        // Contours avec leur marge : ni l'une ni l'autre ne verrait le sol au milieu
        sur_la_route(RENAULT_CAPTUR, &[-4.8, 4.8], |sol| {
            let milieu = point(0.0, 0.0);
            assert!(sol.photos.voisines.iter().all(|v| v.cache(milieu, None)));
            for p in points().filter(|p| sol.photos.affichee.cache(*p, None)) {
                let total: f64 = sol.parts(p).iter().sum();
                assert!((total - 1.0).abs() < 1e-9, "{p:?} : {total}");
            }
        });
    }

    #[test]
    fn pendant_une_mesure_la_droite_de_largeur_reste_sur_la_photo_affichee() {
        const CAMERA: LonLat = LonLat {
            lon: 5.0,
            lat: 47.3,
        };
        for (contour, hauteur) in [CLIO, RENAULT_CAPTUR] {
            let pose: PoseDessus = une_pose(hauteur, 0.0, 1.0, 0.0);
            let photo = |nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour);
            let voisines = [photo(-5.0), photo(5.0)];
            let mut sol = SousLeVehicule {
                photos: Photos {
                    affichee: photo(0.0),
                    voisines: &voisines,
                    sol: None,
                },
                limite: None,
            };
            // Au plus près, une droite tournée passe bien plus près de la caméra que la butée
            for distance in [BUTEE_PROCHE, 5.0, 8.0] {
                for angle in [-ROTATION_MAX, -15.0, 0.0, 30.0, ROTATION_MAX] {
                    let droite = Droite {
                        centre: vers_geographique(point(0.0, distance), CAMERA),
                        cap: 0.0,
                    }
                    .tournee(angle, 0.0);
                    let sur_la_droite =
                        (-120..=120).map(|d| vers_local(droite.point(f64::from(d) * 0.1), CAMERA));
                    sol.limite = Some(Limite::avant_la_droite(&droite, CAMERA));
                    for p in sur_la_droite {
                        assert_eq!(sol.parts(p), [0.0; 2], "{distance} m, {angle}° : {p:?}");
                    }
                    // En deçà, le véhicule reste masqué
                    assert_eq!(sol.parts(point(0.0, 2.5)), [1.0, 0.0]);
                }
            }
        }
    }

    #[test]
    fn une_droite_derriere_la_camera_limite_le_masque_de_ce_cote() {
        let camera = LonLat {
            lon: 5.0,
            lat: 47.3,
        };
        let droite = Droite {
            centre: vers_geographique(point(0.0, -4.0), camera),
            cap: 0.0,
        };
        let limite = Limite::avant_la_droite(&droite, camera);
        assert!(limite.permet(point(0.0, 5.0)) && limite.permet(point(0.0, -3.0)));
        assert!(!limite.permet(point(0.0, -4.0)));
    }

    #[test]
    fn l_accord_retrouve_l_ecart_d_exposition_devant_et_sous_la_camera() {
        // La voisine de derrière est plus sombre, d'un facteur qui croît vers l'avant ; un quart du sol est à l'ombre
        // dans la photo affichée seulement
        let (au_raccord, au_bout) = (0.9_f32, 0.6_f32);
        sur_la_route(CLIO, &[-5.0, 5.0], |sol| {
            let accords = sol.accords(|source, (u, _)| match source {
                Source::Affichee if u > 0.45 && u < 0.52 => [0.1; 3],
                Source::Affichee => [0.5, 0.4, 0.3],
                Source::Voisine(0) => {
                    // Devant elle, à plus de 7 m : le bout ; plus près, sur les côtés : le raccord
                    let facteur = if (u - 0.5).abs() < 0.07 {
                        au_bout
                    } else {
                        au_raccord
                    };
                    [0.5, 0.4, 0.3].map(|c| (c + PLANCHER) * facteur - PLANCHER)
                }
                Source::Voisine(_) => [0.5, 0.4, 0.3],
            });
            for c in 0..3 {
                assert!(
                    (accords[0].au_raccord[c] + au_raccord.ln()).abs() < 1e-3,
                    "{accords:?}"
                );
                assert!(
                    (accords[0].au_bout[c] + au_bout.ln()).abs() < 1e-3,
                    "{accords:?}"
                );
                assert!(
                    accords[1].au_bout[c].abs() < 1e-6 && accords[1].au_raccord[c].abs() < 1e-6
                );
            }
        });
    }

    /// Une bosse : la photo affichée monte de 6 %, le sommet est à 3 m devant elle, puis la route redescend.
    #[test]
    fn sur_une_bosse_chaque_photo_montre_le_meme_point_du_sol() {
        let bosse = scenes::terrain(|est, nord| -0.02 * (nord - 3.0).powi(2) + 0.03 * est);
        let contour = CLIO.0;
        let au_sol = |nord: f64| PoseDessus {
            niveau_sol: Some(bosse.altitude(0.0, nord)),
            ..une_pose(1.9, 0.0, 3.4, 1.0)
        };
        let poses = [0.0, -5.0, 5.0].map(au_sol);
        let photo =
            |rang: usize, nord| PhotoDessus::nouvelle(point(0.0, nord), &poses[rang], &contour);
        let voisines = [photo(1, -5.0), photo(2, 5.0)];
        let sol = SousLeVehicule {
            photos: Photos {
                affichee: photo(0, 0.0),
                voisines: &voisines,
                sol: Some(&bosse),
            },
            limite: None,
        };
        let mut vus = 0;
        for (i, j) in (0..32).flat_map(|i| (0..20).map(move |j| (i, j))) {
            let place = (f64::from(i) / 32.0, 0.6 + f64::from(j) * 0.02);
            let Some(vu) = sol.point_vu(place) else {
                continue;
            };
            vus += 1;
            // Le point est sur le relief, dans la direction où la photo affichée le montre
            let affichee = &sol.photos.affichee;
            let exact = affichee.vers_le_sol(vu, Some(&bosse));
            let (x, y) = affichee.projection().pixel(exact);
            let ecart = (x - place.0 + 0.5).rem_euclid(1.0) - 0.5;
            let a_la_verticale = place.1 > 0.97;
            assert!((y - place.1).abs() < 1e-4, "{place:?} : {y}");
            assert!(a_la_verticale || ecart.abs() < 1e-4, "{place:?} : {x}");
            // Et la voisine se lit dans la direction de ce même point
            for voisine in &voisines {
                let (lu, attendu) = (
                    sol.rayon(voisine, vu),
                    voisine.vers_le_sol(vu, Some(&bosse)),
                );
                for k in 0..3 {
                    assert!((lu[k] - attendu[k]).abs() < 1e-9, "{vu:?}");
                }
            }
        }
        assert!(vus > 400, "{vus}");
    }

    #[test]
    fn un_rayon_s_arrete_au_premier_sol_rencontre() {
        // Un talus de 3 m commence à 4 m devant : au ras de la route, la photo montre le talus et non la route derrière lui
        let talus = scenes::terrain(|_, nord| if nord < 4.5 { 0.0 } else { 3.0 });
        sur_la_route(CLIO, &[-5.0, 5.0], |sol| {
            let photos = Photos {
                sol: Some(&talus),
                ..sol.photos
            };
            let avec_talus = SousLeVehicule { photos, ..*sol };
            let vers = |nord: f64| {
                let norme = nord.hypot(1.9);
                [0.0, nord / norme, -1.9 / norme]
            };
            let pres = avec_talus.point_du_sol(vers(3.0)).expect("route");
            assert!((pres.nord - 3.0).abs() < 1e-6, "{pres:?}");
            let loin = avec_talus.point_du_sol(vers(12.0)).expect("talus");
            assert!((4.0..5.0).contains(&loin.nord), "{loin:?}");
            assert!(avec_talus.point_du_sol(vers(-20.0)).is_none(), "trop loin");
        });
    }

    #[test]
    fn une_bande_que_personne_ne_voit_est_comblee_par_le_sol_voisin() {
        // Sommet d'une bosse sous la photo affichée : chaque voisine, penchée en arrière, voit moins près de la caméra
        let bosse = scenes::terrain(|_, nord| -0.016 * nord * nord);
        let contour = CLIO.0;
        let pose = |nord: f64, avant| PoseDessus {
            niveau_sol: Some(bosse.altitude(0.0, nord)),
            ..une_pose(1.9, 0.0, avant, 0.0)
        };
        let poses = [pose(0.0, 0.0), pose(-5.0, 9.1), pose(5.0, -9.1)];
        let photo =
            |rang: usize, nord| PhotoDessus::nouvelle(point(0.0, nord), &poses[rang], &contour);
        let voisines = [photo(1, -5.0), photo(2, 5.0)];
        let sol = SousLeVehicule {
            photos: Photos {
                affichee: photo(0, 0.0),
                voisines: &voisines,
                sol: Some(&bosse),
            },
            limite: None,
        };
        let mut combles = 0;
        for p in (-300..=300).map(|k| point(0.0, f64::from(k) * 0.01)) {
            let vue = [0, 1].map(|rang| sol.vue_de_la_voisine(rang, p));
            let donne = sol.reconstitution(p);
            assert!(
                (donne.parts.iter().sum::<f64>() - 1.0).abs() < 1e-9,
                "{p:?}"
            );
            if vue != [0.0; 2] {
                assert_eq!(donne.etirements, [0.0; 2], "{p:?} : rien à étirer");
                continue;
            }
            combles += 1;
            for rang in [0, 1] {
                let lu = sol.point_etire(rang, p, donne.etirements[rang]);
                assert!(sol.vue_de_la_voisine(rang, lu) > 0.0, "{p:?} : {lu:?}");
            }
        }
        assert!(combles > 0, "l'essai a une bande cachée");
    }

    #[test]
    fn point_du_sol_converge_sur_talus_convexe() {
        use crate::dessus::terrain::{COTE_LECTURE, Grille, PAS};

        // Talus raide qui rend la regula falsi pure lente d'un côté.
        let n = COTE_LECTURE;
        let altitudes = (0..n * n)
            .map(|k| {
                let nord = (k / n) as f64 * PAS - (n / 2) as f64 * PAS;
                if nord > 3.0 {
                    0.5 * (nord - 3.0).powi(2)
                } else {
                    0.0
                }
            })
            .collect();
        let talus = Grille::nouvelle(n, altitudes).unwrap();
        let mut pose = une_pose(2.0, 0.0, 0.0, 0.0);
        pose.niveau_sol = Some(0.0);
        let sol = SousLeVehicule {
            photos: Photos {
                affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &CLIO.0),
                voisines: &[],
                sol: Some(&talus),
            },
            limite: None,
        };
        let rayon = [0.0, 0.99, -0.141_067_359_796_658_85];
        let p = sol.point_du_sol(rayon).expect("intersection trouvée");
        let t = p.nord / rayon[1];
        let z_rayon = 2.0 + t * rayon[2];
        let z_sol = sol.hauteur_du_sol(p);
        assert!(
            (z_rayon - z_sol).abs() < 0.005,
            "écart vertical trop fort : {} m",
            (z_rayon - z_sol).abs()
        );
    }

    #[test]
    fn point_du_sol_sans_hauteur_renvoie_none() {
        sur_la_route((CLIO.0, 0.0), &[-5.0, 5.0], |sol| {
            let rayon_plongeant = [0.0, 0.8, -0.6];
            let rayon_horizontal = [0.0, 1.0, 0.0];
            assert_eq!(sol.point_du_sol(rayon_plongeant), None);
            assert_eq!(sol.point_du_sol(rayon_horizontal), None);
        });
    }

    #[test]
    fn point_du_sol_plat_est_exact_et_borne() {
        sur_la_route((CLIO.0, 2.0), &[-5.0, 5.0], |sol| {
            // Vers le ciel ou horizontal : pas d'intersection.
            assert_eq!(sol.point_du_sol([0.0, 1.0, 0.1]), None);
            assert_eq!(sol.point_du_sol([0.0, 1.0, 0.0]), None);
            // Intersection exacte à 4,0 m devant.
            let norme = 4.0_f64.hypot(2.0);
            let p = sol
                .point_du_sol([0.0, 4.0 / norme, -2.0 / norme])
                .expect("sol plat");
            assert!((p.nord - 4.0).abs() < 1e-12 && p.est.abs() < 1e-12);
            // Au-delà de PORTEE_VOISINE : None.
            let loin = 20.0_f64.hypot(2.0);
            assert_eq!(sol.point_du_sol([0.0, 20.0 / loin, -2.0 / loin]), None);
        });
    }

    #[test]
    fn plus_de_deux_voisines_ne_panique_pas() {
        sur_la_route(CLIO, &[-5.0, 5.0, 9.0], |sol| {
            assert_eq!(sol.photos.voisines.len(), 3);
            let p = point(0.0, 2.0);
            let r = sol.reconstitution(p);
            assert!((r.parts.iter().sum::<f64>() - 1.0).abs() < 1e-9);
            let accords = sol.accords(|_, _| [0.5, 0.5, 0.5]);
            assert_eq!(accords.len(), VOISINES_MAX);
        });
    }
}
