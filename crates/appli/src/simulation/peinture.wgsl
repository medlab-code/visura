// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Peinture routière de la simulation (`coeur::simulation::peinture`), dessinée sur la photo aux anciennes lignes effacées
// (`panorama.wgsl`, `photo.wgsl` et `couche.wgsl` sont concaténés avant ce fichier). Chaque sommet porte sa place sur
// l'objet, en mètres : le pixel calcule quelle part de sa surface est peinte, sans crénelage ni scintillement au loin. La
// couleur part de l'enrobé lu dans la couche : ombres, teinte et une partie du grain traversent la peinture. La couche est
// déjà réglée (`regler`) : les constantes de la peinture le sont ici, pas la photo une seconde fois.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

// Même contenu que `UniformePeinture` de `rendu_peinture.rs`.
struct Aspect {
    // couleur ordinaire de l'enrobé au soleil (0 à 1), relevée dans la photo
    enrobe: vec4<f32>,
    // x : usure (0 neuve, 1 usagée) ; y : éclaircissement à l'ombre (0 à 1)
    reglage: vec4<f32>,
}

@group(3) @binding(0) var<uniform> aspect: Aspect;
// Un motif par couche, étiré sur toute la couche : haut du motif en haut, part peinte de 0 à 1.
@group(3) @binding(1) var motifs: texture_2d_array<f32>;
@group(3) @binding(2) var lecteur_des_motifs: sampler;

// Blanc d'une peinture neuve et d'une peinture usagée, en couleurs d'écran : choix de Visura, d'après l'essai S0.
const BLANC_NEUF: vec3<f32> = vec3<f32>(0.965, 0.953, 0.941);
const BLANC_USAGE: vec3<f32> = vec3<f32>(0.83, 0.82, 0.80);
// Teintes des aplats, en couleurs d'écran : un enduit routier sobre, choix de Visura.
const APLAT_VERT: vec3<f32> = vec3<f32>(0.36, 0.52, 0.38);
const APLAT_OCRE: vec3<f32> = vec3<f32>(0.70, 0.52, 0.33);
const APLAT_ROUGE: vec3<f32> = vec3<f32>(0.58, 0.31, 0.26);
// Un aplat usé s'éclaircit et se ternit : part de son gris et gain à l'usure complète. Choix de Visura.
const APLAT_TERNI: f32 = 0.35;
const APLAT_ECLAIRCI: f32 = 0.08;
// Un aplat est un enduit mince : le grain de l'enrobé s'y voit davantage que sous la peinture.
const PART_DU_GRAIN_D_APLAT: f32 = 0.8;
const GRAIN_MAX_D_APLAT: f32 = 0.12;
// Blanc le plus clair qu'une photo garde sans paraître brûlée.
const BLANC_MAX: f32 = 0.961;
// Part du grain de l'enrobé qui se voit encore à travers la peinture.
const PART_DU_GRAIN: f32 = 0.4;
// Part des petits manques, à la taille des graviers, dans l'usure ; le reste fait des plaques.
const PART_DES_GRAINS: f32 = 0.7;
// Part de la teinte de l'enrobé que prend la peinture : la lumière la teinte, la couleur des graviers non.
const PART_DE_LA_TEINTE: f32 = 0.4;
// Opacité d'une peinture neuve.
const OPACITE: f32 = 0.95;
// Étendue de l'anticrénelage, en pixels : un peu plus d'un pixel, comme le piqué d'une photo.
const ETENDUE_MIN: f32 = 1.3;
// Teinte la plus forte prise à l'enrobé et grain le plus fort ajouté : au-delà, ce qu'on lit n'est pas de l'enrobé (une
// ancienne ligne non effacée), et il ne doit pas se voir à travers la peinture.
const TEINTE_MAX: f32 = 1.3;
const GRAIN_MAX: f32 = 0.08;
// Lectures d'un motif le long de la route : vu de loin, un pixel y couvre bien plus de longueur que de largeur.
const LECTURES_DU_MOTIF: i32 = 12;

