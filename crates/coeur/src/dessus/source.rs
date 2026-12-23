// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Quelle photo fournit un point du sol quand le véhicule de la photo affichée le cache.
//!
//! Règle (`sourceOf`, `src/dessus-terrain.js:152`) : hors du contour de la photo affichée, c'est elle, non retouchée ;
//! dessous, la voisine qui voit le point depuis 15 m au plus, d'erreur attendue [`PhotoDessus::erreur_attendue`] la plus
//! faible, comptée [`FACTEUR_OMBRE`] fois dans l'ellipse de son propre véhicule (ombre et reflets) ; à défaut, celle qui ne
//! mord que sur la marge de son contour ([`DEBORD_D_UNE_VOISINE`]) ; à défaut, la photo affichée. La même règle sert au rendu, aux tuiles utiles et à l'incertitude.
//!
//! Les positions sont en mètres (est, nord) depuis la caméra de la photo affichée.

use crate::dessus::cadre::DEMI_LONG;
use crate::dessus::contour::{Contour, dans_ellipse};
use crate::dessus::pose::PoseDessus;
use crate::dessus::projection::Projection;
use crate::dessus::terrain::Grille;
use crate::points::Vecteur;
use crate::repere::PointLocal;

/// Distance (m) au-delà de laquelle une voisine ne fournit rien, ni à la photo affichée ni à un point : `REACH`,
/// `src/dessus-cv.js:9`.
pub const PORTEE_VOISINE: f64 = DEMI_LONG;
/// Facteur de l'erreur attendue d'une voisine dans l'ellipse de son propre véhicule : `SHADE`, `src/dessus-terrain.js:54`
/// (ville d946f2cf, 09/11/2026 : des taches sombres sans lui).
pub const FACTEUR_OMBRE: f64 = 3.0;

/// Débord (degrés) permis sur le véhicule d'une voisine là où aucune autre photo ne voit le sol : son contour relevé a 2,5° de
/// marge, où le sol se voit presque toujours. Sans lui, à moins de 5 m d'écart, une bande de carrosserie resterait sous la
/// caméra (photo 8402a94e, une fois calée).
pub const DEBORD_D_UNE_VOISINE: f64 = 2.0;

/// Une photo qui peut fournir du sol : sa position, sa pose et son contour.
#[derive(Clone, Copy, Debug)]
pub struct PhotoDessus<'a> {
    /// Position de la caméra (m, est et nord) depuis celle de la photo affichée.
    pub position: PointLocal,
    pub pose: &'a PoseDessus,
    pub contour: &'a Contour,
    projection: Projection,
}

/// La photo affichée, ses voisines utilisables (au plus deux) et le terrain autour de la photo affichée (`None` : sol plat).
#[derive(Clone, Copy, Debug)]
pub struct Photos<'a> {
    pub affichee: PhotoDessus<'a>,
    pub voisines: &'a [PhotoDessus<'a>],
    pub sol: Option<&'a Grille>,
}

impl<'a> Photos<'a> {
    /// Position (est, nord, hauteur en mètres) de la caméra de `photo` dans le repère des sommets du maillage de `sol` :
    /// est et nord depuis la photo affichée ; hauteur au-dessus de l'altitude de référence des sommets, qui est le niveau
    /// du sol de la photo affichée (`Grille::sommets`). Sans maillage, le sol est à la référence. C'est ce que lit le
    /// shader : même rayon que [`PhotoDessus::vers_le_sol`].
    pub fn camera_dans_les_sommets(&self, photo: &PhotoDessus) -> [f64; 3] {
        let niveau = |pose: &PoseDessus| match (self.sol, pose.niveau_sol) {
            (Some(_), Some(niveau)) => niveau,
            _ => 0.0,
        };
        let hauteur = photo.pose.hauteur + niveau(photo.pose) - niveau(self.affichee.pose);
        [photo.position.est, photo.position.nord, hauteur]
    }

