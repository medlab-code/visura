// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Lecture d'un panorama équirectangulaire (base et tuiles HD), commune à `photo.wgsl` (visionneuse) et à `dessus.wgsl`
// (vue du dessus) : les deux sources sont concaténées à la création du module. Groupe de liaison 0.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

const PI: f32 = 3.14159265358979;
const TAU: f32 = 6.28318530717959;

struct Panorama {
    // colonnes, lignes, largeur et hauteur d'une tuile en texels
    grille: vec4<f32>,
    // x : tuiles HD présentes (0 ou 1)
    presentes: vec4<f32>,
    // couche de chaque tuile (ligne × colonnes + colonne), -1 si absente ; 4 entrées par vecteur
    table: array<vec4<i32>, 32>,
}

@group(0) @binding(0) var<uniform> panorama: Panorama;
@group(0) @binding(1) var echantillonneur: sampler;
@group(0) @binding(2) var base: texture_2d<f32>;
@group(0) @binding(3) var tuiles: texture_2d_array<f32>;

fn couche_de(indice: i32) -> i32 {
    return panorama.table[indice / 4][indice % 4];
}

// Couleur de la photo dans la direction `d` (repère de la photo : x à droite, y en haut, z devant le centre).
fn couleur_equirectangulaire(d: vec3<f32>) -> vec4<f32> {
    return couleur_a_la_place(place_equirectangulaire(d));
}

// Place normalisée (0 à 1) dans le panorama de la direction `d`.
fn place_equirectangulaire(d: vec3<f32>) -> vec2<f32> {
    let lacet = select(atan2(d.x, d.z), 0.0, dot(d.xz, d.xz) == 0.0);
    let tangage = atan2(d.y, length(d.xz));
    return vec2<f32>(lacet / TAU + 0.5, 0.5 - tangage / PI);
}

// Couleur moyenne d'un pixel de l'écran dont le centre est à la place `place` ; `en_x`, `en_y` : écart de place avec les
// pixels voisins (`dpdx`, `dpdy`). S'il couvre moins d'un texel, un point suffit ; sinon, moyenne de quatre points décalés
// d'un quart de pixel (2 × 2), pour limiter le scintillement. Les angles ne se calculent ainsi qu'une fois par pixel.
fn couleur_du_pixel(place: vec2<f32>, en_x: vec2<f32>, en_y: vec2<f32>) -> vec4<f32> {
    let dx = sans_la_couture(en_x);
    let dy = sans_la_couture(en_y);
    let etendue = (abs(dx) + abs(dy)) * taille_en_texels();
    if max(etendue.x, etendue.y) <= 1.0 {
        return couleur_a_la_place(place);
    }
    let a = 0.25 * (dx + dy);
    let b = 0.25 * (dx - dy);
    return 0.25 * (couleur_autour(place + a) + couleur_autour(place - a) + couleur_autour(place + b) + couleur_autour(place - b));
}

// Écart entre deux places voisines, de part et d'autre de la couture à ±180° ou non.
fn sans_la_couture(ecart: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(ecart.x - round(ecart.x), ecart.y);
}

// Couleur à une place qui peut sortir du panorama d'un rien : il boucle en largeur.
fn couleur_autour(place: vec2<f32>) -> vec4<f32> {
    return couleur_a_la_place(vec2<f32>(fract(place.x), clamp(place.y, 0.0, 1.0)));
}

// Dimensions en texels de la meilleure image du panorama.
fn taille_en_texels() -> vec2<f32> {
    if panorama.presentes.x > 0.5 {
        return panorama.grille.xy * panorama.grille.zw;
    }
    return vec2<f32>(textureDimensions(base));
}

// Couleur de la photo à la place normalisée `place` : la tuile HD si elle est présente, sinon la base.
fn couleur_a_la_place(place: vec2<f32>) -> vec4<f32> {
    let x = place.x;
    let y = place.y;
    if panorama.presentes.x > 0.5 {
        let colonnes = panorama.grille.x;
        let lignes = panorama.grille.y;
        let largeur = panorama.grille.z;
        let hauteur = panorama.grille.w;
        let px = x * colonnes * largeur;
        let py = y * lignes * hauteur;
        let colonne = min(u32(px / largeur), u32(colonnes) - 1u);
        let ligne = min(u32(py / hauteur), u32(lignes) - 1u);
        let couche = couche_de(i32(ligne * u32(colonnes) + colonne));
        if couche >= 0 {
            // Dans la tuile, à un demi-texel des bords : pas de ligne à la jonction de deux tuiles.
            let local = clamp(
                vec2<f32>(px - f32(colonne) * largeur, py - f32(ligne) * hauteur),
                vec2<f32>(0.5),
                vec2<f32>(largeur - 0.5, hauteur - 0.5),
            );
            return textureSampleLevel(tuiles, echantillonneur, local / vec2<f32>(largeur, hauteur), couche, 0.0);
        }
    }
    // L'échantillonneur répète l'image en x : la couture à ±180° ne laisse aucun trait.
    return textureSampleLevel(base, echantillonneur, vec2<f32>(x, y), 0.0);
}
