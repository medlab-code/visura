// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Vue du dessus : le sol autour de la caméra, vu d'en haut, d'après le panorama de la photo. Le maillage du terrain
// est dessiné dans le cadre de l'image (le long de l'axe de la route, en travers) ; chaque pixel en lit la couleur dans
// le panorama (`panorama.wgsl`, groupe 0, concaténé avant ce fichier), comme `fragment` de `src/dessus-webgl.js` du site.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

struct Dessus {
    // matrice 3 × 3, une ligne par vecteur : direction vraie (est, nord, haut) vers le repère de la photo
    // (`Projection::matrice_f32`)
    ligne0: vec4<f32>,
    ligne1: vec4<f32>,
    ligne2: vec4<f32>,
    // sinus et cosinus du cap de l'axe de la route, demi-longueur et demi-largeur du cadre (m)
    cadre: vec4<f32>,
    // hauteur de la caméra au-dessus de l'altitude de référence des sommets (m), portée de la vue (m), distance à partir
    // de laquelle l'image est grisée (m), échantillons par côté de pixel
    camera: vec4<f32>,
}

@group(1) @binding(0) var<uniform> d: Dessus;

struct Sortie {
    @builtin(position) position: vec4<f32>,
    // sommet : est, nord (m depuis la caméra) et altitude moins la référence (m)
    @location(0) monde: vec3<f32>,
}

// Le sommet va à sa place dans le cadre : le haut de l'image est le sens de l'axe, sa droite est la droite de l'axe.
@vertex
fn vs_main(@location(0) sommet: vec3<f32>) -> Sortie {
    let le_long = sommet.x * d.cadre.x + sommet.y * d.cadre.y;
    let en_travers = sommet.x * d.cadre.y - sommet.y * d.cadre.x;
    let position = vec4<f32>(en_travers / d.cadre.w, le_long / d.cadre.z, 0.0, 1.0);
    return Sortie(position, sommet);
}

// Couleur du panorama pour le rayon `rayon` (est, nord, haut) depuis la caméra.
fn couleur_du_rayon(rayon: vec3<f32>) -> vec3<f32> {
    let dans_la_photo = vec3<f32>(dot(d.ligne0.xyz, rayon), dot(d.ligne1.xyz, rayon), dot(d.ligne2.xyz, rayon));
    return couleur_equirectangulaire(dans_la_photo).rgb;
}

// Au-delà de `camera.y` : rien. Entre `camera.z` et `camera.y` : grisé et à demi transparent. Les couleurs sont celles
// de l'écran (cible sans conversion sRGB), prémultipliées par l'opacité comme egui l'attend d'une texture native.
@fragment
fn fs_main(entree: Sortie) -> @location(0) vec4<f32> {
    // Dérivées avant tout rejet : elles demandent un flot de contrôle uniforme.
    let par_pixel_x = dpdx(entree.monde);
    let par_pixel_y = dpdy(entree.monde);
    let distance = length(entree.monde.xy);
    if distance > d.camera.y {
        discard;
    }
    // Suréchantillonnage n × n : les textures de la photo n'ont pas de mipmaps.
    let n = i32(d.camera.w);
    var somme = vec3<f32>(0.0);
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let decalage = (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
            let point = entree.monde + par_pixel_x * decalage.x + par_pixel_y * decalage.y;
            somme += couleur_du_rayon(point - vec3<f32>(0.0, 0.0, d.camera.x));
        }
    }
    let couleur = somme / f32(n * n);
    let eloigne = smoothstep(d.camera.z, d.camera.y, distance);
    let gris = dot(couleur, vec3<f32>(0.30, 0.59, 0.11));
    let opacite = 1.0 - 0.5 * eloigne;
    return vec4<f32>(mix(couleur, vec3<f32>(gris), eloigne) * opacite, opacite);
}
