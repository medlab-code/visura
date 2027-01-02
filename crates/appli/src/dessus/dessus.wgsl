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
//    croissante, là où le site écrête l'erreur à 1 et perdrait l'ordre des erreurs fortes) ;
//  - voisine qui mord sur la marge de son contour (`voisine_qui_deborde`) : après toutes celles qui voient le point, avant
//    `DERNIER_RECOURS`, le moindre débord d'abord.
// Sans voisine, le contour est ignoré (genre AUCUN) : l'image est celle d'une photo seule.
// Teinte (`teinte.rs`) : la voisine multiplie sa couleur par le rapport lu dans sa texture (groupe 2), avant le grisé ;
// la photo affichée lit une texture nulle et reste intacte. `fs_seul` dessine une photo seule, sans grisé, pour mesurer
// sa luminosité lente.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

const DEBORD_MIN: f32 = 0.6;
const DEBORD_ETENDUE: f32 = 0.2;
const DERNIER_RECOURS: f32 = 0.9;
const DEMI_EMPRISE_DEFORMATION: f32 = 15.0;
const DEPLACEMENT_MAX: f32 = 0.15;
// Même valeur que dans `teinte.wgsl`.
const PLANCHER: f32 = 0.02;

struct Dessus {
    // sinus et cosinus du cap de l'axe de la route, demi-longueur et demi-largeur du cadre (m)
    cadre: vec4<f32>,
    // portée de la vue (m, depuis la photo affichée), inutilisé, distance à partir de laquelle l'image est grisée (m,
    // depuis la photo affichée), échantillons par côté de pixel
    reglages: vec4<f32>,
    // la photo que dessine cette passe, puis la photo affichée (`photo_au_sol.wgsl`)
    photos: array<PhotoAuSol, 2>,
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

// Couleur de la photo au point, moyenne de n × n échantillons du pixel. Leurs places dans le panorama se déduisent de trois
// d'entre elles : les angles sont ce qui coûte le plus.
fn couleur_moyenne(monde: vec3<f32>, par_pixel_x: vec3<f32>, par_pixel_y: vec3<f32>) -> vec3<f32> {
    let n = i32(d.reglages.w);
    let rayon = monde - d.photos[0].camera.xyz;
    let place = place_equirectangulaire(dans_la_photo(0, rayon));
    let en_x = sans_la_couture(place_equirectangulaire(dans_la_photo(0, rayon + par_pixel_x)) - place);
    let en_y = sans_la_couture(place_equirectangulaire(dans_la_photo(0, rayon + par_pixel_y)) - place);
    var somme = vec3<f32>(0.0);
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let decalage = (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
            somme += couleur_autour(place + en_x * decalage.x + en_y * decalage.y).rgb;
        }
    }
    return somme / f32(n * n);
}

// Couleur de la photo au point, moyenne des échantillons du pixel (parmi n × n) qui ne tombent pas dans le véhicule
// quand `filtrer_vehicule` est vrai : évite de mordre dans la carrosserie au bord du masque ou sur sol très déformé.
fn couleur_surechantillonnee(
    monde: vec3<f32>,
    par_pixel_x: vec3<f32>,
    par_pixel_y: vec3<f32>,
    filtrer_vehicule: bool,
) -> vec3<f32> {
    if !filtrer_vehicule {
        return couleur_moyenne(monde, par_pixel_x, par_pixel_y);
    }
    let n = i32(d.reglages.w);
    var somme = vec3<f32>(0.0);
    var comptes = 0.0;
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let decalage = (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
            let point = monde + par_pixel_x * decalage.x + par_pixel_y * decalage.y;
            let rayon = point - d.photos[0].camera.xyz;
            if cache_par_le_vehicule(0, rayon) {
                continue;
            }
            somme += couleur_du_rayon(0, rayon);
            comptes += 1.0;
        }
    }
    if comptes > 0.0 {
        return somme / comptes;
    }
    return couleur_du_rayon(0, monde - d.photos[0].camera.xyz);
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
    let depuis_la_camera = entree.monde - d.photos[0].camera.xyz;
    var decale = entree.monde;
    var profondeur = 0.0;
    if d.photos[0].photo.y != AUCUN {
        if d.photos[0].photo.x < 0.5 {
            if cache_par_le_vehicule(0, depuis_la_camera) {
                profondeur = DERNIER_RECOURS;
            }
        } else {
            // Là où la photo affichée voit le sol, elle l'emporte toujours : inutile de lire la voisine, c'est presque
            // toute l'image.
            if !cache_par_le_vehicule(1, entree.monde - d.photos[1].camera.xyz) || trop_loin(0, depuis_la_camera) {
                discard;
            }
            decale = entree.monde + vec3<f32>(deplacement_au_point(entree.monde), 0.0);
            let mord = max(debord(0, depuis_la_camera), debord(0, decale - d.photos[0].camera.xyz));
            if mord > DEBORD_PERMIS {
                discard;
            }
            profondeur = select(
                profondeur_de_la_voisine(0, depuis_la_camera),
                DEBORD_MIN + DEBORD_ETENDUE * mord / DEBORD_PERMIS,
                mord > 0.0,
            );
        }
    }
    let brute = couleur_surechantillonnee(
        decale,
        par_pixel_x,
        par_pixel_y,
        d.photos[0].photo.y != AUCUN && profondeur < DEBORD_MIN && pres_du_vehicule(0, decale - d.photos[0].camera.xyz),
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
    let depuis_la_camera = entree.monde - d.photos[0].camera.xyz;
    if d.photos[0].photo.y != AUCUN {
        let ecartee = select(
            cache_par_le_vehicule(0, depuis_la_camera),
            voisine_inutilisable(0, depuis_la_camera),
            d.photos[0].photo.x > 0.5,
        );
        if ecartee {
            discard;
        }
    }
    return vec4<f32>(
        couleur_surechantillonnee(entree.monde, par_pixel_x, par_pixel_y, d.photos[0].photo.y != AUCUN),
        1.0,
    );
}
