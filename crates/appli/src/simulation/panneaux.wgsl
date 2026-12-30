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
// Le dessin, en couleurs prémultipliées ; la texture d'acier galvanisé répétable pour les mâts.
@group(3) @binding(1) var dessin: texture_2d<f32>;
@group(3) @binding(2) var lecteur_du_dessin: sampler;

// Natures de `SommetPanneau` : à partir de `OMBRE_DE_DESSIN`, des ombres.
const FACE: i32 = 0;
const DOS: i32 = 1;
const MAT: i32 = 2;
const CYLINDRE: i32 = 3;
const MAT_RECT: i32 = 4;
const OMBRE_DE_DESSIN: i32 = 5;
const OMBRE_DE_MAT: i32 = 6;
const MAT_CARRE: i32 = 7;

// Dos d'une plaque et mât en acier galvanisé (`materiaux_complementaires_indicatifs` de
// `couleurs-signalisation.json`).
const GRIS_DU_DOS: vec3<f32> = vec3<f32>(0.620, 0.643, 0.651);
const GRIS_DU_MAT: vec3<f32> = vec3<f32>(0.549, 0.569, 0.588);
// Mât rond cannelé (Ø 60 / Ø 80) : aluminium anodisé champagne satiné.
const CHAMPAGNE_DU_MAT: vec3<f32> = vec3<f32>(0.790, 0.730, 0.565);
// 14 cannelures sur 360°, soit 7 visibles sur la face avant.
const NB_CANNELURES_MAT: f32 = 14.0;
const AMPLITUDE_CANNELURE: f32 = 0.24;
// Paramètres de la texture galvanisée (variante A : galvanisé discret).
const FORCE_TEXTURE_MAT: f32 = 0.75;
const PERIODE_V_MAT: f32 = 0.45;
const LARGEUR_MAT_RECT: f32 = 0.080;
const PROFONDEUR_MAT_RECT: f32 = 0.040;
// Ombre d'un cylindre (balises J1/J6) : part au bord et gain au milieu. Choix de Visura, réglés à l'écran.
const BORD_D_UN_TUBE: f32 = 0.65;
const VENTRE_D_UN_TUBE: f32 = 0.45;
// Une ombre en plein jour est éclairée par le ciel, un peu bleue : choix de Visura.
const TEINTE_DE_L_OMBRE: vec3<f32> = vec3<f32>(0.96, 0.98, 1.04);
// Part transparente de la texture de chaque côté (`MARGE_DE_LA_TEXTURE`).
const MARGE: f32 = 0.03125;
// Biais de netteté sur les faces (environ −0,62 niveau de mipmap) : compense la moyenne 2×2.
const NETTETE_FACE: f32 = 0.65;

struct Pose {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) nature: f32,
    @location(2) @interpolate(flat) lumiere: f32,
    @location(3) direction: vec3<f32>,
    @location(4) @interpolate(flat) repere_mat: vec3<f32>,
    @location(5) @interpolate(flat) bornes_mat: vec2<f32>,
}

@vertex
fn vs_panneau(
    @location(0) direction: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) nature: f32,
    @location(3) lumiere: f32,
    @location(4) repere_mat: vec3<f32>,
    @location(5) bornes_mat: vec2<f32>,
) -> Pose {
    return Pose(a_l_ecran(direction), uv, nature, lumiere, direction, repere_mat, bornes_mat);
}

// Ombrage d'un cylindre (balises J1/J6) : `x` de -1 à 1 en travers.
fn galbe(x: f32) -> f32 {
    return BORD_D_UN_TUBE + VENTRE_D_UN_TUBE * sqrt(max(1.0 - x * x, 0.0));
}

// Part d'un pixel, qui couvre `etendue` autour de `x`, entre les bords -1 et 1 d'un tube ou d'une texture.
fn part_du_tube(x: f32, etendue: f32) -> f32 {
    let f = max(etendue, 1e-4);
    return saturate((min(x + 0.5 * f, 1.0) - max(x - 0.5 * f, -1.0)) / f);
}

