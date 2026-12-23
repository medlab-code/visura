// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Vue du dessus : le sol autour de la caméra, vu d'en haut, d'après le panorama de la photo. Le maillage du terrain
// est dessiné dans le cadre de l'image (le long de l'axe de la route, en travers) ; chaque pixel en lit la couleur dans
// le panorama (`panorama.wgsl`, groupe 0, concaténé avant ce fichier), comme `fragment` de `src/dessus-webgl.js` du site.
//
// « Véhicule masqué » : une même passe dessine la photo affichée puis ses voisines, chacune avec son panorama et son
// uniforme ; la profondeur choisit la photo de chaque point, comme `choisir_source` de `coeur::dessus::source`
// (comparaison « plus petit gagne », profondeur effacée à 1) :
//  - photo affichée : 0 là où son véhicule ne cache pas le sol ; sous son contour, `DERNIER_RECOURS`, la plus lointaine
//    mais inférieure à 1 : le véhicule reste visible si personne d'autre ne voit le point ;
//  - voisine : rejetée si son propre contour cache le point ou s'il est à plus de sa portée ; sinon entre `VOISINE_MIN`
//    et `VOISINE_MIN + VOISINE_ETENDUE`, croissante avec l'erreur attendue (choix de Visura : e / (e + 1), strictement
//    croissante, là où le site écrête l'erreur à 1 et perdrait l'ordre des erreurs fortes).
// Sans voisine, le contour est ignoré (genre AUCUN) : l'image est celle d'une photo seule.
// Teinte (`teinte.rs`) : la voisine multiplie sa couleur par le rapport lu dans sa texture (groupe 2), avant le grisé ;
// la photo affichée lit une texture nulle et reste intacte. `fs_seul` dessine une photo seule, sans grisé, pour mesurer
// sa luminosité lente.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

const AUCUN: f32 = 0.0;
const RELEVE: f32 = 1.0;
const ELLIPSE: f32 = 2.0;
const DERNIER_RECOURS: f32 = 0.9;
const VOISINE_MIN: f32 = 0.01;
const VOISINE_ETENDUE: f32 = 0.49;
const DEMI_EMPRISE_DEFORMATION: f32 = 15.0;
const DEPLACEMENT_MAX: f32 = 0.15;
// Même valeur que dans `teinte.wgsl`.
const PLANCHER: f32 = 0.02;

struct Dessus {
    // matrice 3 × 3, une ligne par vecteur : direction vraie (est, nord, haut) vers le repère de la photo
    // (`Projection::matrice_f32`)
    ligne0: vec4<f32>,
    ligne1: vec4<f32>,
    ligne2: vec4<f32>,
    // sinus et cosinus du cap de l'axe de la route, demi-longueur et demi-largeur du cadre (m)
    cadre: vec4<f32>,
    // portée de la vue (m, depuis la photo affichée), portée d'une voisine (m, depuis sa caméra), distance à partir de
    // laquelle l'image est grisée (m, depuis la photo affichée), échantillons par côté de pixel
    reglages: vec4<f32>,
    // caméra de la photo dans le repère des sommets : est, nord (m depuis la photo affichée), hauteur au-dessus de
    // l'altitude de référence des sommets (m)
    camera: vec4<f32>,
    // rôle (0 : photo affichée, 1 : voisine), genre du contour (AUCUN, RELEVE, ELLIPSE), colonnes du contour relevé,
    // facteur de l'erreur d'une voisine dans l'ellipse de son véhicule
    photo: vec4<f32>,
    // erreur attendue d'une voisine à la distance d : a × d² + b (`PhotoDessus::coefficients_de_l_erreur`)
    erreur: vec4<f32>,
    // ellipse du véhicule : demi-longueur, demi-largeur (m), sinus et cosinus du cap de la photo
    ellipse: vec4<f32>,
    // élévations du contour relevé (degrés), 4 par vecteur
    contour: array<vec4<f32>, 32>,
}

@group(1) @binding(0) var<uniform> d: Dessus;

// Écart de teinte de la photo (couleur × poids, poids), sur la grille basse qui couvre le cadre, et champ de
// déformation légère de la voisine (normalisé par DEPLACEMENT_MAX).
@group(2) @binding(0) var teinte: texture_2d<f32>;
@group(2) @binding(1) var echantillonneur_teinte: sampler;
@group(2) @binding(2) var deformation: texture_2d<f32>;

struct Sortie {
    @builtin(position) position: vec4<f32>,
    // sommet : est, nord (m depuis la photo affichée) et altitude moins la référence (m)
    @location(0) monde: vec3<f32>,
}

struct SortieFragment {
    @location(0) couleur: vec4<f32>,
    @builtin(frag_depth) profondeur: f32,
}

