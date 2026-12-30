// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Tampon (`coeur::simulation::tampon`) : un objet de la photo est recouvert par la même photo prise à côté, lue à l'écran
// si elle y est, sinon dans le panorama, et corrigée en couleur. `panorama.wgsl`, `photo.wgsl` et `couche.wgsl` sont
// concaténés avant ce fichier.

struct Tampon {
    @builtin(position) position: vec4<f32>,
    @location(0) correction: vec3<f32>,
    @location(1) opacite: f32,
    // de la caméra au point couvert et au point copié, dans le repère de la photo
    @location(2) direction: vec3<f32>,
    @location(3) source: vec3<f32>,
}

@vertex
fn vs_tampon(
    @location(0) direction: vec3<f32>,
    @location(1) source: vec3<f32>,
    @location(2) correction: vec3<f32>,
    @location(3) opacite: f32,
) -> Tampon {
    return Tampon(a_l_ecran(direction), correction, opacite, direction, source);
}

@fragment
fn fs_tampon(entree: Tampon) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let place = place_equirectangulaire(entree.source);
    let dx = dpdx(place);
    let dy = dpdy(place);
    let alpha = entree.opacite * part_hors_du_vehicule(entree.direction);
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