struct Peint {
    @builtin(position) position: vec4<f32>,
    // place sur l'objet (m) : le long, en travers
    @location(0) place: vec2<f32>,
    @location(1) opacite: f32,
    // ligne : trait, période (0 : continue), début, fin ; motif : longueur, largeur
    @location(2) @interpolate(flat) forme: vec4<f32>,
    // demi-largeur (m), couche du motif (-1 : ligne ; -2, -3, -4 : aplat vert, ocre, rouge)
    @location(3) @interpolate(flat) objet: vec2<f32>,
    // de la caméra au point du sol (m), dans le repère de la photo
    @location(4) direction: vec3<f32>,
}

@vertex
fn vs_peinture(
    @location(0) direction: vec3<f32>,
    @location(1) place: vec2<f32>,
    @location(2) opacite: f32,
    @location(3) forme: vec4<f32>,
    @location(4) objet: vec2<f32>,
) -> Peint {
    return Peint(a_l_ecran(direction), place, opacite, forme, objet, direction);
}

// Longueur commune à deux intervalles.
fn commun(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return max(min(a.y, b.y) - max(a.x, b.x), 0.0);
}

// Longueur peinte de 0 à `s` d'une ligne dont les traits commencent aux multiples de `periode`.
fn longueur_peinte(s: f32, plein: f32, periode: f32) -> f32 {
    let rang = floor(s / periode);
    return rang * plein + min(s - rang * periode, plein);
}

// Part peinte d'un pixel de la ligne, qui couvre `etendue` (m) autour de `place`.
fn part_de_ligne(place: vec2<f32>, etendue: vec2<f32>, forme: vec4<f32>, demi_largeur: f32) -> f32 {
    let en_travers = commun(place.y + vec2<f32>(-0.5, 0.5) * etendue.y, vec2<f32>(-demi_largeur, demi_largeur)) / etendue.y;
    let vus = place.x + vec2<f32>(-0.5, 0.5) * etendue.x;
    let peints = vec2<f32>(max(vus.x, forme.z), min(vus.y, forme.w));
    if peints.y <= peints.x {
        return 0.0;
    }
    var longueur = peints.y - peints.x;
    if forme.y > 0.0 {
        longueur = longueur_peinte(peints.y, forme.x, forme.y) - longueur_peinte(peints.x, forme.x, forme.y);
    }
    return en_travers * longueur / etendue.x;
}

// Part peinte d'un pixel du motif : moyenne de lectures réparties sur la longueur qu'il couvre.
fn part_de_motif(place: vec2<f32>, etendue: vec2<f32>, taille: vec2<f32>, couche: i32) -> f32 {
    let texels = vec2<f32>(textureDimensions(motifs, 0));
    let pas = etendue.x / f32(LECTURES_DU_MOTIF);
    let lus = max(etendue.y / taille.y * texels.x, pas / taille.x * texels.y);
    let niveau = log2(max(lus, 1.0));
    // En travers, le dessin peut toucher les bords de son cadre : la part du pixel qui en sort n'est pas peinte.
    let en_travers = commun(place.y + vec2<f32>(-0.5, 0.5) * etendue.y, vec2<f32>(-0.5, 0.5) * taille.y) / etendue.y;
    var somme = 0.0;
    for (var i = 0; i < LECTURES_DU_MOTIF; i++) {
        let s = place.x + (f32(i) + 0.5) * pas - 0.5 * etendue.x;
        let uv = vec2<f32>(place.y / taille.y + 0.5, 1.0 - s / taille.x);
        if uv.y >= 0.0 && uv.y <= 1.0 {
            somme += textureSampleLevel(motifs, lecteur_des_motifs, uv, couche, niveau).r;
        }
    }
    return en_travers * somme / f32(LECTURES_DU_MOTIF);
}

// Nombre sans suite apparente, de 0 à 1, pour chaque case d'une grille.
fn hasard(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn bruit(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), p - i);
    let bas = mix(hasard(i), hasard(i + vec2<f32>(1.0, 0.0)), f.x);
    let haut = mix(hasard(i + vec2<f32>(0.0, 1.0)), hasard(i + vec2<f32>(1.0, 1.0)), f.x);
    return mix(bas, haut, f.y);
}

// Bruit de maille `maille` (m), ramené à sa moyenne quand un pixel couvre plusieurs mailles.
fn bruit_vu(place: vec2<f32>, maille: f32, etendue: vec2<f32>) -> f32 {
    let vu = saturate(1.5 - max(etendue.x, etendue.y) / maille);
    // Décalé loin de zéro : le bruit se répéterait en miroir de part et d'autre.
    return mix(0.5, bruit(place / maille + 1000.0), vu);
}