// Place du point dans le cadre, de -1 à 1 : le haut de l'image est le sens de l'axe, sa droite est la droite de l'axe.
fn place_dans_le_cadre(monde: vec3<f32>) -> vec2<f32> {
    let le_long = monde.x * d.cadre.x + monde.y * d.cadre.y;
    let en_travers = monde.x * d.cadre.y - monde.y * d.cadre.x;
    return vec2<f32>(en_travers / d.cadre.w, le_long / d.cadre.z);
}

@vertex
fn vs_main(@location(0) sommet: vec3<f32>) -> Sortie {
    return Sortie(vec4<f32>(place_dans_le_cadre(sommet), 0.0, 1.0), sommet);
}

// Direction `rayon` (est, nord, haut) depuis la caméra, dans le repère de la photo.
fn dans_la_photo(rayon: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(d.ligne0.xyz, rayon), dot(d.ligne1.xyz, rayon), dot(d.ligne2.xyz, rayon));
}

// Couleur du panorama pour le rayon `rayon` (est, nord, haut) depuis la caméra.
fn couleur_du_rayon(rayon: vec3<f32>) -> vec3<f32> {
    return couleur_equirectangulaire(dans_la_photo(rayon)).rgb;
}

// Élévation du contour relevé (degrés) à la colonne fractionnaire `x` : interpolation linéaire, la dernière colonne se
// raccorde à la première (`limite` de `coeur::dessus::contour`).
fn limite_du_releve(x: f32) -> f32 {
    let colonnes = i32(d.photo.z);
    let colonne = floor(x);
    let k = i32(colonne) % colonnes;
    let suivante = (k + 1) % colonnes;
    let bas = d.contour[k / 4][k % 4];
    let haut = d.contour[suivante / 4][suivante % 4];
    return mix(bas, haut, x - colonne);
}

// Le point est dans l'ellipse au sol du véhicule (`dans_ellipse` de `coeur::dessus::contour`) ; `depuis_la_camera` en
// est, nord (m).
fn dans_l_ellipse(depuis_la_camera: vec2<f32>) -> bool {
    let le_long = depuis_la_camera.x * d.ellipse.z + depuis_la_camera.y * d.ellipse.w;
    let en_travers = depuis_la_camera.x * d.ellipse.w - depuis_la_camera.y * d.ellipse.z;
    let a = le_long / d.ellipse.x;
    let b = en_travers / d.ellipse.y;
    return a * a + b * b < 1.0;
}

// Le véhicule de la photo cache le point vu dans la direction `rayon` (`Contour::cache_avec`).
fn cache_par_le_vehicule(rayon: vec3<f32>) -> bool {
    if d.photo.y == ELLIPSE {
        return dans_l_ellipse(rayon.xy);
    }
    let v = dans_la_photo(rayon);
    let u = atan2(v.x, v.z) / TAU + 0.5;
    let elevation = degrees(atan2(v.y, length(v.xz)));
    return elevation < limite_du_releve(fract(u) * d.photo.z);
}

// Profondeur d'une voisine : croît avec l'erreur attendue, triplée dans l'ellipse de son véhicule (`erreur_au_point`).
fn profondeur_de_la_voisine(rayon: vec3<f32>) -> f32 {
    let distance_carree = dot(rayon.xy, rayon.xy);
    var erreur = d.erreur.x * distance_carree + d.erreur.y;
    if dans_l_ellipse(rayon.xy) {
        erreur *= d.photo.w;
    }
    return VOISINE_MIN + VOISINE_ETENDUE * erreur / (erreur + 1.0);
}

// Une voisine ne sert pas au point : son véhicule le cache ou il est au-delà de sa portée.
fn voisine_inutilisable(depuis_la_camera: vec3<f32>) -> bool {
    return cache_par_le_vehicule(depuis_la_camera) || length(depuis_la_camera.xy) > d.reglages.y;
}

// Couleur de la photo au point, moyenne des échantillons du pixel (parmi n × n) qui ne tombent pas dans le véhicule
// quand `filtrer_vehicule` est vrai : évite de mordre dans la carrosserie au bord du masque ou sur sol très déformé.
fn couleur_surechantillonnee(
    monde: vec3<f32>,
    par_pixel_x: vec3<f32>,
    par_pixel_y: vec3<f32>,
    filtrer_vehicule: bool,
) -> vec3<f32> {
    let n = i32(d.reglages.w);
    var somme = vec3<f32>(0.0);
    var comptes = 0.0;
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let decalage = (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
            let point = monde + par_pixel_x * decalage.x + par_pixel_y * decalage.y;
            let rayon = point - d.camera.xyz;
            if filtrer_vehicule && cache_par_le_vehicule(rayon) {
                continue;
            }
            somme += couleur_du_rayon(rayon);
            comptes += 1.0;
        }
    }
    if comptes > 0.0 {
        return somme / comptes;
    }
    return couleur_du_rayon(monde - d.camera.xyz);
}

