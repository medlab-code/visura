// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panorama en niveaux de gris d'une photo : l'image de base (SD, entière) et, en option, des tuiles haute définition.
//!
//! L'appelant fournit les pixels (RGBA) : le cœur ne lit aucun fichier. La lecture est bilinéaire, boucle en largeur et
//! s'arrête en hauteur (pas de pôle : le sol est loin des bords haut et bas). Une tuile HD présente fournit ses pixels ;
//! sinon c'est l'image de base, lue à la place du pixel HD manquant, si bien qu'une lecture à cheval sur une tuile
//! présente et une tuile absente reste continue.
//!
//! Niveau de gris : luminance ITU-R 601 (`0,299 R + 0,587 V + 0,114 B`), celle de `Image.convert("L")` de PIL, que lit
//! le banc de l'étude D4 (18/12/2026).

/// Image en niveaux de gris, rangée par lignes de haut en bas.
#[derive(Clone, Debug, PartialEq)]
struct Image {
    largeur: usize,
    hauteur: usize,
    gris: Vec<f32>,
}

impl Image {
    /// Image d'une zone RGBA de `largeur` × `hauteur` pixels, ou `None` si le nombre d'octets ne convient pas.
    fn depuis_rgba(largeur: usize, hauteur: usize, rgba: &[u8]) -> Option<Self> {
        if largeur == 0 || hauteur == 0 || rgba.len() != largeur * hauteur * 4 {
            return None;
        }
        let gris = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
            .collect();
        Some(Self {
            largeur,
            hauteur,
            gris,
        })
    }

    fn pixel(&self, colonne: usize, ligne: usize) -> f32 {
        self.gris[ligne * self.largeur + colonne]
    }

    /// Valeur bilinéaire au point (`u`, `v`) en pixels (le centre du pixel (0, 0) est en (0, 0)) : boucle en largeur,
    /// bornée en hauteur.
    fn bilineaire(&self, u: f64, v: f64) -> f32 {
        interpoler(u, v, self.largeur, |colonne, ligne| {
            self.pixel(colonne, ligne.clamp(0, self.hauteur as isize - 1) as usize)
        })
    }
}

/// Interpolation bilinéaire en (`u`, `v`) pixels sur une image de `largeur` colonnes (qui boucle) ; `pixel(colonne,
/// ligne)` donne un pixel, la ligne pouvant sortir de l'image.
fn interpoler(u: f64, v: f64, largeur: usize, pixel: impl Fn(usize, isize) -> f32) -> f32 {
    let (u0, v0) = (u.floor(), v.floor());
    let (tx, ty) = ((u - u0) as f32, (v - v0) as f32);
    let colonne = |decalage: f64| (u0 + decalage).rem_euclid(largeur as f64) as usize;
    let (a, b) = (colonne(0.0), colonne(1.0));
    let ligne = v0 as isize;
    let haut = pixel(a, ligne) * (1.0 - tx) + pixel(b, ligne) * tx;
    let bas = pixel(a, ligne + 1) * (1.0 - tx) + pixel(b, ligne + 1) * tx;
    haut * (1.0 - ty) + bas * ty
}

/// Tuiles haute définition d'un panorama : grille de `colonnes` × `lignes` tuiles de `largeur_tuile` × `hauteur_tuile`
/// pixels, dont certaines seulement sont présentes.
#[derive(Clone, Debug, PartialEq)]
struct TuilesHd {
    colonnes: usize,
    lignes: usize,
    largeur_tuile: usize,
    hauteur_tuile: usize,
    tuiles: Vec<Option<Image>>,
}

impl TuilesHd {
    fn largeur(&self) -> usize {
        self.colonnes * self.largeur_tuile
    }

    fn hauteur(&self) -> usize {
        self.lignes * self.hauteur_tuile
    }
}

/// Panorama en niveaux de gris : image de base et tuiles HD facultatives.
#[derive(Clone, Debug, PartialEq)]
pub struct Panorama {
    base: Image,
    hd: Option<TuilesHd>,
}

impl Panorama {
    /// Panorama de l'image de base `largeur` × `hauteur` pixels, d'octets RGBA `rgba` ; `None` si leur nombre ne convient
    /// pas.
    pub fn depuis_rgba(largeur: usize, hauteur: usize, rgba: &[u8]) -> Option<Self> {
        Some(Self {
            base: Image::depuis_rgba(largeur, hauteur, rgba)?,
            hd: None,
        })
    }

