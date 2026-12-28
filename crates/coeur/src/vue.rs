// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vue perspective sur une photo, par ses angles.
//!
//! Repère : le centre de la photo est la direction `(lacet 0, tangage 0)`. Le lacet croît vers la droite, le
//! tangage vers le haut. Une direction du monde s'écrit `(sin lacet · cos tangage, sin tangage, cos lacet · cos tangage)`
//! sur les axes (droite, haut, avant).
//!
//! Position à l'écran : `x` de -1 (bord gauche) à +1 (bord droit), `y` de -1 (bas) à +1 (haut), centre en `(0, 0)`.
//! `rapport` est la largeur de l'écran divisée par sa hauteur. La formule est recopiée dans `photo.wgsl` : toute
//! modification ici doit s'y retrouver.

use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use geo::geodesie::LonLat;

/// Champ vertical minimal (zoom maximal) : 10°.
pub const CHAMP_MIN: f64 = 10.0 * PI / 180.0;
/// Champ vertical maximal (zoom minimal) : 100°.
pub const CHAMP_MAX: f64 = 100.0 * PI / 180.0;
/// Nombre d'échantillons, par côté de l'écran, pour trouver les tuiles visibles.
const ECHANTILLONS: usize = 48;
/// Roulis le plus grand : 10°, au-delà de toute caméra de véhicule. Il borne aussi la rotation de l'écran quand on
/// regarde le sol ou le ciel, où la verticale n'a plus de direction dans l'image. Choix de Visura.
const ROULIS_MAX: f64 = 10.0 * PI / 180.0;
/// Part de l'écran échantillonnée au-delà de ses bords, pour charger les tuiles juste hors champ.
const MARGE_ECHANTILLONS: f64 = 1.1;

/// Direction regardée et ouverture de la vue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vue {
    /// Lacet du centre de l'écran, en radians, dans ]-π, π].
    pub lacet: f64,
    /// Tangage du centre de l'écran, en radians, dans [-π/2, π/2].
    pub tangage: f64,
    /// Champ vertical, en radians, dans [`CHAMP_MIN`, `CHAMP_MAX`].
    pub champ_vertical: f64,
    /// Angle, en radians, du haut de l'écran vers la droite de la photo ; 0 : la photo telle qu'elle a été prise.
    pub roulis: f64,
}

/// Ramène un angle dans ]-π, π].
pub fn normaliser_angle(angle: f64) -> f64 {
    let reste = (angle + PI).rem_euclid(TAU);
    if reste == 0.0 { PI } else { reste - PI }
}

/// Vecteur unitaire (droite, haut, avant) d'une direction.
fn vecteur(lacet: f64, tangage: f64) -> [f64; 3] {
    [
        lacet.sin() * tangage.cos(),
        tangage.sin(),
        lacet.cos() * tangage.cos(),
    ]
}

