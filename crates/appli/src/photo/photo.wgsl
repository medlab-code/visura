// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Photo vue en perspective : équirectangulaire (360°) ou plane (photo classique).
// La direction d'un pixel se calcule comme dans `coeur::vue` (Vue::direction) : toute modification de l'une doit
// se retrouver dans l'autre. Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

struct Uniforme {
    // lacet, tangage, demi-hauteur tan(champ vertical / 2), rapport largeur/hauteur de l'écran
    vue: vec4<f32>,
    // largeur et hauteur de la zone en pixels, taille d'un pixel en coordonnées normalisées (x, y)
    taille: vec4<f32>,
    // projection (0 : équirectangulaire, 1 : plane), tan(champ horizontal / 2) du plan,
    // rapport largeur/hauteur de l'image
    image: vec4<f32>,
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
}

// Le panorama (base, tuiles, table, échantillonneur) est dans le groupe 0 : voir `panorama.wgsl`, concaténé avant ce fichier.
@group(1) @binding(0) var<uniform> u: Uniforme;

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
    let largeur = f32(textureDimensions(base).x);
    let demi = 0.5 / max(largeur, 1.0);
    return textureSampleLevel(base, echantillonneur, vec2<f32>(clamp(x, demi, 1.0 - demi), y), 0.0);
}

// Direction vue au point `normalisee` de l'écran, dans le repère de la photo.
fn direction_du_pixel(normalisee: vec2<f32>) -> vec3<f32> {
    return u.avant.xyz + u.droite.xyz * (normalisee.x * u.vue.w * u.vue.z) + u.haut.xyz * (normalisee.y * u.vue.z);
}

fn couleur(normalisee: vec2<f32>) -> vec4<f32> {
    let direction = direction_du_pixel(normalisee);
    if u.image.x < 0.5 {
        return couleur_equirectangulaire(direction);
    }
    return couleur_plane(direction);
}

// Comme le filtre CSS `brightness(l) contrast(c)` du site d'origine, dans cet ordre, chaque étape bornée à [0, 1] ;
// les couleurs sont ici celles de l'écran (texture et cible sans conversion sRGB), comme dans le navigateur.
fn regler(couleur: vec3<f32>) -> vec3<f32> {
    let claire = clamp(couleur * u.reglage.x, vec3<f32>(0.0), vec3<f32>(1.0));
    return clamp((claire - 0.5) * u.reglage.y + 0.5, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Place de l'échantillon `i` (0 à 3) du suréchantillonnage 2×2 par rapport au centre du pixel : un quart de pixel.
fn decalage_de_l_echantillon(i: i32) -> vec2<f32> {
    let signe = vec2<f32>(select(-1.0, 1.0, (i & 1) == 1), select(-1.0, 1.0, (i & 2) == 2));
    return signe * u.taille.zw * 0.25;
}

// Un seul échantillon au centre du pixel quand la photo est agrandie ; sinon suréchantillonnage 2×2 : moyenne de
// quatre points décalés d'un quart de pixel, pour limiter le scintillement. Pour un panorama, `couleur_du_pixel` en décide
// pixel par pixel.
@fragment
fn fs_main(entree: Sortie) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let place = place_equirectangulaire(direction_du_pixel(entree.normalisee));
    let en_x = dpdx(place);
    let en_y = dpdy(place);
    if u.disque.x > 0.5 && length(entree.normalisee) > 1.0 {
        discard;
    }
    if u.disque.y < 1.5 {
        return vec4<f32>(regler(couleur(entree.normalisee).rgb), 1.0);
    }
    if u.image.x < 0.5 {
        return vec4<f32>(regler(couleur_du_pixel(place, en_x, en_y).rgb), 1.0);
    }
    var somme = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        somme += couleur(entree.normalisee + decalage_de_l_echantillon(i));
    }
    return vec4<f32>(regler(somme.rgb / 4.0), 1.0);
}