    /// Prépare l'accueil de tuiles HD : grille de `colonnes` × `lignes` tuiles de `largeur_tuile` × `hauteur_tuile`
    /// pixels, toutes absentes. `None` si une dimension est nulle.
    pub fn avec_grille_hd(
        mut self,
        colonnes: usize,
        lignes: usize,
        largeur_tuile: usize,
        hauteur_tuile: usize,
    ) -> Option<Self> {
        if [colonnes, lignes, largeur_tuile, hauteur_tuile].contains(&0) {
            return None;
        }
        self.hd = Some(TuilesHd {
            colonnes,
            lignes,
            largeur_tuile,
            hauteur_tuile,
            tuiles: vec![None; colonnes * lignes],
        });
        Some(self)
    }

    /// Range la tuile (`colonne`, `ligne`), d'octets RGBA `rgba`. Faux si la grille HD manque, si la tuile est hors de la
    /// grille ou si les octets ne sont pas ceux d'une tuile.
    pub fn ajouter_tuile(&mut self, colonne: usize, ligne: usize, rgba: &[u8]) -> bool {
        let Some(hd) = &mut self.hd else {
            return false;
        };
        if colonne >= hd.colonnes || ligne >= hd.lignes {
            return false;
        }
        let Some(image) = Image::depuis_rgba(hd.largeur_tuile, hd.hauteur_tuile, rgba) else {
            return false;
        };
        hd.tuiles[ligne * hd.colonnes + colonne] = Some(image);
        true
    }

    /// Niveau de gris au pixel normalisé (`x`, `y`) dans [0, 1] (x vers la droite depuis la gauche du panorama, y vers le
    /// bas depuis le haut), ou `None` si la lecture sort de l'image en hauteur.
    pub fn lire(&self, x: f64, y: f64) -> Option<f32> {
        let (largeur, hauteur) = match &self.hd {
            Some(hd) => (hd.largeur(), hd.hauteur()),
            None => (self.base.largeur, self.base.hauteur),
        };
        let (u, v) = (x * largeur as f64 - 0.5, y * hauteur as f64 - 0.5);
        let ligne = v.floor();
        if !(0.0..=(hauteur as f64 - 2.0)).contains(&ligne) {
            return None;
        }
        Some(match &self.hd {
            Some(hd) => interpoler(u, v, largeur, |colonne, ligne| {
                self.pixel_hd(hd, colonne, ligne as usize)
            }),
            None => self.base.bilineaire(u, v),
        })
    }