    /// Source du point (mètres depuis la caméra de la photo affichée) : [`choisir_source`].
    pub fn source(&self, point: PointLocal) -> Source {
        choisir_source(point, self.sol, &self.affichee, self.voisines)
    }

    /// La photo de cette source.
    pub fn photo(&self, source: Source) -> &PhotoDessus<'a> {
        match source {
            Source::Affichee => &self.affichee,
            Source::Voisine(rang) => &self.voisines[rang],
        }
    }
}

/// Photo dont vient un point du sol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// La photo affichée.
    Affichee,
    /// La voisine de ce rang dans la liste donnée.
    Voisine(usize),
}

/// Une voisine est utilisable si son cap est connu et si elle est à [`PORTEE_VOISINE`] au plus de la photo affichée
/// (`position` : mètres depuis celle-ci). Qu'elle soit à 360° se juge ailleurs.
pub fn voisine_utilisable(position: PointLocal, cap: Option<f64>) -> bool {
    cap.is_some() && position.est.hypot(position.nord) <= PORTEE_VOISINE
}

impl<'a> PhotoDessus<'a> {
    pub fn nouvelle(position: PointLocal, pose: &'a PoseDessus, contour: &'a Contour) -> Self {
        Self {
            position,
            pose,
            contour,
            projection: Projection::nouvelle(pose.verticale_vraie, pose.cap),
        }
    }

    /// Projection de la caméra de la photo (sert aux tuiles utiles).
    pub fn projection(&self) -> &Projection {
        &self.projection
    }

    /// Point (est, nord) du sol vu depuis cette photo, en mètres depuis sa caméra, avec la direction de la caméra au
    /// point : (est, nord, hauteur relative du sol à la caméra). `sol` : terrain autour de la photo affichée, `None` en
    /// sol plat. Le sol sous la caméra est à `niveau_sol` s'il est connu.
    pub fn vers_le_sol(&self, point: PointLocal, sol: Option<&Grille>) -> [f64; 3] {
        let denivele = match (sol, self.pose.niveau_sol) {
            (Some(grille), Some(niveau)) => grille.altitude(point.est, point.nord) - niveau,
            _ => 0.0,
        };
        [
            point.est - self.position.est,
            point.nord - self.position.nord,
            denivele - self.pose.hauteur,
        ]
    }

    /// Le véhicule de cette photo cache-t-il le point (mètres depuis la caméra de la photo affichée) ?
    pub fn cache(&self, point: PointLocal, sol: Option<&Grille>) -> bool {
        let [est, nord, z] = self.vers_le_sol(point, sol);
        let depuis_la_camera = PointLocal { est, nord };
        let denivele = z + self.pose.hauteur;
        self.contour
            .cache_avec(depuis_la_camera, denivele, self.pose, &self.projection)
    }

    /// Écart (degrés) entre la direction `rayon` (est, nord, haut) depuis la caméra et le véhicule de cette photo, négatif si
    /// le véhicule la cache : [`Contour::marge`].
    pub fn marge_du_vehicule(&self, rayon: Vecteur) -> f64 {
        self.contour.marge(rayon, self.pose.cap, &self.projection)
    }

    /// Distance horizontale (m) de la caméra au point.
    fn distance(&self, point: PointLocal) -> f64 {
        (point.est - self.position.est).hypot(point.nord - self.position.nord)
    }

    /// Erreur attendue (m) d'un point du sol à la distance `distance`, due à l'inclinaison : `(H² + d²) / H × σ` avec
    /// `σ` en radians (`tiltError`, `src/dessus-terrain.js:149`). Le site a un seul écart-type d'inclinaison ; Visura en a
    /// deux (tangage, roulis) : le plus grand, par prudence (choix de Visura), car il ne s'agit que de classer les photos.
    pub fn erreur_attendue(&self, distance: f64) -> f64 {
        let sigma = self
            .pose
            .sigma_inclinaison
            .tangage
            .max(self.pose.sigma_inclinaison.roulis);
        let hauteur = self.pose.hauteur;
        (hauteur * hauteur + distance * distance) / hauteur * sigma.to_radians()
    }

