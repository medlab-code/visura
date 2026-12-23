// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Une photo posée au-dessus du sol, telle que la lit `photo_au_sol.wgsl` : pour la vue du dessus (`rendu_dessus`). Aucun
//! calcul ici : la matrice, la caméra, le contour et les coefficients de l'erreur viennent de `coeur::dessus`.

use bytemuck::{Pod, Zeroable};
use coeur::dessus::contour::{COLONNES, Contour, ELLIPSE_DEMI_LARGE, ELLIPSE_DEMI_LONG};
use coeur::dessus::source::{
    DEBORD_D_UNE_VOISINE, FACTEUR_OMBRE, PORTEE_VOISINE, PhotoDessus, Photos,
};

/// Valeurs du genre du contour de `photo_au_sol.wgsl` (AUCUN, RELEVE, ELLIPSE).
const GENRE_AUCUN: f32 = 0.0;
const GENRE_RELEVE: f32 = 1.0;
const GENRE_ELLIPSE: f32 = 2.0;

/// Même contenu que `PhotoAuSol` de `photo_au_sol.wgsl`, où chaque champ est décrit.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct PhotoAuSol {
    matrice: [[f32; 4]; 3],
    camera: [f32; 4],
    photo: [f32; 4],
    erreur: [f32; 4],
    ellipse: [f32; 4],
    contour: [[f32; 4]; COLONNES / 4],
}

// Parité avec `DEBORD_PERMIS` de `photo_au_sol.wgsl`.
const _: () = assert!(DEBORD_D_UNE_VOISINE == 2.0);

// Le tableau du contour est lu par 4 dans le shader : `array<vec4<f32>, 32>`.
const _: () = assert!(COLONNES == 4 * 32);

impl PhotoAuSol {
    /// Une photo de `photos` : sa matrice, sa caméra, son contour et ses coefficients de l'erreur. `voisine` : photo à
    /// départager par l'erreur plutôt que photo affichée ; `masque` : le contour sert (sinon le shader l'ignore).
    pub fn nouvelle(photos: &Photos, photo: &PhotoDessus, voisine: bool, masque: bool) -> Self {
        let (sin_cap, cos_cap) = photo.pose.cap.to_radians().sin_cos();
        let [est, nord, haut] = photos.camera_dans_les_sommets(photo).map(|v| v as f32);
        let (coefficient, ordonnee) = photo.coefficients_de_l_erreur();
        let (genre, contour) = match (masque, photo.contour) {
            (false, _) => (GENRE_AUCUN, [0.0; COLONNES]),
            (true, Contour::Ellipse) => (GENRE_ELLIPSE, [0.0; COLONNES]),
            (true, releve @ Contour::Releve(_)) => (
                GENRE_RELEVE,
                releve.pour_le_shader().unwrap_or([0.0; COLONNES]),
            ),
        };
        Self {
            matrice: photo.projection().matrice_f32(),
            camera: [est, nord, haut, 0.0],
            photo: [
                f32::from(u8::from(voisine)),
                genre,
                COLONNES as f32,
                FACTEUR_OMBRE as f32,
            ],
            erreur: [
                coefficient as f32,
                ordonnee as f32,
                PORTEE_VOISINE as f32,
                0.0,
            ],
            ellipse: [
                ELLIPSE_DEMI_LONG as f32,
                ELLIPSE_DEMI_LARGE as f32,
                sin_cap as f32,
                cos_cap as f32,
            ],
            contour: bytemuck::cast(contour),
        }
    }
}
