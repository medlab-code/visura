// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// « Masquer le véhicule » dans la visionneuse : le maillage du sol que cache le véhicule (`coeur::dessus::nappe`), dessiné une
// fois par voisine sur la photo déjà dessinée par `photo.wgsl` (`panorama.wgsl` et lui sont concaténés avant ce fichier). La
// part de chaque voisine vient des sommets ; un pixel n'a plus qu'à lire la couleur du sol dans le panorama de la sienne. Les
// passes se mélangent à la photo par leur opacité. Si aucune voisine ne voit le sol, la photo affichée reste.
// Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

// Même contenu que `Camera` de `rendu_masque.rs`.
struct Camera {
    // matrice 3 × 3, une ligne par vecteur : direction vraie (est, nord, haut) vers le repère de la photo
    ligne0: vec4<f32>,
    ligne1: vec4<f32>,
    ligne2: vec4<f32>,
    // est, nord (m depuis la photo affichée), hauteur au-dessus du sol de la photo affichée (m)
    position: vec4<f32>,
}

// Même contenu que `UniformeMasque` de `rendu_masque.rs`.
struct Masque {
    affichee: Camera,
    voisine: Camera,
    // rang de la voisine que dessine cette passe (0 ou 1)
    passe: vec4<f32>,
    // sens du sol que la voisine donne de préférence (est, nord ; unitaire), longueur de l'accord des couleurs (m), plancher
    // des couleurs
    cote: vec4<f32>,
    // accord de sa couleur (logarithme du facteur de chaque canal), au raccord puis au bout du véhicule
    au_raccord: vec4<f32>,
    au_bout: vec4<f32>,
    // droite de largeur que le sol reconstitué ne dépasse pas : sens (est, nord ; nul sans mesure) et distance (m)
    limite: vec4<f32>,
}

@group(2) @binding(0) var<uniform> d: Masque;

struct SolVu {
    @builtin(position) position: vec4<f32>,
    // point du sol : est, nord (m depuis la photo affichée), hauteur au-dessus du sol de celle-ci (m)
    @location(0) point: vec3<f32>,
    // part de chaque voisine dans sa couleur
    @location(1) parts: vec2<f32>,
    // étirement (m) : distance à laquelle chaque voisine se lit au-delà du point, là où personne ne le voit
    @location(3) etirements: vec2<f32>,
    // facteur qui accorde la couleur de la voisine à celle de la photo affichée
    @location(2) facteur: vec3<f32>,
}

// Direction du point du sol depuis une caméra, dans le repère de sa photo.
fn direction_depuis(camera: Camera, point: vec3<f32>) -> vec3<f32> {
    let rayon = point - camera.position.xyz;
    return vec3<f32>(dot(camera.ligne0.xyz, rayon), dot(camera.ligne1.xyz, rayon), dot(camera.ligne2.xyz, rayon));
}

// L'inverse de `direction_du_pixel` : place à l'écran du point du sol. Le rendu en perspective interpole alors sa position
// exactement.
@vertex
fn vs_sol(
    @location(0) point: vec3<f32>,
    @location(1) parts: vec2<f32>,
    @location(2) etirements: vec2<f32>,
) -> SolVu {
    let direction = direction_depuis(d.affichee, point);
    let a_droite = dot(direction, u.droite.xyz) / (u.vue.w * u.vue.z);
    let en_haut = dot(direction, u.haut.xyz) / u.vue.z;
    let avance = saturate(dot(d.cote.xy, point.xy) / d.cote.z);
    var sortie: SolVu;
    sortie.position = vec4<f32>(a_droite, en_haut, 0.0, dot(direction, u.avant.xyz));
    sortie.point = point;
    sortie.parts = parts;
    sortie.etirements = etirements;
    sortie.facteur = exp(mix(d.au_raccord.rgb, d.au_bout.rgb, avance));
    return sortie;
}

@fragment
fn fs_sol(entree: SolVu) -> @location(0) vec4<f32> {
    // Les écarts entre pixels voisins se prennent avant tout branchement.
    let premiere = d.passe.x < 0.5;
    let etirement = select(entree.etirements.y, entree.etirements.x, premiere);
    let au_dela = entree.point.xy - d.voisine.position.xy;
    let lu = entree.point.xy + au_dela * etirement / max(length(au_dela), 0.01);
    let place = place_equirectangulaire(direction_depuis(d.voisine, vec3<f32>(lu, entree.point.z)));
    let en_x = dpdx(place);
    let en_y = dpdy(place);
    // La seconde passe recouvre la première, qui compte d'avance ce que la seconde laissera voir.
    var alpha = entree.parts.y;
    if premiere {
        alpha = entree.parts.x / max(1.0 - entree.parts.y, 1e-4);
    }
    if alpha < 0.002 || dot(d.limite.xy, entree.point.xy) >= d.limite.z {
        discard;
    }
    let brute = couleur_du_pixel(place, en_x, en_y).rgb;
    let accordee = saturate((brute + d.cote.w) * entree.facteur - d.cote.w);
    return vec4<f32>(regler(accordee), min(alpha, 1.0));
}