    /// Erreur attendue au point, avec l'ombre : [`FACTEUR_OMBRE`] fois dans l'ellipse de son véhicule.
    /// Coefficients `(a, b)` de l'erreur attendue en fonction du carré de la distance : `a × d² + b`, la même que
    /// [`PhotoDessus::erreur_attendue`] (le shader n'a pas à en recopier la formule).
    pub fn coefficients_de_l_erreur(&self) -> (f64, f64) {
        let ordonnee = self.erreur_attendue(0.0);
        (self.erreur_attendue(1.0) - ordonnee, ordonnee)
    }

    fn erreur_au_point(&self, point: PointLocal) -> f64 {
        let depuis_la_camera = PointLocal {
            est: point.est - self.position.est,
            nord: point.nord - self.position.nord,
        };
        let ombre = if dans_ellipse(depuis_la_camera, self.pose.cap) {
            FACTEUR_OMBRE
        } else {
            1.0
        };
        self.erreur_attendue(self.distance(point)) * ombre
    }
}

/// Photo qui fournit le point (mètres depuis la caméra de la photo affichée) : l'affichée hors de son contour ; dessous
/// la voisine de plus faible erreur attendue qui voit le point d'au plus [`PORTEE_VOISINE`] ; à défaut
/// [`voisine_qui_deborde`] ; à défaut l'affichée. `sol` : terrain autour de la photo affichée (`None` : sol plat). `sourceOf`, `src/dessus-terrain.js:152`.
pub fn choisir_source(
    point: PointLocal,
    sol: Option<&Grille>,
    affichee: &PhotoDessus,
    voisines: &[PhotoDessus],
) -> Source {
    if !affichee.cache(point, sol) {
        return Source::Affichee;
    }
    let mut meilleure = (Source::Affichee, f64::INFINITY);
    for (rang, voisine) in voisines.iter().enumerate() {
        if voisine.distance(point) > PORTEE_VOISINE || voisine.cache(point, sol) {
            continue;
        }
        let erreur = voisine.erreur_au_point(point);
        if erreur < meilleure.1 {
            meilleure = (Source::Voisine(rang), erreur);
        }
    }
    if meilleure.0 == Source::Affichee {
        return voisine_qui_deborde(point, sol, voisines).map_or(Source::Affichee, Source::Voisine);
    }
    meilleure.0
}

