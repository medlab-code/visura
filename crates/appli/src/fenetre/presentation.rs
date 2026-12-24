// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Présentation de Visura en trois lignes et trois logos, sur l'écran d'accueil et dans la fenêtre « À propos ».

use eframe::egui::{Align, Color32, Image, Layout, Ui, Vec2, include_image, vec2};

/// À quoi sert le logiciel, une idée par ligne : justifié, le texte aurait des lettres écartées (egui n'élargit pas que les
/// espaces).
const BUT: [&str; 3] = [
    "Visionneuse de photos 360° Panoramax",
    "Mesures hauteur - largeur et profils de chaussée sur l'écran",
    "Basé sur Rust - wgpu - egui",
];

/// Taille des logos, sous le texte, aux proportions des dessins ; celui de wgpu, sur deux étages, est plus haut.
const LOGO_RUST: Vec2 = vec2(28.0, 28.0);
const LOGO_EGUI: Vec2 = vec2(28.0 * 1165.0 / 366.0, 28.0);
const LOGO_WGPU: Vec2 = vec2(34.0 * 61.66 / 79.08, 34.0);
const ESPACE_LOGOS: f32 = 24.0;
/// Espace entre le texte et les logos.
const ESPACE: f32 = 8.0;

/// Écrit le texte et les logos dans `ui`, qui les centre.
pub fn afficher(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for ligne in BUT {
        ui.label(ligne);
    }
    ui.add_space(ESPACE);
    afficher_logos(ui);
}

/// Rust et egui sont dessinés en blanc et teintés comme le texte ; wgpu, en couleurs, a un dessin par thème.
fn afficher_logos(ui: &mut Ui) {
    let texte = ui.visuals().text_color();
    let wgpu = if ui.visuals().dark_mode {
        include_image!("../../../../assets/logos/wgpu-sombre.svg")
    } else {
        include_image!("../../../../assets/logos/wgpu-clair.svg")
    };
    let rust = include_image!("../../../../assets/logos/rust.svg");
    let egui = include_image!("../../../../assets/logos/egui.svg");
    let largeur = LOGO_RUST.x + LOGO_EGUI.x + LOGO_WGPU.x + 2.0 * ESPACE_LOGOS;
    let rangee = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(vec2(largeur, LOGO_WGPU.y), rangee, |ui| {
        ui.spacing_mut().item_spacing.x = ESPACE_LOGOS;
        for (dessin, taille, teinte, nom) in [
            (rust, LOGO_RUST, texte, "Rust"),
            (wgpu, LOGO_WGPU, Color32::WHITE, "wgpu"),
            (egui, LOGO_EGUI, texte, "egui"),
        ] {
            let logo = Image::new(dessin).fit_to_exact_size(taille).tint(teinte);
            ui.add(logo.alt_text(nom));
        }
    });
}
