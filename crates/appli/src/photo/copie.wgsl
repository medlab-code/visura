// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Recopie à l'écran la photo gardée dans une texture de la taille de la zone (`photo_gardee`) : un texel par pixel.

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var echantillonneur: sampler;

struct Sortie {
    @builtin(position) position: vec4<f32>,
    @location(0) texture: vec2<f32>,
}

// Un seul triangle qui couvre toute la zone ; l'axe vertical de la texture va vers le bas, à l'inverse de l'écran.
@vertex
fn vs_main(@builtin(vertex_index) indice: u32) -> Sortie {
    let sommet = vec2<f32>(f32((indice << 1u) & 2u), f32(indice & 2u)) * 2.0 - 1.0;
    let texture = vec2<f32>(0.5 + 0.5 * sommet.x, 0.5 - 0.5 * sommet.y);
    return Sortie(vec4<f32>(sommet, 0.0, 1.0), texture);
}

@fragment
fn fs_main(entree: Sortie) -> @location(0) vec4<f32> {
    return textureSample(image, echantillonneur, entree.texture);
}