// Déplacement (mètres, est et nord) de la lecture de la voisine pour résorber les petits écarts aux raccords (D4c).
// La texture nulle de la photo affichée ou d'une voisine sans champ donne (0, 0).
fn deplacement_au_point(monde: vec3<f32>) -> vec2<f32> {
    let uv = (monde.xy + vec2<f32>(DEMI_EMPRISE_DEFORMATION)) / (2.0 * DEMI_EMPRISE_DEFORMATION);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec2<f32>(0.0);
    }
    return textureSampleLevel(deformation, echantillonneur_teinte, uv, 0.0).xy * DEPLACEMENT_MAX;
}

// Écart de teinte (logarithme d'un rapport) au point, lu en bilinéaire dans la grille basse (coordonnées normalisées du cadre) : couleur / poids,
// 0 là où le poids est presque nul. La texture nulle de la photo affichée donne 0.
fn ecart_de_teinte(monde: vec3<f32>) -> vec3<f32> {
    let place = place_dans_le_cadre(monde);
    let lu = textureSampleLevel(teinte, echantillonneur_teinte, vec2<f32>(0.5 + 0.5 * place.x, 0.5 - 0.5 * place.y), 0.0);
    if lu.a > 1e-3 {
        return lu.rgb / lu.a;
    }
    return vec3<f32>(0.0);
}

// Au-delà de la portée de la vue : rien. Entre la distance sûre et la portée, comptées depuis la photo affichée (comme
// le site avec le masque) : grisé et à demi transparent. Les couleurs sont celles de l'écran (cible sans conversion
// sRGB), prémultipliées par l'opacité comme egui l'attend d'une texture native.
@fragment
fn fs_main(entree: Sortie) -> SortieFragment {
    // Dérivées avant tout rejet : elles demandent un flot de contrôle uniforme.
    let par_pixel_x = dpdx(entree.monde);
    let par_pixel_y = dpdy(entree.monde);
    let distance = length(entree.monde.xy);
    if distance > d.reglages.x {
        discard;
    }
    let depuis_la_camera = entree.monde - d.camera.xyz;
    var profondeur = 0.0;
    if d.photo.y != AUCUN {
        let cache = cache_par_le_vehicule(depuis_la_camera);
        if d.photo.x < 0.5 {
            if cache {
                profondeur = DERNIER_RECOURS;
            }
        } else {
            if voisine_inutilisable(depuis_la_camera) {
                discard;
            }
            profondeur = profondeur_de_la_voisine(depuis_la_camera);
        }
    }
    let decale = entree.monde + vec3<f32>(deplacement_au_point(entree.monde), 0.0);
    if d.photo.y != AUCUN && d.photo.x >= 0.5 && cache_par_le_vehicule(decale - d.camera.xyz) {
        discard;
    }
    let brute = couleur_surechantillonnee(
        decale,
        par_pixel_x,
        par_pixel_y,
        d.photo.y != AUCUN && profondeur != DERNIER_RECOURS,
    );
    let retouche = (brute + PLANCHER) * (exp(ecart_de_teinte(entree.monde)) - 1.0);
    let couleur = clamp(brute + retouche, vec3<f32>(0.0), vec3<f32>(1.0));
    let eloigne = smoothstep(d.reglages.z, d.reglages.x, distance);
    let gris = dot(couleur, vec3<f32>(0.30, 0.59, 0.11));
    let opacite = 1.0 - 0.5 * eloigne;
    return SortieFragment(vec4<f32>(mix(couleur, vec3<f32>(gris), eloigne) * opacite, opacite), profondeur);
}

// La photo seule, pour la grille basse de la teinte : mêmes rejets que `fs_main` (portée de la vue, véhicule de la photo,
// portée d'une voisine), mais ni grisé ni transparence ni profondeur ; sortie (couleur, 1), le fond reste (0, 0, 0, 0).
@fragment
fn fs_seul(entree: Sortie) -> @location(0) vec4<f32> {
    let par_pixel_x = dpdx(entree.monde);
    let par_pixel_y = dpdy(entree.monde);
    if length(entree.monde.xy) > d.reglages.x {
        discard;
    }
    let depuis_la_camera = entree.monde - d.camera.xyz;
    if d.photo.y != AUCUN {
        let ecartee = select(
            cache_par_le_vehicule(depuis_la_camera),
            voisine_inutilisable(depuis_la_camera),
            d.photo.x > 0.5,
        );
        if ecartee {
            discard;
        }
    }
    return vec4<f32>(
        couleur_surechantillonnee(entree.monde, par_pixel_x, par_pixel_y, d.photo.y != AUCUN),
        1.0,
    );
}
