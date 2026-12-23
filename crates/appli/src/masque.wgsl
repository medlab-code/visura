// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// « Véhicule masqué » dans la visionneuse : une passe par voisine, sur la photo déjà dessinée par `photo.wgsl` (les deux
// sources, avec `panorama.wgsl` et `photo_au_sol.wgsl`, sont concaténées avant ce fichier). Le rayon d'un pixel que cache le
// véhicule va jusqu'au plan de la route ; la voisine qui voit le mieux ce point, celle que retient aussi la vue du dessus,
// en donne la couleur. Une photo et une seule par pixel, choisie en son centre : ni mélange ni trou au raccord. Si aucune
// voisine ne voit le point, la photo affichée reste.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

struct Masque {
    // rang de la voisine que dessine cette passe, nombre de voisines, montée de la route vers l'est et vers le nord (m/m)
    reglages: vec4<f32>,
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

// Rang de la voisine qui donne le point, 0 si aucune ne le voit (`choisir_source` de `coeur::dessus::source`).
fn voisine_choisie(point: vec3<f32>) -> i32 {
    var choisie = 0;
    var meilleure = 1.0;
    for (var k = 1; k <= i32(d.reglages.y); k++) {
        let rayon = point - d.photos[k].camera.xyz;
        if voisine_inutilisable(k, rayon) {
            continue;
        }
        let profondeur = profondeur_de_la_voisine(k, rayon);
        if profondeur < meilleure {
            choisie = k;
            meilleure = profondeur;
        }
    }
    return choisie;
}

// Couleur de la voisine `k` pour le point de l'écran `normalisee`.
fn couleur_de_la_voisine(k: i32, normalisee: vec2<f32>) -> vec3<f32> {
    let point = point_de_la_route(vers_le_monde(direction_du_pixel(normalisee)));
    return couleur_du_rayon(k, point - d.photos[k].camera.xyz);
}

@fragment
fn fs_masque(entree: Sortie) -> @location(0) vec4<f32> {
    let voisine = i32(d.reglages.x);
    let rayon = vers_le_monde(direction_du_pixel(entree.normalisee));
    if descente(rayon) <= 0.0 || !cache_par_le_vehicule(0, rayon) {
        discard;
    }
    if voisine_choisie(point_de_la_route(rayon)) != voisine {
        discard;
    }
    if u.disque.y < 1.5 {
        return vec4<f32>(regler(couleur_de_la_voisine(voisine, entree.normalisee)), 1.0);
    }
    var somme = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        somme += couleur_de_la_voisine(voisine, entree.normalisee + decalage_de_l_echantillon(i));
    }
    return vec4<f32>(regler(somme / 4.0), 1.0);
}
