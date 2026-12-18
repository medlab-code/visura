// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Photo vue en perspective : équirectangulaire (360°) ou plane (photo classique).
// La direction d'un pixel se calcule comme dans `coeur::vue` (Vue::direction) : toute modification de l'une doit
// se retrouver dans l'autre. Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

const PI: f32 = 3.14159265358979;
const TAU: f32 = 6.28318530717959;

struct Uniforme {
    // lacet, tangage, demi-hauteur tan(champ vertical / 2), rapport largeur/hauteur de l'écran
    vue: vec4<f32>,
    // largeur et hauteur de la zone en pixels, taille d'un pixel en coordonnées normalisées (x, y)
    taille: vec4<f32>,
    // projection (0 : équirectangulaire, 1 : plane), tan(champ horizontal / 2) du plan,
    // rapport largeur/hauteur de l'image, tuiles HD présentes (0 ou 1)
    image: vec4<f32>,
    // colonnes, lignes, largeur et hauteur d'une tuile en texels
    grille: vec4<f32>,
    // couleur hors de l'image (plan)
    fond: vec4<f32>,
    // x : 1 pour ne dessiner que le disque inscrit dans la zone (loupe), 0 pour la zone entière ;
    // y : échantillons par pixel (1 ou 4 : suréchantillonnage 2×2 seulement quand un texel est plus petit qu'un pixel)
    disque: vec4<f32>,
    // axes de la caméra dans le repère de la photo, calculés une fois par image en Rust (`Uniforme::new`)
    droite: vec4<f32>,
    haut: vec4<f32>,
    avant: vec4<f32>,
    // x : luminosité, y : contraste (facteurs, 1 = inchangé), appliqués à la photo seule
    reglage: vec4<f32>,
    // couche de chaque tuile (ligne × colonnes + colonne), -1 si absente ; 4 entrées par vecteur
    table: array<vec4<i32>, 32>,
}

@group(0) @binding(0) var<uniform> u: Uniforme;
@group(0) @binding(1) var echantillonneur: sampler;
@group(0) @binding(2) var base: texture_2d<f32>;
@group(0) @binding(3) var tuiles: texture_2d_array<f32>;

struct Sortie {
    @builtin(position) position: vec4<f32>,
    @location(0) normalisee: vec2<f32>,
}

// Un seul triangle qui couvre toute la zone.
@vertex
fn vs_main(@builtin(vertex_index) indice: u32) -> Sortie {
    let sommet = vec2<f32>(f32((indice << 1u) & 2u), f32(indice & 2u)) * 2.0 - 1.0;
    return Sortie(vec4<f32>(sommet, 0.0, 1.0), sommet);
}

fn couche_de(indice: i32) -> i32 {
    return u.table[indice / 4][indice % 4];
}

// Couleur de la photo dans la direction `d` (repère de la photo : x à droite, y en haut, z devant le centre).
fn couleur_equirectangulaire(d: vec3<f32>) -> vec4<f32> {
    let lacet = atan2(d.x, d.z);
    let tangage = atan2(d.y, length(d.xz));
    let x = lacet / TAU + 0.5;
    let y = 0.5 - tangage / PI;
    if u.image.w > 0.5 {
        let colonnes = u.grille.x;
        let lignes = u.grille.y;
        let largeur = u.grille.z;
        let hauteur = u.grille.w;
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

fn couleur_plane(d: vec3<f32>) -> vec4<f32> {
    if d.z <= 0.0 {
        return u.fond;
    }
    let demi_largeur = u.image.y;
    let x = 0.5 + d.x / d.z / (2.0 * demi_largeur);
    let y = 0.5 - d.y / d.z * u.image.z / (2.0 * demi_largeur);
    if x < 0.0 || x > 1.0 || y < 0.0 || y > 1.0 {
        return u.fond;
    }
    return textureSampleLevel(base, echantillonneur, vec2<f32>(x, y), 0.0);
}

fn couleur(normalisee: vec2<f32>) -> vec4<f32> {
    let d = u.avant.xyz + u.droite.xyz * (normalisee.x * u.vue.w * u.vue.z) + u.haut.xyz * (normalisee.y * u.vue.z);
    if u.image.x < 0.5 {
        return couleur_equirectangulaire(d);
    }
    return couleur_plane(d);
}

// Comme le filtre CSS `brightness(l) contrast(c)` du site d'origine, dans cet ordre, chaque étape bornée à [0, 1] ;
// les couleurs sont ici celles de l'écran (texture et cible sans conversion sRGB), comme dans le navigateur.
fn regler(couleur: vec3<f32>) -> vec3<f32> {
    let claire = clamp(couleur * u.reglage.x, vec3<f32>(0.0), vec3<f32>(1.0));
    return clamp((claire - 0.5) * u.reglage.y + 0.5, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Un seul échantillon au centre du pixel quand la photo est agrandie ; sinon suréchantillonnage 2×2 : moyenne de
// quatre points décalés d'un quart de pixel, pour limiter le scintillement.
@fragment
fn fs_main(entree: Sortie) -> @location(0) vec4<f32> {
    if u.disque.x > 0.5 && length(entree.normalisee) > 1.0 {
        discard;
    }
    if u.disque.y < 1.5 {
        return vec4<f32>(regler(couleur(entree.normalisee).rgb), 1.0);
    }
    let quart = u.taille.zw * 0.25;
    var somme = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let signe = vec2<f32>(select(-1.0, 1.0, (i & 1) == 1), select(-1.0, 1.0, (i & 2) == 2));
        somme += couleur(entree.normalisee + signe * quart);
    }
    return vec4<f32>(regler(somme.rgb / 4.0), 1.0);
}
