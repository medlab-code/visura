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

@fragment
fn fs_effacement(entree: Efface) -> @location(0) vec4<f32> {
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
    let vue = a_l_ecran(entree.source);
    var a_l_image = false;
    var normalisee = vec2<f32>(0.0);
    if vue.w > 0.0 {
        normalisee = vue.xy / vue.w;
        a_l_image = max(abs(normalisee.x), abs(normalisee.y)) <= 1.0;
    }
    // Hors de l'écran, le panorama montre le véhicule même quand il est masqué
    if au_dessus_du_vehicule(entree.source) < 0.5 && (coupe.vehicule.y > 0.5 || !a_l_image) {
        discard;
    }
    var copie: vec3<f32>;
    if a_l_image {
        let taille = vec2<f32>(textureDimensions(couche));
        copie = couche_en((normalisee * vec2<f32>(0.5, -0.5) + 0.5) * taille);
    } else {
        copie = regler(couleur_du_pixel(place, dx, dy).rgb);
    }
    let gain = u.reglage.x * u.reglage.y;
    return vec4<f32>(saturate(copie + entree.correction * gain), alpha);
}