// Éclairage galvanisé (variante A : satiné discret) pour un mât rond ou rectangulaire 40 × 80 mm.
fn aspect_du_mat(
    uv: vec2<f32>,
    nature: i32,
    repere: vec3<f32>,
    bornes: vec2<f32>,
    etendue: f32,
    dx_v: f32,
    dy_v: f32,
) -> vec3<f32> {
    let x = clamp(uv.x, -1.0, 1.0);
    var nx = x;
    var nz = sqrt(max(1.0 - x * x, 0.0));
    var arete = 0.0;
    var bord_ombre = 1.0;
    var base: vec3<f32>;
    var relief: f32;
    var spec_gain = 1.0;

    if nature == MAT_RECT || nature == MAT_CARRE {
        let est_carre = nature == MAT_CARRE;
        let profondeur = select(PROFONDEUR_MAT_RECT, LARGEUR_MAT_RECT, est_carre);
        let part_face = select(2.0 / 3.0, 0.5, est_carre);
        let part_flanc = 1.0 - part_face;
        var u = 0.5;
        let biais_sin = repere.z;
        let biais_cos = sqrt(max(1.0 - biais_sin * biais_sin, 0.0));
        let s = abs(biais_sin);
        let wf = LARGEUR_MAT_RECT * biais_cos;
        let wd = profondeur * s;
        let total_w = max(wf + wd, 1e-4);
        let x_arete = select((wf - wd) / total_w, (wd - wf) / total_w, biais_sin >= 0.0);
        // Normale et coordonnée u continues autour de l'arête.
        if biais_sin >= 0.0 {
            if x <= x_arete && wd > 1e-4 {
                let t = clamp((x + 1.0) / max(x_arete + 1.0, 1e-4), 0.0, 1.0);
                nx = -biais_cos;
                nz = s;
                u = part_face + (1.0 - t) * part_flanc;
            } else {
                let t = clamp((x - x_arete) / max(1.0 - x_arete, 1e-4), 0.0, 1.0);
                nx = biais_sin;
                nz = biais_cos;
                u = t * part_face;
            }
        } else if x <= x_arete && wf > 1e-4 {
            let t = clamp((x + 1.0) / max(x_arete + 1.0, 1e-4), 0.0, 1.0);
            nx = biais_sin;
            nz = biais_cos;
            u = t * part_face;
        } else {
            let t = clamp((x - x_arete) / max(1.0 - x_arete, 1e-4), 0.0, 1.0);
            nx = biais_cos;
            nz = s;
            u = part_face + t * part_flanc;
        }
        // Petit chanfrein lumineux sur l'arête lorsque les deux faces sont visibles.
        if wf > total_w * 0.04 && wd > total_w * 0.04 {
            let largeur_chanfrein = max(1.4 * etendue, 0.03);
            arete = max(0.0, 1.0 - abs(x - x_arete) / largeur_chanfrein);
        }
        bord_ombre = mix(0.88, 1.0, smoothstep(0.0, max(2.0 * etendue, 1e-3), 1.0 - abs(x)));

        let v = uv.y / PERIODE_V_MAT;
        let texel = textureSampleGrad(
            dessin,
            lecteur_du_dessin,
            vec2<f32>(u, v),
            vec2<f32>(etendue * 0.5, dx_v),
            vec2<f32>(etendue * 0.25, dy_v),
        ).rgb;
        let mip = 1.0 / (1.0 + 2.5 * etendue);
        let lum_tex = (texel.r + texel.g + texel.b) / 3.0;
        base = mix(GRIS_DU_MAT, texel, FORCE_TEXTURE_MAT * mip);
        relief = clamp(1.0 + (lum_tex - 0.568) * 3.2 * mip, 0.75, 1.35);
    } else {
        // Mât rond cannelé champagne : perturbation analytique de normale, sans lecture de texture.
        let nx_cyl = nx;
        let nz_cyl = nz;
        let theta = asin(x);
        let phase = NB_CANNELURES_MAT * theta;
        // Atténuation de Nyquist pour éviter tout moiré à distance.
        let cycles_par_pixel = etendue * (NB_CANNELURES_MAT / (2.0 * PI)) / max(nz_cyl, 0.25);
        let att = 1.0 - smoothstep(0.15, 0.55, cycles_par_pixel);
        let crete = 0.5 + 0.5 * cos(phase);
        let pente = -AMPLITUDE_CANNELURE * sin(phase) * att;
        let nx_c = nx_cyl + pente * nz_cyl;
        let nz_c = nz_cyl - pente * nx_cyl;
        let inv_len = inverseSqrt(max(nx_c * nx_c + nz_c * nz_c, 1e-4));
        nx = nx_c * inv_len;
        nz = nz_c * inv_len;
        // Occlusion dans les creux (moyenne proche de 1 pour éviter un saut de luminosité à distance).
        let ao_cannelure = 1.0 + att * (0.14 * crete - 0.08);
        base = CHAMPAGNE_DU_MAT * ao_cannelure;
        relief = 1.0 + att * (0.14 * crete - 0.05);
        spec_gain = 1.15;
    }

    let nz_pos = max(nz, 0.0);
    let inv_nz = 1.0 - nz_pos;
    let fresnel_base = inv_nz * inv_nz;

    let sx = repere.x;
    let sz = repere.y;
    let soleil_h = length(vec2<f32>(sx, sz));
    var eclairement: vec3<f32>;
    if soleil_h > 0.01 {
        let ndotl = max(nx * sx + nz * sz, 0.0);
        let h_vec = vec2<f32>(sx / soleil_h, sz / soleil_h + 1.0);
        let h_len = length(h_vec);
        var ndoth = 0.0;
        if h_len > 1e-3 {
            ndoth = max((nx * h_vec.x + nz * h_vec.y) / h_len, 0.0);
        }
        let p2 = ndoth * ndoth;
        let p4 = p2 * p2;
        let p8 = p4 * p4;
        let p14 = p8 * p4 * p2;
        let p16 = p8 * p8;
        let p32 = p16 * p16;
        let p64 = p32 * p32;
        let masque_spec = smoothstep(-0.15, 0.25, ndotl);
        let spec = (0.22 * p14 + 0.18 * p64) * soleil_h * masque_spec * relief * spec_gain;
        let fresnel = 0.08 * fresnel_base;
        let amb = 0.52 + 0.16 * nz_pos;
        let diff = 0.38 * ndotl;
        eclairement = amb * vec3<f32>(0.94, 0.97, 1.05)
            + diff * vec3<f32>(1.03, 1.01, 0.96)
            + spec * vec3<f32>(1.04, 1.02, 0.98)
            + fresnel * vec3<f32>(0.92, 0.97, 1.06);
    } else {
        let nz2 = nz_pos * nz_pos;
        let amb = 0.62 + 0.26 * nz_pos;
        let spec = 0.14 * nz2 * nz2 * nz_pos * relief * spec_gain;
        let fresnel = 0.06 * fresnel_base;
        eclairement = (amb + spec + fresnel) * vec3<f32>(0.97, 0.99, 1.03);
    }
    eclairement += vec3<f32>(0.14, 0.14, 0.15) * arete;

    var rgb = base * eclairement * bord_ombre;

    // Occlusion de contact au pied + légère patine au ras du sol.
    let ao_pied = mix(0.76, 1.0, smoothstep(0.0, 0.22, uv.y));
    let t_sal = 1.0 - smoothstep(0.0, 0.28, uv.y);
    rgb *= ao_pied * mix(vec3<f32>(1.0), vec3<f32>(1.03, 0.99, 0.92), t_sal * 0.45);

    // Occlusion sous la plaque (et atténuation derrière la plaque vue de dos).
    let bas = bornes.x;
    if uv.y <= bas {
        rgb *= 1.0 - 0.22 * smoothstep(bas - 0.22, bas, uv.y);
    } else {
        rgb *= 0.86;
    }

    // Bouchon plastique noir en tête du mât (visible vu de dos).
    let haut = bornes.y;
    if uv.y > haut - 0.025 {
        let t_bouchon = smoothstep(haut - 0.025, haut - 0.015, uv.y);
        rgb = mix(rgb, vec3<f32>(0.15, 0.16, 0.17), t_bouchon);
    }
    return rgb;
}

