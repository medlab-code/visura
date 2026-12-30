// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Pièces rebouchées (`coeur::simulation::rebouchage`) : la partie du panorama autour d'un objet ôté ou d'une ligne
// effacée, remplie d'après ses alentours, posée sur la photo et réglée comme elle, coupée au contour du véhicule quand il est masqué.
// `panorama.wgsl`, `photo.wgsl` et `couche.wgsl` sont concaténés avant ce fichier.

@group(3) @binding(0) var image_de_la_piece: texture_2d<f32>;
@group(3) @binding(1) var lecteur_de_la_piece: sampler;
// Place du bord gauche et du haut, largeur et hauteur, en parts du panorama.
@group(3) @binding(2) var<uniform> cadre_de_la_piece: vec4<f32>;

struct Piece {
    @builtin(position) position: vec4<f32>,
    // de la caméra au point couvert, dans le repère de la photo
    @location(0) direction: vec3<f32>,
}

@vertex
fn vs_piece(@location(0) direction: vec3<f32>) -> Piece {
    return Piece(a_l_ecran(direction), direction);
}

@fragment
fn fs_piece(entree: Piece) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let place = place_equirectangulaire(entree.direction);
    let taille = cadre_de_la_piece.zw;
    // La photo se lit à sa pleine définition : les réductions de la pièce ne servent qu'au-delà de deux pixels pour
    // un, sans quoi elle paraît plus floue que l'enrobé d'à côté.
    let dx = 0.5 * sans_la_couture(dpdx(place)) / taille;
    let dy = 0.5 * sans_la_couture(dpdy(place)) / taille;
    let milieu = place.x - cadre_de_la_piece.x - 0.5 * taille.x;
    let dans = vec2<f32>(
        (milieu - round(milieu)) / taille.x + 0.5,
        (place.y - cadre_de_la_piece.y) / taille.y,
    );
    let couleur = textureSampleGrad(image_de_la_piece, lecteur_de_la_piece, dans, dx, dy);
    // Véhicule visible, le trou le respecte déjà ; masqué, la pièce s'arrête à son contour.
    var hors = au_dessus_du_vehicule(entree.direction);
    if coupe.vehicule.y > 0.5 {
        hors = 1.0;
    }
    var alpha = couleur.a * hors;
    if any(dans < vec2<f32>(0.0)) || any(dans > vec2<f32>(1.0)) {
        alpha = 0.0;
    }
    if alpha < 0.002 {
        discard;
    }
    return vec4<f32>(regler(couleur.rgb), alpha);
}