    /// Pixel HD (`colonne`, `ligne`) : celui de sa tuile si elle est présente, sinon l'image de base à sa place.
    fn pixel_hd(&self, hd: &TuilesHd, colonne: usize, ligne: usize) -> f32 {
        let tuile =
            &hd.tuiles[(ligne / hd.hauteur_tuile) * hd.colonnes + colonne / hd.largeur_tuile];
        match tuile {
            Some(image) => image.pixel(colonne % hd.largeur_tuile, ligne % hd.hauteur_tuile),
            None => {
                let u =
                    (colonne as f64 + 0.5) / hd.largeur() as f64 * self.base.largeur as f64 - 0.5;
                let v = (ligne as f64 + 0.5) / hd.hauteur() as f64 * self.base.hauteur as f64 - 0.5;
                self.base.bilineaire(u, v)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RGBA gris d'une image dont le pixel (colonne, ligne) vaut `f(colonne, ligne)`.
    fn rgba(largeur: usize, hauteur: usize, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        (0..largeur * hauteur)
            .flat_map(|k| {
                let v = f(k % largeur, k / largeur);
                [v, v, v, 255]
            })
            .collect()
    }

    #[test]
    fn le_gris_suit_la_luminance_601() {
        let panorama = Panorama::depuis_rgba(2, 2, &[255, 0, 0, 255].repeat(4)).unwrap();
        assert!((panorama.base.pixel(1, 1) - 76.245).abs() < 1e-3);
        let panorama = Panorama::depuis_rgba(2, 2, &[0, 255, 0, 255].repeat(4)).unwrap();
        assert!((panorama.base.pixel(0, 0) - 149.685).abs() < 1e-3);
    }

    #[test]
    fn un_nombre_d_octets_faux_est_refuse() {
        assert!(Panorama::depuis_rgba(2, 2, &[0; 15]).is_none());
        assert!(Panorama::depuis_rgba(0, 2, &[]).is_none());
    }

    #[test]
    fn la_lecture_est_bilineaire_et_boucle_en_largeur() {
        // 4 × 3 : la valeur vaut 40 fois la colonne
        let panorama = Panorama::depuis_rgba(4, 3, &rgba(4, 3, |c, _| 40 * c as u8)).unwrap();
        // Centre du pixel (1, 1) : x = 1,5 / 4, y = 1,5 / 3
        assert!((panorama.lire(1.5 / 4.0, 1.5 / 3.0).unwrap() - 40.0).abs() < 1e-4);
        // Entre les colonnes 1 et 2
        assert!((panorama.lire(2.0 / 4.0, 0.5).unwrap() - 60.0).abs() < 1e-4);
        // Entre la dernière colonne (120) et la première (0), par le bouclage : 60
        assert!((panorama.lire(0.0, 0.5).unwrap() - 60.0).abs() < 1e-4);
        assert!((panorama.lire(1.0, 0.5).unwrap() - 60.0).abs() < 1e-4);
    }

    #[test]
    fn la_lecture_sort_de_l_image_en_hauteur() {
        let panorama = Panorama::depuis_rgba(4, 4, &rgba(4, 4, |_, _| 9)).unwrap();
        assert!(panorama.lire(0.5, 0.05).is_none());
        assert!(panorama.lire(0.5, 0.95).is_none());
        assert!(panorama.lire(0.5, 0.5).is_some());
    }

    /// Base 4 × 2 de gris 100 ; grille HD de 2 × 2 tuiles de 4 × 2 pixels (HD de 8 × 4).
    fn avec_une_tuile() -> Panorama {
        let mut panorama = Panorama::depuis_rgba(4, 2, &rgba(4, 2, |_, _| 100))
            .unwrap()
            .avec_grille_hd(2, 2, 4, 2)
            .unwrap();
        assert!(panorama.ajouter_tuile(1, 1, &rgba(4, 2, |_, _| 200)));
        panorama
    }

    #[test]
    fn la_tuile_presente_donne_ses_pixels_et_l_absente_la_base() {
        let panorama = avec_une_tuile();
        // Centre du pixel HD (5, 2) : tuile (1, 1) ; lecture exacte
        assert!((panorama.lire(5.5 / 8.0, 2.5 / 4.0).unwrap() - 200.0).abs() < 1e-3);
        // Centre du pixel HD (1, 1) : tuile (0, 0), absente : base
        assert!((panorama.lire(1.5 / 8.0, 1.5 / 4.0).unwrap() - 100.0).abs() < 1e-3);
    }

    #[test]
    fn a_cheval_sur_une_tuile_absente_la_lecture_est_continue() {
        let panorama = avec_une_tuile();
        // Entre les pixels HD 3 (tuile (0, 1), absente : 100) et 4 (tuile (1, 1), présente : 200), ligne 2
        let milieu = panorama.lire(4.0 / 8.0, 2.5 / 4.0).unwrap();
        assert!((milieu - 150.0).abs() < 1e-3, "{milieu}");
        // Un quart de pixel plus près de la tuile présente : 175
        let plus_pres = panorama.lire(4.25 / 8.0, 2.5 / 4.0).unwrap();
        assert!((plus_pres - 175.0).abs() < 1e-3, "{plus_pres}");
    }

    #[test]
    fn les_tuiles_mal_placees_ou_mal_taillees_sont_refusees() {
        let mut panorama = avec_une_tuile();
        assert!(!panorama.ajouter_tuile(2, 0, &rgba(4, 2, |_, _| 1)));
        assert!(!panorama.ajouter_tuile(0, 0, &rgba(3, 2, |_, _| 1)));
        let mut sans_grille = Panorama::depuis_rgba(4, 2, &rgba(4, 2, |_, _| 1)).unwrap();
        assert!(!sans_grille.ajouter_tuile(0, 0, &rgba(4, 2, |_, _| 1)));
        assert!(
            Panorama::depuis_rgba(4, 2, &rgba(4, 2, |_, _| 1))
                .unwrap()
                .avec_grille_hd(0, 1, 1, 1)
                .is_none()
        );
    }
}
