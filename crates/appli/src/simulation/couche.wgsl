// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Ce que partagent les couches de la simulation (`tampon.wgsl`, `effacement.wgsl`, `peinture.wgsl`, `masques.wgsl`) : la
// copie de l'image qu'elles lisent, la place à l'écran d'une direction, la photo vue ailleurs et la coupe au contour du
// véhicule. `panorama.wgsl` et
// `photo.wgsl` sont concaténés avant ce fichier. Affichage seulement.

// Même contenu que `UniformeCoupe` de `rendu.rs`.
struct Coupe {
    // élévation (degrés) du bord du véhicule vu, une colonne tous les 2,8° depuis le bord gauche du panorama
    elevations: array<vec4<f32>, 32>,
    // x : 1 si le contour est connu ; y : 1 si le véhicule est à l'écran
    vehicule: vec4<f32>,
}

// La photo, ou la photo retouchée jusqu'ici, de la taille de la cible.
@group(2) @binding(0) var couche: texture_2d<f32>;
@group(2) @binding(1) var lecteur_de_la_couche: sampler;
@group(2) @binding(2) var<uniform> coupe: Coupe;

// Demi-largeur (degrés) du bord adouci de la coupe.
const BORD_DU_VEHICULE: f32 = 0.1;

// L'inverse de `direction_du_pixel` : le rendu en perspective interpole alors exactement ce que portent les sommets.
fn a_l_ecran(direction: vec3<f32>) -> vec4<f32> {
    let a_droite = dot(direction, u.droite.xyz) / (u.vue.w * u.vue.z);
    let en_haut = dot(direction, u.haut.xyz) / u.vue.z;
    return vec4<f32>(a_droite, en_haut, 0.0, dot(direction, u.avant.xyz));
}

// La couche au pixel `pixel` (coordonnées de la cible), les voisins bornés au cadre.
fn couche_en(pixel: vec2<f32>) -> vec3<f32> {
    let taille = vec2<f32>(textureDimensions(couche));
    return textureSampleLevel(couche, lecteur_de_la_couche, pixel / taille, 0.0).rgb;
}

// Part du bord de l'écran (en coordonnées normalisées) où la lecture dans la couche se fond dans celle du panorama.
const BORD_DE_L_ECRAN: f32 = 0.02;

// x, y : place normalisée à l'écran de `direction` ; z : part à lire dans la couche, 0 hors de l'écran.
fn sur_l_ecran(direction: vec3<f32>) -> vec3<f32> {
    let vue = a_l_ecran(direction);
    if vue.w <= 0.0 {
        return vec3<f32>(0.0);
    }
    let n = vue.xy / vue.w;
    let marge = 1.0 - max(abs(n.x), abs(n.y));
    return vec3<f32>(n, saturate(marge / BORD_DE_L_ECRAN));
}

// La photo réglée dans une direction : lue dans la couche là où `ecran` (de `sur_l_ecran`) l'y voit, sinon dans le
// panorama. `place`, `dx`, `dy` : `place_equirectangulaire` de la direction et ses écarts, pris avant tout branchement.
fn photo_vue(ecran: vec3<f32>, place: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let taille = vec2<f32>(textureDimensions(couche));
    let a_l_image = couche_en((ecran.xy * vec2<f32>(0.5, -0.5) + 0.5) * taille);
    if ecran.z >= 1.0 {
        return a_l_image;
    }
    let ailleurs = regler(couleur_du_pixel(place, dx, dy).rgb);
    return mix(ailleurs, a_l_image, ecran.z);
}

fn elevation_du_bord(colonne: u32) -> f32 {
    return coupe.elevations[colonne / 4u][colonne % 4u];
}

// 1 au-dessus du véhicule, 0 sous lui ; 1 partout si son contour n'est pas connu.
fn au_dessus_du_vehicule(direction: vec3<f32>) -> f32 {
    if coupe.vehicule.x < 0.5 {
        return 1.0;
    }
    let place = place_equirectangulaire(direction);
    let x = fract(place.x) * 128.0;
    let k = u32(x) % 128u;
    let limite = mix(elevation_du_bord(k), elevation_du_bord((k + 1u) % 128u), fract(x));
    let elevation = (0.5 - place.y) * 180.0;
    return smoothstep(limite - BORD_DU_VEHICULE, limite + BORD_DU_VEHICULE, elevation);
}

// Comme `au_dessus_du_vehicule`, mais 1 partout quand le véhicule est masqué.
fn part_hors_du_vehicule(direction: vec3<f32>) -> f32 {
    if coupe.vehicule.y < 0.5 {
        return 1.0;
    }
    return au_dessus_du_vehicule(direction);
}
