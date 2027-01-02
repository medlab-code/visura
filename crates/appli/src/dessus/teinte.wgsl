// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Teinte des voisines (« Véhicule masqué », `teinte.rs`) : passes plein cadre sur la grille basse. Le flou gaussien est
// séparable (une passe par axe) ; l'écart de teinte de chaque voisine à la photo affichée se mesure case par case, là où
// les deux photos se voient, puis se floute. Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

// Ajouté aux couleurs (0 à 1) avant leur rapport, pour qu'un noir ne donne pas un écart démesuré : même valeur dans
// `dessus.wgsl`.
const PLANCHER: f32 = 0.02;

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
@group(0) @binding(4) var ecart_fin: texture_2d<f32>;
@group(0) @binding(5) var ecart_moyen: texture_2d<f32>;
@group(0) @binding(6) var ecart_large: texture_2d<f32>;

// Un triangle qui couvre tout le cadre.
@vertex
fn vs_plein_cadre(@builtin(vertex_index) sommet: u32) -> @builtin(position) vec4<f32> {
    let coin = vec2<f32>(f32((sommet << 1u) & 2u), f32(sommet & 2u));
    return vec4<f32>(coin * 2.0 - 1.0, 0.0, 1.0);
}

// Flou gaussien dans un sens, noyau tronqué à `rayon` ; hors de la grille, les poids ne comptent pas, pour éviter
// d'atténuer artificiellement l'échelle fine au bord du cadre.
@fragment
fn fs_flou(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let taille = vec2<i32>(textureDimensions(entree));
    let centre = vec2<i32>(position.xy);
    let pas = vec2<i32>(flou.direction);
    let rayon = clamp(i32(flou.rayon), 0, 128);
    let sigma = max(flou.sigma, 1e-3);
    var somme = vec4<f32>(0.0);
    var poids_total = 0.0;
    for (var i = -rayon; i <= rayon; i++) {
        let place = centre + pas * i;
        if all(place >= vec2<i32>(0)) && all(place < taille) {
            let x = f32(i) / sigma;
            let poids = exp(-0.5 * x * x);
            poids_total += poids;
            somme += poids * textureLoad(entree, place, 0);
        }
    }
    return select(vec4<f32>(0.0), somme / poids_total, poids_total > 0.0);
}

// Écart de teinte (logarithme du rapport de la photo affichée à la voisine, par canal) des cases que les deux photos
// montrent : (écart × poids, poids) ; ailleurs 0. Un rapport, car une exposition différente multiplie les couleurs : une différence lue
// sur l'accotement serait fausse sur la chaussée. Mesuré case par case, avant tout flou : flouter d'abord chaque photo comparerait, au bord du véhicule, des
// moyennes prises sur des sols différents (l'accotement pour l'une, la chaussée cachée pour l'autre). Une case compte
// d'autant moins que les photos y diffèrent : une ombre ou un bord décalés de l'une à l'autre ne disent rien de l'exposition.
@fragment
fn fs_ecart(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let place = vec2<i32>(position.xy);
    let a = textureLoad(affichee, place, 0);
    let v = textureLoad(voisine, place, 0);
    if a.a > 0.5 && v.a > 0.5 {
        let ecart = log((a.rgb + PLANCHER) / (v.rgb + PLANCHER));
        // Poids : l'inverse du plus grand rapport des trois canaux.
        let poids = exp(-max(abs(ecart.r), max(abs(ecart.g), abs(ecart.b))));
        return vec4<f32>(ecart * poids, poids);
    }
    return vec4<f32>(0.0);
}

// Combinaison multi-échelles (large -> moyen -> fin) : précis au bord (où l'échelle fine a du support),
// doux sous le véhicule (où seule l'échelle large atteint le centre).
@fragment
fn fs_combiner(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let place = vec2<i32>(position.xy);
    let e1 = textureLoad(ecart_fin, place, 0);
    let e2 = textureLoad(ecart_moyen, place, 0);
    let e3 = textureLoad(ecart_large, place, 0);
    var couleur = vec3<f32>(0.0);
    var poids = 0.0;
    if e3.a > 1e-3 {
        couleur = e3.rgb / e3.a;
        poids = e3.a;
    }
    if e2.a > 1e-3 {
        let t = select(1.0, smoothstep(0.0, 0.5, e2.a), poids > 1e-3);
        couleur = mix(couleur, e2.rgb / e2.a, t);
        poids = max(poids, e2.a);
    }
    if e1.a > 1e-3 {
        let t = select(1.0, smoothstep(0.0, 0.5, e1.a), poids > 1e-3);
        couleur = mix(couleur, e1.rgb / e1.a, t);
        poids = max(poids, e1.a);
    }
    return vec4<f32>(couleur * poids, poids);
}
