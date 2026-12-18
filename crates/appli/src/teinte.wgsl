// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Teinte des voisines (« Véhicule masqué », `teinte.rs`) : passes plein cadre sur la grille basse. Le flou gaussien est
// séparable (une passe par axe) ; l'écart de teinte de chaque voisine à la photo affichée se mesure sur les couleurs
// floutées et normalisées par la présence. Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

// Seuil de présence floutée (0 à 1) au-dessus duquel une photo compte en un point : `mask[q] > 0.05`, `renderBlended`
// de `src/dessus-webgl.js`.
const PRESENCE_MIN: f32 = 0.05;

struct Flou {
    // sens du flou en texels : (1, 0) ou (0, 1)
    direction: vec2<f32>,
    // écart-type et rayon du noyau (3 écarts-types), en texels de cet axe
    sigma: f32,
    rayon: f32,
}

@group(0) @binding(0) var<uniform> flou: Flou;
@group(0) @binding(1) var entree: texture_2d<f32>;
@group(0) @binding(2) var affichee: texture_2d<f32>;
@group(0) @binding(3) var voisine: texture_2d<f32>;

// Un triangle qui couvre tout le cadre.
@vertex
fn vs_plein_cadre(@builtin(vertex_index) sommet: u32) -> @builtin(position) vec4<f32> {
    let coin = vec2<f32>(f32((sommet << 1u) & 2u), f32(sommet & 2u));
    return vec4<f32>(coin * 2.0 - 1.0, 0.0, 1.0);
}

// Flou gaussien dans un sens, noyau tronqué à `rayon` ; hors de la grille, rien (présence nulle). Le total des poids est
// celui du noyau entier : couleur et présence sont floutées de la même façon, leur rapport reste exact.
@fragment
fn fs_flou(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let taille = vec2<i32>(textureDimensions(entree));
    let centre = vec2<i32>(position.xy);
    let pas = vec2<i32>(flou.direction);
    let rayon = i32(flou.rayon);
    var somme = vec4<f32>(0.0);
    var poids_total = 0.0;
    for (var i = -rayon; i <= rayon; i++) {
        let x = f32(i) / flou.sigma;
        let poids = exp(-0.5 * x * x);
        poids_total += poids;
        let place = centre + pas * i;
        if all(place >= vec2<i32>(0)) && all(place < taille) {
            somme += poids * textureLoad(entree, place, 0);
        }
    }
    return somme / poids_total;
}

// Écart de teinte (photo affichée moins voisine, signé, par canal) là où les deux présences floutées dépassent le seuil :
// (écart, 1) ; ailleurs 0. Entrées : couleur × présence et présence, déjà floutées.
@fragment
fn fs_ecart(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let place = vec2<i32>(position.xy);
    let a = textureLoad(affichee, place, 0);
    let v = textureLoad(voisine, place, 0);
    if a.a > PRESENCE_MIN && v.a > PRESENCE_MIN {
        return vec4<f32>(a.rgb / a.a - v.rgb / v.a, 1.0);
    }
    return vec4<f32>(0.0);
}
