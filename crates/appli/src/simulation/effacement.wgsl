// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Effacement d'une ancienne ligne (`coeur::simulation::effacement`) : la bande est remplacée par l'enrobé vu à un décalage
// voisin, lu à l'écran s'il y est, sinon dans le panorama, et corrigé en couleur. `panorama.wgsl`, `photo.wgsl` et
// `couche.wgsl` sont concaténés avant ce fichier.

// Largeur (m) du bord fondu au-delà de la demi-largeur.
const FONDU: f32 = 0.06;

struct Efface {
    @builtin(position) position: vec4<f32>,
    // en travers depuis l'axe effacé (m), demi-largeur (m)
    @location(0) travers: vec2<f32>,
    @location(1) correction: vec3<f32>,
    @location(2) opacite: f32,
    // de la caméra au point couvert et au point copié, dans le repère de la photo
    @location(3) direction: vec3<f32>,
    @location(4) source: vec3<f32>,
}

@vertex
fn vs_effacement(
    @location(0) direction: vec3<f32>,
    @location(1) source: vec3<f32>,
    @location(2) travers: vec2<f32>,
    @location(3) correction: vec3<f32>,
    @location(4) opacite: f32,
) -> Efface {
    return Efface(a_l_ecran(direction), travers, correction, opacite, direction, source);
}

// Sous le seul véhicule masqué : au-dessus de son contour, une pièce rebouchée a déjà effacé la ligne.
@fragment
fn fs_effacement_sous(entree: Efface) -> @location(0) vec4<f32> {
    let couleur = fs_commun(entree);
    let masque = coupe.vehicule.x > 0.5 && coupe.vehicule.y < 0.5;
    let sous = (1.0 - au_dessus_du_vehicule(entree.direction)) * select(0.0, 1.0, masque);
    return vec4<f32>(couleur.rgb, couleur.a * sous);
}

@fragment
fn fs_effacement(entree: Efface) -> @location(0) vec4<f32> {
    return fs_commun(entree);
}

fn fs_commun(entree: Efface) -> vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let pixel = fwidth(entree.travers.x);
    let place = place_equirectangulaire(entree.source);
    let dx = dpdx(place);
    let dy = dpdy(place);
    let demi = entree.travers.y;
    let bord = 1.0 - smoothstep(demi, demi + max(FONDU, pixel), abs(entree.travers.x));
    let alpha = entree.opacite * bord * part_hors_du_vehicule(entree.direction);
    if alpha < 0.002 {
        discard;
    }
    let ecran = sur_l_ecran(entree.source);
    // Hors de l'écran, le panorama montre le véhicule même quand il est masqué
    if au_dessus_du_vehicule(entree.source) < 0.5 && (coupe.vehicule.y > 0.5 || ecran.z <= 0.0) {
        discard;
    }
    let copie = photo_vue(ecran, place, dx, dy);
    let gain = u.reglage.x * u.reglage.y;
    return vec4<f32>(saturate(copie + entree.correction * gain), alpha);
}