fn produit_scalaire(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Direction (lacet, tangage) d'un vecteur non nul.
fn angles(v: [f64; 3]) -> (f64, f64) {
    (v[0].atan2(v[2]), v[1].atan2(v[0].hypot(v[2])))
}

/// Cap de `vers` vu depuis `de`, en radians depuis le nord vers l'est (cap initial sur la sphère).
pub fn azimut(de: LonLat, vers: LonLat) -> f64 {
    let (phi1, phi2) = (de.lat.to_radians(), vers.lat.to_radians());
    let ecart = (vers.lon - de.lon).to_radians();
    let est = ecart.sin() * phi2.cos();
    let nord = phi1.cos() * phi2.sin() - phi1.sin() * phi2.cos() * ecart.cos();
    est.atan2(nord)
}

impl Vue {
    /// Axes de la caméra dans le repère de la photo : (droite, haut, avant).
    pub fn axes(&self) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let (droite, haut, avant) = self.axes_sans_roulis();
        let (sin, cos) = self.roulis.sin_cos();
        (
            std::array::from_fn(|i| cos * droite[i] - sin * haut[i]),
            std::array::from_fn(|i| cos * haut[i] + sin * droite[i]),
            avant,
        )
    }

    fn axes_sans_roulis(&self) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let droite = [self.lacet.cos(), 0.0, -self.lacet.sin()];
        let haut = [
            -self.tangage.sin() * self.lacet.sin(),
            self.tangage.cos(),
            -self.tangage.sin() * self.lacet.cos(),
        ];
        (droite, haut, vecteur(self.lacet, self.tangage))
    }

    /// La même vue, tournée autour de son centre pour que la verticale `zenith` (droite, haut, avant, dans le repère de
    /// la photo) y soit verticale ; `None` : la photo telle qu'elle a été prise.
    pub fn redressee(&self, zenith: Option<[f64; 3]>) -> Self {
        let (droite, haut, _) = self.axes_sans_roulis();
        let roulis = zenith.map_or(0.0, |zenith| {
            produit_scalaire(zenith, droite)
                .atan2(produit_scalaire(zenith, haut))
                .clamp(-ROULIS_MAX, ROULIS_MAX)
        });
        Self { roulis, ..*self }
    }

    /// Demi-hauteur de l'écran à une unité de la caméra.
    fn demi_hauteur(&self) -> f64 {
        (self.champ_vertical / 2.0).tan()
    }

    /// Champ horizontal, en radians, pour un écran de rapport largeur/hauteur donné.
    pub fn champ_horizontal(&self, rapport: f64) -> f64 {
        2.0 * (self.demi_hauteur() * rapport).atan()
    }

    /// Direction (lacet, tangage) vue à la position `(x, y)` de l'écran.
    pub fn direction(&self, x: f64, y: f64, rapport: f64) -> (f64, f64) {
        let (droite, haut, avant) = self.axes();
        let demi = self.demi_hauteur();
        let (sx, sy) = (x * rapport * demi, y * demi);
        angles([
            avant[0] + droite[0] * sx + haut[0] * sy,
            avant[1] + droite[1] * sx + haut[1] * sy,
            avant[2] + droite[2] * sx + haut[2] * sy,
        ])
    }

    /// Position à l'écran d'une direction ; `None` si elle est derrière la caméra. Le résultat peut sortir de
    /// [-1, 1] : c'est à l'appelant de décider s'il est visible.
    pub fn position(&self, lacet: f64, tangage: f64, rapport: f64) -> Option<(f64, f64)> {
        let (droite, haut, avant) = self.axes();
        let direction = vecteur(lacet, tangage);
        let profondeur = produit_scalaire(direction, avant);
        if profondeur <= 1e-9 {
            return None;
        }
        let demi = self.demi_hauteur();
        Some((
            produit_scalaire(direction, droite) / (profondeur * rapport * demi),
            produit_scalaire(direction, haut) / (profondeur * demi),
        ))
    }

    /// Segment entre deux directions `(lacet, tangage)` découpé au plan proche devant la caméra, projeté en
    /// coordonnées écran normalisées `((ax, ay), (bx, by))` ; `None` si les deux bouts sont derrière la caméra.
    pub fn segment(
        &self,
        a: (f64, f64),
        b: (f64, f64),
        rapport: f64,
    ) -> Option<((f64, f64), (f64, f64))> {
        const EPS: f64 = 1e-3;
        let (droite, haut, avant) = self.axes();
        let mut va = vecteur(a.0, a.1);
        let mut vb = vecteur(b.0, b.1);
        let mut pa = produit_scalaire(va, avant);
        let mut pb = produit_scalaire(vb, avant);
        if pa <= EPS && pb <= EPS {
            return None;
        }
        if pa <= EPS {
            let t = (EPS - pa) / (pb - pa);
            va = [
                va[0] + t * (vb[0] - va[0]),
                va[1] + t * (vb[1] - va[1]),
                va[2] + t * (vb[2] - va[2]),
            ];
            pa = EPS;
        } else if pb <= EPS {
            let t = (EPS - pb) / (pa - pb);
            vb = [
                vb[0] + t * (va[0] - vb[0]),
                vb[1] + t * (va[1] - vb[1]),
                vb[2] + t * (va[2] - vb[2]),
            ];
            pb = EPS;
        }
        let demi = self.demi_hauteur();
        let proj = |v: [f64; 3], p: f64| {
            (
                produit_scalaire(v, droite) / (p * rapport * demi),
                produit_scalaire(v, haut) / (p * demi),
            )
        };
        Some((proj(va, pa), proj(vb, pb)))
    }

    /// Vue tournée de `delta_lacet` et `delta_tangage` (radians) ; le tangage reste dans ±90°.
    pub fn tourner(&self, delta_lacet: f64, delta_tangage: f64) -> Self {
        Self {
            lacet: normaliser_angle(self.lacet + delta_lacet),
            tangage: (self.tangage + delta_tangage).clamp(-FRAC_PI_2, FRAC_PI_2),
            ..*self
        }
    }

    /// Vue zoomée : `facteur` > 1 rétrécit le champ (on se rapproche) ; le champ reste dans les bornes.
    pub fn zoomer(&self, facteur: f64) -> Self {
        Self {
            champ_vertical: (self.champ_vertical / facteur).clamp(CHAMP_MIN, CHAMP_MAX),
            ..*self
        }
    }

    /// Vue centrée qui montre en entier une photo plane de `champ_horizontal` (radians) et de `rapport_image`
    /// (largeur/hauteur), sur un écran de `rapport_ecran`.
    pub fn cadrer_plan(champ_horizontal: f64, rapport_image: f64, rapport_ecran: f64) -> Self {
        let demi_largeur = (champ_horizontal / 2.0).tan();
        let demi_hauteur = (demi_largeur / rapport_image).max(demi_largeur / rapport_ecran);
        Self {
            lacet: 0.0,
            tangage: 0.0,
            champ_vertical: (2.0 * demi_hauteur.atan()).clamp(CHAMP_MIN, CHAMP_MAX),
            roulis: 0.0,
        }
    }

    /// Tuiles (colonne, ligne) d'une photo équirectangulaire découpée en `colonnes` × `lignes` que la vue montre,
    /// de la plus proche du centre de l'écran à la plus lointaine. La colonne 0 commence à lacet -180° (bord gauche
    /// de la photo) et la ligne 0 touche le pôle haut.
    pub fn tuiles_visibles(&self, rapport: f64, colonnes: u32, lignes: u32) -> Vec<(u32, u32)> {
        if colonnes == 0 || lignes == 0 {
            return Vec::new();
        }
        let mut vues = HashSet::new();
        for i in 0..ECHANTILLONS {
            for j in 0..ECHANTILLONS {
                let x = MARGE_ECHANTILLONS * (2.0 * i as f64 / (ECHANTILLONS - 1) as f64 - 1.0);
                let y = MARGE_ECHANTILLONS * (2.0 * j as f64 / (ECHANTILLONS - 1) as f64 - 1.0);
                let (lacet, tangage) = self.direction(x, y, rapport);
                vues.insert(tuile_de(lacet, tangage, colonnes, lignes));
            }
        }
        // Un pôle à l'écran touche toutes les colonnes de sa ligne, que l'échantillonnage peut manquer.
        for (tangage, ligne) in [(FRAC_PI_2, 0), (-FRAC_PI_2, lignes - 1)] {
            let au_pole = self.position(0.0, tangage, rapport);
            if au_pole.is_some_and(|(x, y)| {
                x.abs() <= MARGE_ECHANTILLONS && y.abs() <= MARGE_ECHANTILLONS
            }) {
                vues.extend((0..colonnes).map(|colonne| (colonne, ligne)));
            }
        }
        let centre = vecteur(self.lacet, self.tangage);
        let mut tuiles: Vec<((u32, u32), f64)> = vues
            .into_iter()
            .map(|(colonne, ligne)| {
                let (lacet, tangage) = centre_de_tuile(colonne, ligne, colonnes, lignes);
                (
                    (colonne, ligne),
                    produit_scalaire(centre, vecteur(lacet, tangage)),
                )
            })
            .collect();
        // Cosinus décroissant = angle croissant ; l'ordre des tuiles est ensuite stable (colonne, ligne).
        tuiles.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        tuiles.into_iter().map(|(tuile, _)| tuile).collect()
    }
}

