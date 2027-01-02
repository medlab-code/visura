// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Une photo posée au-dessus du sol : ce qu'elle voit dans une direction, ce que son véhicule cache, et ce qu'elle vaut
// comme voisine de « Véhicule masqué » (`choisir_source` de `coeur::dessus::source`). Concaténé après `panorama.wgsl` et avant
// `dessus.wgsl` (vue du dessus), qui déclare l'uniforme `d` dont le tableau `photos` porte les photos ; `k` est le rang de la
// photo dans ce tableau.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

const AUCUN: f32 = 0.0;
const RELEVE: f32 = 1.0;
const ELLIPSE: f32 = 2.0;
// Degrés au-delà desquels un pixel ne touche plus le bord du véhicule, même là où le contour monte raide (rétroviseurs).
const MARGE_DU_BORD: f32 = 10.0;
// Degrés dont une voisine peut mordre sur le contour relevé de son véhicule (`DEBORD_D_UNE_VOISINE` de
// `coeur::dessus::source`), et valeur au-delà pour l'ellipse, qui n'a pas de marge.
const DEBORD_PERMIS: f32 = 2.0;
const DEBORD_INTERDIT: f32 = 90.0;
const VOISINE_MIN: f32 = 0.01;
const VOISINE_ETENDUE: f32 = 0.49;

// Même contenu que `PhotoAuSol` de `photo_au_sol.rs`.
struct PhotoAuSol {
    // matrice 3 × 3, une ligne par vecteur : direction vraie (est, nord, haut) vers le repère de la photo
    // (`Projection::matrice_f32`)
    ligne0: vec4<f32>,
    ligne1: vec4<f32>,
    ligne2: vec4<f32>,
    // caméra de la photo dans le repère des sommets : est, nord (m depuis la photo affichée), hauteur au-dessus de
    // l'altitude de référence des sommets (m)
    camera: vec4<f32>,
    // rôle (0 : photo affichée, 1 : voisine), genre du contour (AUCUN, RELEVE, ELLIPSE), colonnes du contour relevé,
    // facteur de l'erreur d'une voisine dans l'ellipse de son véhicule
    photo: vec4<f32>,
    // erreur attendue d'une voisine à la distance d : a × d² + b (`PhotoDessus::coefficients_de_l_erreur`), puis portée
    // d'une voisine (m, depuis sa caméra)
    erreur: vec4<f32>,
    // ellipse du véhicule : demi-longueur, demi-largeur (m), sinus et cosinus du cap de la photo
    ellipse: vec4<f32>,
    // élévations du contour relevé (degrés), 4 par vecteur
    contour: array<vec4<f32>, 32>,
}

// Direction `rayon` (est, nord, haut) depuis la caméra, dans le repère de la photo.
fn dans_la_photo(k: i32, rayon: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(d.photos[k].ligne0.xyz, rayon),
        dot(d.photos[k].ligne1.xyz, rayon),
        dot(d.photos[k].ligne2.xyz, rayon),
    );
}

// Couleur du panorama pour le rayon `rayon` (est, nord, haut) depuis la caméra.
fn couleur_du_rayon(k: i32, rayon: vec3<f32>) -> vec3<f32> {
    return couleur_equirectangulaire(dans_la_photo(k, rayon)).rgb;
}

// Élévation du contour relevé (degrés) à la colonne fractionnaire `x` : interpolation linéaire, la dernière colonne se
// raccorde à la première (`limite` de `coeur::dessus::contour`).
fn limite_du_releve(k: i32, x: f32) -> f32 {
    let colonnes = i32(d.photos[k].photo.z);
    let colonne = floor(x);
    let premiere = i32(colonne) % colonnes;
    let suivante = (premiere + 1) % colonnes;
    let bas = d.photos[k].contour[premiere / 4][premiere % 4];
    let haut = d.photos[k].contour[suivante / 4][suivante % 4];
    return mix(bas, haut, x - colonne);
}

// Le point est dans l'ellipse au sol du véhicule (`dans_ellipse` de `coeur::dessus::contour`) ; `depuis_la_camera` en
// est, nord (m).
fn dans_l_ellipse(k: i32, depuis_la_camera: vec2<f32>) -> bool {
    let le_long = depuis_la_camera.x * d.photos[k].ellipse.z + depuis_la_camera.y * d.photos[k].ellipse.w;
    let en_travers = depuis_la_camera.x * d.photos[k].ellipse.w - depuis_la_camera.y * d.photos[k].ellipse.z;
    let a = le_long / d.photos[k].ellipse.x;
    let b = en_travers / d.photos[k].ellipse.y;
    return a * a + b * b < 1.0;
}

// Degrés entre le rayon et le bord du véhicule relevé : négatifs sur le véhicule.
fn marge_du_releve(k: i32, rayon: vec3<f32>) -> f32 {
    let v = dans_la_photo(k, rayon);
    let u = select(atan2(v.x, v.z), 0.0, dot(v.xz, v.xz) == 0.0) / TAU + 0.5;
    let elevation = degrees(atan2(v.y, length(v.xz)));
    return elevation - limite_du_releve(k, fract(u) * d.photos[k].photo.z);
}

// Le véhicule de la photo cache le point vu dans la direction `rayon` (`Contour::cache_avec`).
fn cache_par_le_vehicule(k: i32, rayon: vec3<f32>) -> bool {
    if d.photos[k].photo.y == ELLIPSE {
        return dans_l_ellipse(k, rayon.xy);
    }
    return marge_du_releve(k, rayon) < 0.0;
}

// Degrés dont la direction `rayon` mord sur le véhicule de la voisine, 0 si elle voit le sol.
fn debord(k: i32, rayon: vec3<f32>) -> f32 {
    if d.photos[k].photo.y == ELLIPSE {
        return select(0.0, DEBORD_INTERDIT, dans_l_ellipse(k, rayon.xy));
    }
    return max(-marge_du_releve(k, rayon), 0.0);
}

// Le véhicule peut cacher une partie du pixel (un à deux centimètres de sol) dont le centre est dans la direction `rayon` : le
// contour n'est à examiner point par point que là.
fn pres_du_vehicule(k: i32, rayon: vec3<f32>) -> bool {
    return d.photos[k].photo.y == ELLIPSE || marge_du_releve(k, rayon) < MARGE_DU_BORD;
}

// Profondeur d'une voisine : croît avec l'erreur attendue, triplée dans l'ellipse de son véhicule (`erreur_au_point`).
fn profondeur_de_la_voisine(k: i32, rayon: vec3<f32>) -> f32 {
    let distance_carree = dot(rayon.xy, rayon.xy);
    var erreur = d.photos[k].erreur.x * distance_carree + d.photos[k].erreur.y;
    if dans_l_ellipse(k, rayon.xy) {
        erreur *= d.photos[k].photo.w;
    }
    return VOISINE_MIN + VOISINE_ETENDUE * erreur / (erreur + 1.0);
}

// Une voisine ne sert pas au point : son véhicule le cache ou il est au-delà de sa portée.
fn voisine_inutilisable(k: i32, depuis_la_camera: vec3<f32>) -> bool {
    return cache_par_le_vehicule(k, depuis_la_camera) || trop_loin(k, depuis_la_camera);
}

// Le point est au-delà de la portée d'une voisine.
fn trop_loin(k: i32, depuis_la_camera: vec3<f32>) -> bool {
    return length(depuis_la_camera.xy) > d.photos[k].erreur.z;
}
