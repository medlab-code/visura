// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Panneaux, mâts et ombres (`coeur::simulation::panneau`) dessinés sur la photo déjà peinte. `panorama.wgsl`,
// `photo.wgsl` et `couche.wgsl` sont concaténés avant ce fichier. La copie lue (`couche`) est l'image après peinture,
// déjà réglée : les ombres l'assombrissent sans la régler une seconde fois. Affichage seulement.

// Même contenu que `UniformePanneaux` de `rendu_panneaux.rs`.
struct Aspect {
    // x : force des ombres (0 à 1) ; y : luminosité des panneaux
    reglage: vec4<f32>,
}

@group(3) @binding(0) var<uniform> aspect: Aspect;
// Le dessin, en couleurs prémultipliées ; un texel blanc pour les mâts.
@group(3) @binding(1) var dessin: texture_2d<f32>;
@group(3) @binding(2) var lecteur_du_dessin: sampler;

// Natures de `SommetPanneau` : au-delà de `CYLINDRE`, des ombres.
const FACE: i32 = 0;
const DOS: i32 = 1;
const MAT: i32 = 2;
const CYLINDRE: i32 = 3;
const OMBRE_DE_DESSIN: i32 = 4;

// Dos d'une plaque et mât en acier galvanisé (`materiaux_complementaires_indicatifs` de
// `couleurs-signalisation.json`).
const GRIS_DU_DOS: vec3<f32> = vec3<f32>(0.620, 0.643, 0.651);
const GRIS_DU_MAT: vec3<f32> = vec3<f32>(0.549, 0.569, 0.588);
// Ombre d'un tube : part au bord et gain au milieu. Choix de Visura, réglés à l'écran.
const BORD_D_UN_TUBE: f32 = 0.65;
const VENTRE_D_UN_TUBE: f32 = 0.45;
// Une ombre en plein jour est éclairée par le ciel, un peu bleue : choix de Visura.
const TEINTE_DE_L_OMBRE: vec3<f32> = vec3<f32>(0.96, 0.98, 1.04);
// Part transparente de la texture de chaque côté (`MARGE_DE_LA_TEXTURE`).
const MARGE: f32 = 0.03125;

struct Pose {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) nature: f32,
    @location(2) @interpolate(flat) lumiere: f32,
    @location(3) direction: vec3<f32>,
}

@vertex
fn vs_panneau(
    @location(0) direction: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) nature: f32,
    @location(3) lumiere: f32,
) -> Pose {
    return Pose(a_l_ecran(direction), uv, nature, lumiere, direction);
}

// Ombrage d'un cylindre : `x` de -1 à 1 en travers.
fn galbe(x: f32) -> f32 {
    return BORD_D_UN_TUBE + VENTRE_D_UN_TUBE * sqrt(max(1.0 - x * x, 0.0));
}

// Part d'un pixel, qui couvre `etendue` autour de `x`, entre les bords -1 et 1 d'un tube ou d'une texture.
fn part_du_tube(x: f32, etendue: f32) -> f32 {
    let f = max(etendue, 1e-4);
    return saturate((min(x + 0.5 * f, 1.0) - max(x - 0.5 * f, -1.0)) / f);
}

@fragment
fn fs_panneau(entree: Pose) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let place = place_equirectangulaire(entree.direction);
    let texels = (abs(sans_la_couture(dpdx(place))) + abs(sans_la_couture(dpdy(place)))) * taille_en_texels();
    // Jamais plus net que la photo : agrandie, elle est floue, et le dessin l'est autant.
    let flou = max(1.0 / max(max(texels.x, texels.y), 1e-3), 1.0);
    let dx = dpdx(entree.uv) * flou;
    let dy = dpdy(entree.uv) * flou;
    let etendue = abs(dx.x) + abs(dy.x);
    let nature = i32(entree.nature + 0.5);
    // L'ombre est un niveau plus floue que son dessin.
    let adouci = select(1.0, 2.0, nature > CYLINDRE);
    let lu = textureSampleGrad(dessin, lecteur_du_dessin, entree.uv, dx * adouci, dy * adouci);
    let couleur = lu.rgb / max(lu.a, 1e-4);
    var alpha = lu.a;
    var rgb: vec3<f32>;
    if nature > CYLINDRE {
        if nature == OMBRE_DE_DESSIN {
            // Le maillage dépasse de la texture : la part du pixel qu'elle couvre adoucit le bord
            let x = part_du_tube(2.0 * entree.uv.x - 1.0, 2.0 * etendue);
            let y = part_du_tube(2.0 * entree.uv.y - 1.0, 2.0 * (abs(dx.y) + abs(dy.y)));
            alpha *= x * y;
        } else {
            alpha = part_du_tube(entree.uv.x, etendue * adouci);
        }
        rgb = saturate(couche_en(entree.position.xy) * (1.0 - aspect.reglage.x) * TEINTE_DE_L_OMBRE);
    } else {
        var teinte = couleur;
        if nature == DOS {
            teinte = GRIS_DU_DOS;
        } else if nature == MAT {
            teinte = GRIS_DU_MAT * galbe(entree.uv.x);
            alpha = part_du_tube(entree.uv.x, etendue);
        } else if nature == CYLINDRE {
            teinte *= galbe(clamp((entree.uv.x - 0.5) * 2.0 / (1.0 - 2.0 * MARGE), -1.0, 1.0));
        }
        rgb = regler(saturate(teinte * entree.lumiere * aspect.reglage.y));
    }
    alpha *= part_hors_du_vehicule(entree.direction);
    if alpha < 0.002 {
        discard;
    }
    return vec4<f32>(rgb, saturate(alpha));
}