/// Rang de la voisine dont le véhicule relevé cache le point du moindre angle, [`DEBORD_D_UNE_VOISINE`] au plus.
fn voisine_qui_deborde(
    point: PointLocal,
    sol: Option<&Grille>,
    voisines: &[PhotoDessus],
) -> Option<usize> {
    let marge = |voisine: &PhotoDessus| {
        let releve = matches!(voisine.contour, Contour::Releve(_));
        (releve && voisine.distance(point) <= PORTEE_VOISINE)
            .then(|| voisine.marge_du_vehicule(voisine.vers_le_sol(point, sol)))
            .filter(|&marge| marge >= -DEBORD_D_UNE_VOISINE)
    };
    voisines
        .iter()
        .enumerate()
        .filter_map(|(rang, voisine)| Some((rang, marge(voisine)?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(rang, _)| rang)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::contour::{CAPTUR, CLIO_5_BLANCHE};
    use crate::dessus::scenes::une_pose;

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    /// Photo affichée à l'origine et deux voisines à 5 m devant et derrière, cap nord, contour de la Clio (1,90 m).
    #[test]
    fn en_ligne_droite_chaque_voisine_sert_son_cote() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let devant = PhotoDessus::nouvelle(point(0.0, 5.0), &pose, &contour);
        let derriere = PhotoDessus::nouvelle(point(0.0, -5.0), &pose, &contour);
        let voisines = [devant, derriere];
        // Hors du contour : la photo affichée
        assert_eq!(
            choisir_source(point(0.0, 9.0), None, &affichee, &voisines),
            Source::Affichee
        );
        // Sol caché devant la photo affichée : la voisine de devant le cache aussi (à 3 m, sous son capot arrière),
        // celle de derrière le voit ; et réciproquement derrière
        assert_eq!(
            choisir_source(point(0.0, 2.0), None, &affichee, &voisines),
            Source::Voisine(1)
        );
        assert_eq!(
            choisir_source(point(0.0, -2.0), None, &affichee, &voisines),
            Source::Voisine(0)
        );
        // Au milieu, côté du véhicule : chaque voisine est à égale distance, la première gagne l'égalité
        assert_eq!(
            choisir_source(point(1.0, 0.0), None, &affichee, &voisines),
            Source::Voisine(0)
        );
    }

    #[test]
    fn sans_voisine_ou_sans_voisine_utile_la_photo_affichee_reste() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Ellipse;
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        assert_eq!(
            choisir_source(point(0.0, 1.0), None, &affichee, &[]),
            Source::Affichee
        );
        // Une voisine à 4 m : son ellipse cache le point (0, 1), et l'affichée aussi : sol jamais vu, repli sur l'affichée
        let proche = PhotoDessus::nouvelle(point(0.0, 4.0), &pose, &contour);
        assert_eq!(
            choisir_source(point(0.0, 1.0), None, &affichee, &[proche]),
            Source::Affichee
        );
        // Une voisine à 20 m du point : hors de portée
        let loin = PhotoDessus::nouvelle(point(0.0, 20.0), &pose, &contour);
        assert_eq!(
            choisir_source(point(0.0, 0.5), None, &affichee, &[loin]),
            Source::Affichee
        );
    }

    #[test]
    fn le_sol_cache_par_les_deux_voisines_vient_de_la_marge_de_l_une_d_elles() {
        // Photo 8402a94e (A38), une fois calée : ses voisines, à 4,80 et 4,88 m, cachent toutes deux une bande sous la caméra
        let pose = une_pose(2.04, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CAPTUR);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let voisines =
            [-4.88, 4.80].map(|nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour));
        let mut caches_par_tous = 0;
        for (i, j) in (-120..=120).flat_map(|i| (-60..=60).map(move |j| (i, j))) {
            let p = point(f64::from(j) * 0.05, f64::from(i) * 0.05);
            if !affichee.cache(p, None) {
                continue;
            }
            caches_par_tous += usize::from(voisines.iter().all(|v| v.cache(p, None)));
            let source = choisir_source(p, None, &affichee, &voisines);
            assert_ne!(source, Source::Affichee, "{p:?} : le véhicule reste");
        }
        assert!(caches_par_tous > 50, "{caches_par_tous} points");
        // Bien plus près, leurs vraies carrosseries le cachent : la photo affichée reste
        let voisines =
            [-3.0, 3.0].map(|nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour));
        let source = choisir_source(point(0.0, 0.0), None, &affichee, &voisines);
        assert_eq!(source, Source::Affichee);
    }

    #[test]
    fn dans_l_ellipse_de_la_voisine_son_erreur_compte_trois_fois() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let releve = Contour::Releve(&CLIO_5_BLANCHE);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &releve);
        // Voisines à 5 m devant (A) et derrière (B) ; le point (0, 1) est à 4 m de A (dans son ellipse) et à 6 m de B
        let a = PhotoDessus::nouvelle(point(0.0, 5.0), &pose, &releve);
        let b = PhotoDessus::nouvelle(point(0.0, -5.0), &pose, &releve);
        let p = point(0.0, 1.0);
        // Sans l'ombre, A (4 m) gagnerait ; l'ombre de A (4 m < 5,8 m) triple son erreur : B (6 m, hors ellipse) gagne
        assert!(a.erreur_au_point(p) > b.erreur_au_point(p));
        assert_eq!(
            choisir_source(p, None, &affichee, &[a, b]),
            Source::Voisine(1)
        );
    }

    #[test]
    fn l_erreur_attendue_est_celle_du_site() {
        let pose = une_pose(2.0, 0.0, 0.0, 0.0);
        let contour = Contour::Ellipse;
        let photo = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        // (H² + d²) / H × σ : H = 2, d = 6, σ = 1° (le plus grand des deux écarts-types) = (4 + 36) / 2 × 1°
        let attendue = 20.0 * 1.0_f64.to_radians();
        assert!((photo.erreur_attendue(6.0) - attendue).abs() < 1e-12);
    }

    #[test]
    fn les_coefficients_redonnent_l_erreur_attendue() {
        let pose = une_pose(2.3, 1.0, 0.5, 0.0);
        let contour = Contour::Ellipse;
        let photo = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let (a, b) = photo.coefficients_de_l_erreur();
        for distance in [0.0, 3.0, 9.5, 15.0] {
            let attendue = photo.erreur_attendue(distance);
            assert!((a * distance * distance + b - attendue).abs() < 1e-12);
        }
    }

    #[test]
    fn la_camera_d_une_voisine_est_a_son_niveau_de_route_dans_le_repere_des_sommets() {
        let affichee_pose = une_pose(2.0, 0.0, 0.0, 0.0);
        let voisine_pose = PoseDessus {
            niveau_sol: Some(300.8),
            ..une_pose(2.1, 0.0, 0.0, 0.0)
        };
        let contour = Contour::Ellipse;
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &affichee_pose, &contour);
        let voisines = [PhotoDessus::nouvelle(
            point(1.0, -5.0),
            &voisine_pose,
            &contour,
        )];
        let grille = Grille::nouvelle(31, vec![300.0; 31 * 31]).unwrap();
        let avec_relief = Photos {
            affichee,
            voisines: &voisines,
            sol: Some(&grille),
        };
        let [est, nord, haut] = avec_relief.camera_dans_les_sommets(&voisines[0]);
        assert_eq!((est, nord), (1.0, -5.0));
        assert!(
            (haut - 2.9).abs() < 1e-12,
            "2,1 m + 0,8 m de dénivelé : {haut}"
        );
        assert_eq!(avec_relief.camera_dans_les_sommets(&affichee)[2], 2.0);
        // Sol plat : les sommets sont à la référence, chaque caméra à sa hauteur
        let plat = Photos {
            sol: None,
            ..avec_relief
        };
        assert_eq!(plat.camera_dans_les_sommets(&voisines[0])[2], 2.1);
    }

    #[test]
    fn une_voisine_sans_cap_ou_trop_loin_est_ecartee() {
        assert!(voisine_utilisable(point(0.0, 15.0), Some(10.0)));
        assert!(!voisine_utilisable(point(0.0, 15.1), Some(10.0)));
        assert!(!voisine_utilisable(point(3.0, 4.0), None));
    }

    #[test]
    fn le_relief_change_le_point_vu_par_la_voisine() {
        // Sol qui monte de 20 % vers le nord : le point (0, 3) est 0,6 m plus haut que le sol sous la caméra
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Ellipse;
        let photo = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let altitudes = (0..31 * 31)
            .map(|k| 300.0 + 0.2 * ((k / 31) as f64 - 15.0))
            .collect();
        let grille = Grille::nouvelle(31, altitudes).unwrap();
        let [est, nord, z] = photo.vers_le_sol(point(0.0, 3.0), Some(&grille));
        assert_eq!((est, nord), (0.0, 3.0));
        assert!((z - (0.6 - 1.9)).abs() < 1e-9);
        assert!((photo.vers_le_sol(point(0.0, 3.0), None)[2] + 1.9).abs() < 1e-12);
    }
}
