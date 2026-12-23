// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// « Masquer le véhicule » dans la visionneuse : une passe par voisine, sur la photo déjà dessinée par `photo.wgsl` (les deux
// sources, avec `panorama.wgsl` et `photo_au_sol.wgsl`, sont concaténées avant ce fichier). Le rayon d'un pixel que cache le
// véhicule, ou qui en est proche, va jusqu'au plan de la route ; `parts` dit ce que chaque voisine donne de la couleur de ce
// point, comme `SousLeVehicule::parts` de `coeur::dessus::masque`, où la règle est expliquée. Les passes se mélangent à la
// photo par leur opacité. Si aucune voisine ne voit le point, la photo affichée reste.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

struct Voisine {
    // sens du sol qu'elle donne de préférence (est, nord ; unitaire)
    cote: vec4<f32>,
    // accord de sa couleur (logarithme du facteur de chaque canal), au raccord puis au bout du véhicule
    au_raccord: vec4<f32>,
    au_bout: vec4<f32>,
}

struct Masque {
    // rang de la voisine que dessine cette passe, nombre de voisines, montée de la route vers l'est et vers le nord (m/m)
    reglages: vec4<f32>,
    // fondu au bord du véhicule affiché et d'une voisine (degrés), demi-largeur du raccord entre voisines (m)
    fondus: vec4<f32>,
    // droite de largeur que le sol reconstitué ne dépasse pas : sens (est, nord ; nul sans mesure) et distance (m)
    limite: vec4<f32>,
    // longueur de l'accord des couleurs (m), plancher des couleurs, degrés par taille d'ellipse, débord permis sur le
    // véhicule d'une voisine (degrés)
    accord: vec4<f32>,
    voisines: array<Voisine, 2>,
    // la photo affichée, puis ses voisines
    photos: array<PhotoAuSol, 3>,
}

@group(2) @binding(0) var<uniform> d: Masque;

// Direction de la photo affichée, de son repère vers (est, nord, haut) : la transposée de sa matrice.
fn vers_le_monde(direction: vec3<f32>) -> vec3<f32> {
    return d.photos[0].ligne0.xyz * direction.x
        + d.photos[0].ligne1.xyz * direction.y
        + d.photos[0].ligne2.xyz * direction.z;
}

// Point de la route dans la direction `rayon` depuis la photo affichée ; `rayon` doit descendre vers la route. Le plan
// passe à l'altitude de référence sous la caméra.
fn point_de_la_route(rayon: vec3<f32>) -> vec3<f32> {
    let camera = d.photos[0].camera.xyz;
    return camera + rayon * (camera.z / descente(rayon));
}

// Vitesse à laquelle le rayon se rapproche de la route : positive s'il la rencontre.
fn descente(rayon: vec3<f32>) -> f32 {
    return dot(d.reglages.zw, rayon.xy) - rayon.z;
}

fn marge_du_vehicule(k: i32, rayon: vec3<f32>) -> f32 {
    if d.photos[k].photo.y == ELLIPSE {
        return d.accord.z * (sqrt(place_dans_l_ellipse(k, rayon.xy)) - 1.0);
    }
    return marge_du_releve(k, rayon);
}

// Opacité du sol reconstitué : 1 sous le véhicule, puis de moins en moins sur la largeur du fondu.
fn opacite(rayon: vec3<f32>, point: vec3<f32>) -> f32 {
    let marge = marge_du_vehicule(0, rayon);
    if dot(d.limite.xy, point.xy) >= d.limite.z {
        return 0.0;
    }
    return 1.0 - smoothstep(0.0, d.fondus.x, marge);
}

// Ce que la voisine `k` (1 ou 2) voit du point, de 0 à 1.
fn vue_de_la_voisine(k: i32, point: vec3<f32>) -> f32 {
    let rayon = point - d.photos[k].camera.xyz;
    if length(rayon.xy) > d.photos[k].erreur.z {
        return 0.0;
    }
    let vue = saturate((marge_du_vehicule(k, rayon) + d.accord.w) / (d.fondus.y + d.accord.w));
    return vue * vue;
}

// Part de chaque voisine dans le sol reconstitué, de somme 1 ; nulles si aucune ne voit le point.
fn parts_des_voisines(point: vec3<f32>) -> vec2<f32> {
    let premiere = vue_de_la_voisine(1, point);
    if d.reglages.y < 1.5 {
        return vec2<f32>(select(0.0, 1.0, premiere > 0.0), 0.0);
    }
    let vues = vec2<f32>(premiere, vue_de_la_voisine(2, point));
    let avances = vec2<f32>(dot(d.voisines[0].cote.xy, point.xy), dot(d.voisines[1].cote.xy, point.xy));
    let preferences = smoothstep(vec2<f32>(-d.fondus.z), vec2<f32>(d.fondus.z), avances);
    // Une voisine remplace l'autre dans la mesure où celle-ci ne voit pas le point.
    let parts = vues * (preferences + preferences.yx * (1.0 - vues.yx));
    let total = parts.x + parts.y;
    if total <= 0.0 {
        return vec2<f32>(0.0);
    }
    return parts / total;
}

// Couleur de la voisine `k` pour le point de l'écran `normalisee`, accordée à celle de la photo affichée.
fn couleur_de_la_voisine(k: i32, normalisee: vec2<f32>) -> vec3<f32> {
    let point = point_de_la_route(vers_le_monde(direction_du_pixel(normalisee)));
    let brute = couleur_du_rayon(k, point - d.photos[k].camera.xyz);
    let voisine = d.voisines[k - 1];
    let avance = saturate(dot(voisine.cote.xy, point.xy) / d.accord.x);
    let facteur = exp(mix(voisine.au_raccord.rgb, voisine.au_bout.rgb, avance));
    return saturate((brute + d.accord.y) * facteur - d.accord.y);
}

@fragment
fn fs_masque(entree: Sortie) -> @location(0) vec4<f32> {
    let voisine = i32(d.reglages.x);
    let rayon = vers_le_monde(direction_du_pixel(entree.normalisee));
    if descente(rayon) <= 0.0 {
        discard;
    }
    let point = point_de_la_route(rayon);
    let visible = opacite(rayon, point);
    if visible <= 0.0 {
        discard;
    }
    let parts = visible * parts_des_voisines(point);
    // La passe suivante recouvre celle-ci : la première compte d'avance ce que la seconde laissera voir.
    var alpha = parts.y;
    if voisine == 1 {
        alpha = parts.x / max(1.0 - parts.y, 1e-4);
    }
    if alpha < 0.002 {
        discard;
    }
    alpha = min(alpha, 1.0);
    if u.disque.y < 1.5 {
        return vec4<f32>(regler(couleur_de_la_voisine(voisine, entree.normalisee)), alpha);
    }
    var somme = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        somme += couleur_de_la_voisine(voisine, entree.normalisee + decalage_de_l_echantillon(i));
    }
    return vec4<f32>(regler(somme / 4.0), alpha);
}