/// Tuile (colonne, ligne) qui contient une direction.
fn tuile_de(lacet: f64, tangage: f64, colonnes: u32, lignes: u32) -> (u32, u32) {
    let u = lacet / TAU + 0.5;
    let v = 0.5 - tangage / PI;
    let colonne = (u * f64::from(colonnes))
        .floor()
        .rem_euclid(f64::from(colonnes));
    let ligne = (v * f64::from(lignes))
        .floor()
        .clamp(0.0, f64::from(lignes - 1));
    (colonne as u32, ligne as u32)
}

/// Direction (lacet, tangage) du centre d'une tuile.
fn centre_de_tuile(colonne: u32, ligne: u32, colonnes: u32, lignes: u32) -> (f64, f64) {
    (
        ((f64::from(colonne) + 0.5) / f64::from(colonnes) - 0.5) * TAU,
        (0.5 - (f64::from(ligne) + 0.5) / f64::from(lignes)) * PI,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAPPORT: f64 = 1.5;
    const TOLERANCE: f64 = 1e-9;

    fn deg(valeur: f64) -> f64 {
        valeur.to_radians()
    }

    fn vue(lacet: f64, tangage: f64, champ: f64) -> Vue {
        Vue {
            lacet: deg(lacet),
            tangage: deg(tangage),
            champ_vertical: deg(champ),
            roulis: 0.0,
        }
    }

    fn proches(a: f64, b: f64) -> bool {
        (a - b).abs() < TOLERANCE
    }

    #[test]
    fn le_centre_de_l_ecran_montre_la_direction_de_la_vue() {
        let v = vue(30.0, 20.0, 60.0);
        let (lacet, tangage) = v.direction(0.0, 0.0, RAPPORT);
        assert!(proches(lacet, deg(30.0)) && proches(tangage, deg(20.0)));
    }

    #[test]
    fn les_bords_de_l_ecran_suivent_le_champ_vertical() {
        // Vue horizontale : le haut de l'écran est à la moitié du champ vertical, au-dessus de l'horizon.
        let v = vue(0.0, 0.0, 60.0);
        let (lacet, tangage) = v.direction(0.0, 1.0, RAPPORT);
        assert!(proches(lacet, 0.0) && proches(tangage, deg(30.0)));
        let (_, bas) = v.direction(0.0, -1.0, RAPPORT);
        assert!(proches(bas, deg(-30.0)));
        // Bord droit : lacet = atan(tan(30°) · rapport), à droite (positif).
        let (droite, horizon) = v.direction(1.0, 0.0, RAPPORT);
        assert!(proches(droite, (deg(30.0).tan() * RAPPORT).atan()) && droite > 0.0);
        assert!(proches(horizon, 0.0));
        let (gauche, _) = v.direction(-1.0, 0.0, RAPPORT);
        assert!(proches(gauche, -droite));
        assert!(proches(v.champ_horizontal(RAPPORT), 2.0 * droite));
    }

    #[test]
    fn aller_retour_direction_position() {
        for v in [
            vue(0.0, 0.0, 60.0),
            vue(120.0, -35.0, 40.0),
            vue(-170.0, 60.0, 100.0),
            vue(179.0, 80.0, 25.0),
            Vue {
                roulis: deg(7.0),
                ..vue(40.0, 25.0, 60.0)
            },
        ] {
            for (x, y) in [(0.0, 0.0), (0.7, -0.3), (-1.0, 1.0), (0.2, 0.95)] {
                let (lacet, tangage) = v.direction(x, y, RAPPORT);
                let (rx, ry) = v
                    .position(lacet, tangage, RAPPORT)
                    .expect("devant la caméra");
                assert!(
                    proches(rx, x) && proches(ry, y),
                    "{v:?} ({x}, {y}) -> ({rx}, {ry})"
                );
            }
        }
    }

    /// Caméra penchée : un poteau au centre de l'écran est penché dans la photo, droit dans la vue redressée, dans toutes
    /// les directions.
    #[test]
    fn la_vue_redressee_montre_les_poteaux_droits() {
        let penche = [-0.032, 1.0, 0.017];
        for lacet in [0.0, 12.0, 90.0, -147.0, 180.0] {
            let brute = vue(lacet, -8.0, 60.0);
            let droite = brute.redressee(Some(penche));
            let pied = vecteur(brute.lacet, brute.tangage);
            let x_en_haut = |v: &Vue| {
                let sommet = std::array::from_fn(|i| pied[i] + 0.2 * penche[i]);
                let (lacet, tangage) = angles(sommet);
                v.position(lacet, tangage, RAPPORT).expect("devant").0
            };
            assert!(proches(x_en_haut(&droite), 0.0), "{lacet}");
            assert!(x_en_haut(&brute).abs() > 1e-3, "{lacet}");
            assert_eq!(droite.redressee(None), brute);
        }
        // Appareil penché à gauche de la photo : à l'avant, le haut de l'écran va vers la gauche
        assert!(vue(0.0, 0.0, 60.0).redressee(Some(penche)).roulis < 0.0);
        let au_sol = vue(0.0, -90.0, 60.0).redressee(Some(penche));
        assert!(au_sol.roulis.abs() <= ROULIS_MAX);
    }

    #[test]
    fn derriere_la_camera_pas_de_position() {
        let v = vue(0.0, 0.0, 60.0);
        assert!(v.position(deg(180.0), 0.0, RAPPORT).is_none());
        assert!(v.position(deg(100.0), 0.0, RAPPORT).is_none());
        assert!(v.position(deg(80.0), 0.0, RAPPORT).is_some());
    }

    #[test]
    fn une_direction_a_droite_est_a_droite_de_l_ecran() {
        let v = vue(0.0, 0.0, 60.0);
        let (x, y) = v.position(deg(10.0), deg(5.0), RAPPORT).unwrap();
        assert!(x > 0.0 && y > 0.0);
    }

    #[test]
    fn couture_du_lacet_a_180_degres() {
        // Vue tournée vers l'arrière : les directions de part et d'autre de ±180° sont voisines à l'écran.
        let v = vue(180.0, 0.0, 60.0);
        let (lacet, _) = v.direction(0.0, 0.0, RAPPORT);
        assert!(proches(lacet.abs(), PI));
        let (x_moins, _) = v.position(deg(-170.0), 0.0, RAPPORT).unwrap();
        let (x_plus, _) = v.position(deg(170.0), 0.0, RAPPORT).unwrap();
        assert!(
            x_moins > 0.0 && x_plus < 0.0,
            "à droite de l'arrière : -170°"
        );
        assert!(proches(x_moins, -x_plus));
    }

    #[test]
    fn au_pole_le_lacet_n_a_plus_de_sens_mais_la_position_oui() {
        let v = vue(0.0, 90.0, 60.0);
        let (x, y) = v.position(deg(123.0), deg(90.0), RAPPORT).unwrap();
        assert!(proches(x, 0.0) && proches(y, 0.0));
        let (_, tangage) = v.direction(0.0, 0.0, RAPPORT);
        assert!(proches(tangage, FRAC_PI_2));
        // Au pôle, le haut de l'écran regarde vers l'arrière (lacet 180°).
        let (lacet, tangage) = v.direction(0.0, 1.0, RAPPORT);
        assert!(proches(lacet.abs(), PI) && proches(tangage, deg(60.0)));
    }

    #[test]
    fn tourner_normalise_le_lacet_et_borne_le_tangage() {
        let v = vue(170.0, 80.0, 60.0).tourner(deg(20.0), deg(30.0));
        assert!(proches(v.lacet, deg(-170.0)));
        assert!(proches(v.tangage, FRAC_PI_2));
        let v = v.tourner(deg(-340.0), deg(-300.0));
        assert!(proches(v.lacet, deg(-170.0) - deg(340.0) + TAU));
        assert!(proches(v.tangage, -FRAC_PI_2));
    }

    #[test]
    fn zoomer_borne_le_champ() {
        let v = vue(0.0, 0.0, 60.0);
        assert!(proches(v.zoomer(2.0).champ_vertical, deg(30.0)));
        assert!(proches(v.zoomer(100.0).champ_vertical, CHAMP_MIN));
        assert!(proches(v.zoomer(0.01).champ_vertical, CHAMP_MAX));
    }

    #[test]
    fn cadrer_plan_montre_toute_l_image() {
        // Image paysage 3:2 de 70° de large sur un écran 1,5 : la largeur fixe le cadrage.
        let v = Vue::cadrer_plan(deg(70.0), 1.5, 1.5);
        let (bord, _) = v.direction(1.0, 0.0, 1.5);
        assert!(proches(bord, deg(35.0)));
        // Image portrait sur un écran paysage : la hauteur fixe le cadrage (champ vertical plus grand).
        let portrait = Vue::cadrer_plan(deg(50.0), 0.75, 1.5);
        let demi_hauteur = deg(50.0 / 2.0).tan() / 0.75;
        assert!(proches(portrait.champ_vertical, 2.0 * demi_hauteur.atan()));
        // Écran très étroit : le champ vertical reste borné.
        assert!(Vue::cadrer_plan(deg(70.0), 1.5, 0.3).champ_vertical <= CHAMP_MAX);
    }

    #[test]
    fn tuiles_visibles_au_centre_sont_triees_du_centre_vers_les_bords() {
        let tuiles = vue(0.0, 0.0, 60.0).tuiles_visibles(RAPPORT, 16, 8);
        // Le centre de la photo est à la jonction des colonnes 7 et 8 et des lignes 3 et 4.
        let (colonne, ligne) = tuiles[0];
        assert!(
            [7, 8].contains(&colonne) && [3, 4].contains(&ligne),
            "{:?}",
            tuiles[0]
        );
        assert!(tuiles.iter().all(|&(c, l)| c < 16 && l < 8));
        // Champ horizontal ~ 2 · atan(tan 30° · 1,5) = 82° : 4 à 5 colonnes de 22,5°, sur 3 à 4 lignes.
        assert!((12..=36).contains(&tuiles.len()), "{} tuiles", tuiles.len());
        let distance = |(c, l): (u32, u32)| {
            let (lacet, tangage) = centre_de_tuile(c, l, 16, 8);
            (vecteur(lacet, tangage)[2]).acos()
        };
        assert!(
            tuiles
                .windows(2)
                .all(|p| distance(p[0]) <= distance(p[1]) + 1e-12)
        );
    }

    #[test]
    fn tuiles_visibles_a_la_couture_incluent_les_deux_bords_de_la_photo() {
        let tuiles = vue(180.0, 0.0, 60.0).tuiles_visibles(RAPPORT, 16, 8);
        assert!(tuiles.iter().any(|&(c, _)| c == 0));
        assert!(tuiles.iter().any(|&(c, _)| c == 15));
        assert!(
            !tuiles.iter().any(|&(c, _)| c == 8),
            "le centre de la photo est derrière"
        );
    }

    #[test]
    fn tuiles_visibles_au_pole_incluent_toute_la_ligne_du_haut() {
        let tuiles = vue(0.0, 90.0, 60.0).tuiles_visibles(RAPPORT, 16, 8);
        for colonne in 0..16 {
            assert!(
                tuiles.contains(&(colonne, 0)),
                "colonne {colonne} manquante"
            );
        }
        let bas = vue(0.0, -90.0, 60.0).tuiles_visibles(RAPPORT, 16, 8);
        for colonne in 0..16 {
            assert!(
                bas.contains(&(colonne, 7)),
                "colonne {colonne} manquante en bas"
            );
        }
    }

    #[test]
    fn tuiles_visibles_sans_grille() {
        assert!(
            vue(0.0, 0.0, 60.0)
                .tuiles_visibles(RAPPORT, 0, 4)
                .is_empty()
        );
    }

    #[test]
    fn azimut_nord_est_sud_ouest() {
        let origine = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let vers = |lon, lat| azimut(origine, LonLat { lon, lat });
        assert!(proches(vers(5.0, 47.001), 0.0));
        assert!((vers(5.001, 47.0) - FRAC_PI_2).abs() < 1e-3);
        assert!(proches(vers(5.0, 46.999).abs(), PI));
        assert!((vers(4.999, 47.0) + FRAC_PI_2).abs() < 1e-3);
    }

    #[test]
    fn normaliser_angle_donne_un_angle_dans_l_intervalle() {
        assert!(proches(normaliser_angle(3.0 * PI), PI));
        assert!(proches(normaliser_angle(-PI), PI));
        assert!(proches(normaliser_angle(TAU + 0.5), 0.5));
        assert!(proches(normaliser_angle(-0.5), -0.5));
    }

    #[test]
    fn segment_traversant_le_plan_proche_est_decoupe() {
        let v = vue(0.0, 0.0, 60.0);
        // Un bout devant à droite (+30°), un bout derrière à droite (+150°)
        let seg = v.segment(
            (30.0_f64.to_radians(), 0.0),
            (150.0_f64.to_radians(), 0.0),
            RAPPORT,
        );
        assert!(seg.is_some());
        let ((ax, ay), (bx, by)) = seg.unwrap();
        assert!(ax > 0.0 && ay.abs() < 1e-9);
        assert!(bx > ax && by.abs() < 1e-9);
        // Les deux bouts derrière : rien
        assert!(
            v.segment(
                (150.0_f64.to_radians(), 0.0),
                (-150.0_f64.to_radians(), 0.0),
                RAPPORT
            )
            .is_none()
        );
    }
}