@fragment
fn fs_panneau(entree: Pose) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let place = place_equirectangulaire(entree.direction);
    let texels = (abs(sans_la_couture(dpdx(place))) + abs(sans_la_couture(dpdy(place)))) * taille_en_texels();
    // Jamais plus net que la photo : agrandie, elle est floue, et le dessin l'est autant.
    let flou = max(1.0 / max(max(texels.x, texels.y), 1e-3), 1.0);
    let dpdx_uv = dpdx(entree.uv);
    let dpdy_uv = dpdy(entree.uv);
    let dx = dpdx_uv * flou;
    let dy = dpdy_uv * flou;
    let etendue = abs(dx.x) + abs(dy.x);
    let nature = i32(entree.nature + 0.5);
    var alpha: f32;
    var rgb: vec3<f32>;

    if nature == MAT || nature == MAT_RECT || nature == MAT_CARRE {
        // Rejet précoce des marges transparentes du mât (`BORD_DU_MAT = 3.0`) avant toute lecture de texture.
        alpha = part_du_tube(entree.uv.x, etendue);
        if alpha < 0.002 {
            discard;
        }
        let teinte = aspect_du_mat(
            entree.uv,
            nature,
            entree.repere_mat,
            entree.bornes_mat,
            etendue,
            dx.y / PERIODE_V_MAT,
            dy.y / PERIODE_V_MAT,
        );
        rgb = regler(saturate(teinte * entree.lumiere * aspect.reglage.y));
    } else if nature == OMBRE_DE_MAT {
        // Rejet précoce de l'ombre d'un mât (`BORD_DE_L_OMBRE_DU_MAT = 12.0`) sans échantillonner la texture.
        alpha = part_du_tube(entree.uv.x, etendue * 2.0);
        if alpha < 0.002 {
            discard;
        }
        rgb = saturate(couche_en(entree.position.xy) * (1.0 - aspect.reglage.x) * TEINTE_DE_L_OMBRE);
    } else {
        // L'ombre est un niveau plus floue que son dessin ; la face garde de la netteté de loin.
        let flou_ech = 1.0 + (flou - 1.0) * 0.45;
        let echelle_ech = select(flou_ech * NETTETE_FACE, flou * 2.0, nature == OMBRE_DE_DESSIN);
        let lu = textureSampleGrad(
            dessin,
            lecteur_du_dessin,
            entree.uv,
            dpdx_uv * echelle_ech,
            dpdy_uv * echelle_ech,
        );
        alpha = lu.a;
        if nature == OMBRE_DE_DESSIN {
            // Le maillage dépasse de la texture : la part du pixel qu'elle couvre adoucit le bord
            let x = part_du_tube(2.0 * entree.uv.x - 1.0, 2.0 * etendue);
            let y = part_du_tube(2.0 * entree.uv.y - 1.0, 2.0 * (abs(dx.y) + abs(dy.y)));
            alpha *= x * y;
            if alpha < 0.002 {
                discard;
            }
            rgb = saturate(couche_en(entree.position.xy) * (1.0 - aspect.reglage.x) * TEINTE_DE_L_OMBRE);
        } else {
            if alpha < 0.002 {
                discard;
            }
            var teinte = lu.rgb / max(lu.a, 1e-4);
            if nature == DOS {
                teinte = GRIS_DU_DOS;
            } else if nature == CYLINDRE {
                teinte *= galbe(clamp((entree.uv.x - 0.5) * 2.0 / (1.0 - 2.0 * MARGE), -1.0, 1.0));
            }
            rgb = regler(saturate(teinte * entree.lumiere * aspect.reglage.y));
        }
    }
    alpha *= part_hors_du_vehicule(entree.direction);
    if alpha < 0.002 {
        discard;
    }
    return vec4<f32>(rgb, saturate(alpha));
}