// Part de la peinture partie par endroits : gros grains de l'enrobé et plaques d'usure.
fn manque(place: vec2<f32>, etendue: vec2<f32>) -> f32 {
    let taches = mix(bruit_vu(place, 0.25, etendue), bruit_vu(place, 0.035, etendue), PART_DES_GRAINS);
    return aspect.reglage.x * 0.6 * saturate((taches - 0.45) * 2.4);
}

// Enrobé sans son grain : moyenne du pixel et de huit voisins à `rayon` pixels.
fn enrobe_lisse(pixel: vec2<f32>, rayon: f32, nette: vec3<f32>) -> vec3<f32> {
    var somme = nette;
    for (var i = 0; i < 8; i++) {
        let angle = f32(i) * TAU / 8.0;
        somme += couche_en(pixel + vec2<f32>(cos(angle), sin(angle)) * rayon);
    }
    return somme / 9.0;
}

// Couleur d'un aplat neuf ou usé ; `code` : -2, -3 ou -4.
fn couleur_d_aplat(code: f32) -> vec3<f32> {
    var teinte = APLAT_VERT;
    if code < -3.5 {
        teinte = APLAT_ROUGE;
    } else if code < -2.5 {
        teinte = APLAT_OCRE;
    }
    let gris = vec3<f32>((teinte.r + teinte.g + teinte.b) / 3.0);
    let ternie = mix(teinte, gris, APLAT_TERNI * aspect.reglage.x);
    return ternie + APLAT_ECLAIRCI * aspect.reglage.x;
}

@fragment
fn fs_peinture(entree: Peint) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let sur_l_objet = abs(dpdx(entree.place)) + abs(dpdy(entree.place));
    let place = place_equirectangulaire(entree.direction);
    let dx = sans_la_couture(dpdx(place));
    let dy = sans_la_couture(dpdy(place));
    // Pixels de l'écran que couvre un texel de la photo : agrandie, la photo est floue, et la peinture l'est autant.
    let texels = (abs(dx) + abs(dy)) * taille_en_texels();
    let agrandissement = 1.0 / max(max(texels.x, texels.y), 1e-3);
    let etendue = max(sur_l_objet * max(ETENDUE_MIN, agrandissement), vec2<f32>(1e-4));
    var part: f32;
    if entree.objet.y < -0.5 {
        part = part_de_ligne(entree.place, etendue, entree.forme, entree.objet.x);
    } else {
        part = part_de_motif(entree.place, etendue, entree.forme.xy, i32(entree.objet.y + 0.5));
    }
    let alpha = saturate(part) * entree.opacite * OPACITE * (1.0 - manque(entree.place, etendue))
        * part_hors_du_vehicule(entree.direction);
    if alpha < 0.002 {
        discard;
    }
    let nette = couche_en(entree.position.xy);
    let lisse = enrobe_lisse(entree.position.xy, max(1.5, agrandissement), nette);
    let reference = max(regler(aspect.enrobe.rgb), vec3<f32>(0.004));
    let teinte = min(max(lisse, vec3<f32>(0.004)) / reference, vec3<f32>(TEINTE_MAX));
    let lumiere = vec3<f32>((teinte.r + teinte.g + teinte.b) / 3.0);
    let eclairement = pow(mix(lumiere, teinte, PART_DE_LA_TEINTE), vec3<f32>(1.0 - aspect.reglage.y));
    var couleur = mix(BLANC_NEUF, BLANC_USAGE, aspect.reglage.x);
    var part_du_grain = PART_DU_GRAIN;
    var grain_max = GRAIN_MAX;
    if entree.objet.y < -1.5 {
        couleur = couleur_d_aplat(entree.objet.y);
        part_du_grain = PART_DU_GRAIN_D_APLAT;
        grain_max = GRAIN_MAX_D_APLAT;
    }
    let grain = clamp(part_du_grain * (nette - lisse), vec3<f32>(-grain_max), vec3<f32>(grain_max));
    let peinte = min(regler(couleur * eclairement) + grain, regler(vec3<f32>(BLANC_MAX)));
    return vec4<f32>(saturate(peinte), alpha);
}
