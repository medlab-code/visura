// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

// Masques tracés à la main (`coeur::simulation::masque`) : la photo d'origine repasse devant la simulation, texel pour
// texel. `panorama.wgsl`, `photo.wgsl` et `couche.wgsl` sont concaténés avant ce fichier.

struct Masque {
    @builtin(position) position: vec4<f32>,
    @location(0) opacite: f32,
}

@vertex
fn vs_masque(@location(0) direction: vec3<f32>, @location(1) opacite: f32) -> Masque {
    return Masque(a_l_ecran(direction), opacite);
}

@fragment
fn fs_masque(entree: Masque) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(couche, vec2<i32>(entree.position.xy), 0).rgb, entree.opacite);
}
