// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étiquette « Panoramax | IGN », en bas de la photo contre les commandes de droite : l'instance qui publie la photo.
//! Même police que l'encart du lieu et des dates, même hauteur que la barre de lecture.

use std::sync::Arc;

use eframe::egui::{
    Color32, FontId, Galley, Id, Rect, Sense, TextFormat, Ui, pos2, text::LayoutJob, vec2,
};
use interface::theme::famille_grasse;

use crate::barre_sombre::{self, MARGE};
use crate::photo::barre_lecture;
use crate::photo::commandes_photo::largeur_occupee;

/// Marge à gauche et à droite du texte.
const REMBOURRAGE: f32 = 12.0;
/// Écart minimal avec la barre de lecture, et écart avec les commandes de droite.
const ECART: f32 = 8.0;
const TAILLE_POLICE: f32 = 13.0;

fn texte(ui: &Ui, instance: &str) -> Arc<Galley> {
    let mut texte = LayoutJob::default();
    let mut ajouter = |morceau: &str, police, couleur| {
        texte.append(morceau, 0.0, TextFormat::simple(police, couleur));
    };
    let grasse = FontId::new(TAILLE_POLICE, famille_grasse());
    let normale = FontId::proportional(TAILLE_POLICE);
    ajouter("Panoramax", grasse, Color32::WHITE);
    ajouter("  |  ", normale.clone(), Color32::from_white_alpha(120));
    ajouter(instance, normale, Color32::WHITE);
    ui.painter().layout_job(texte)
}

/// Emplacement de l'étiquette pour un texte de `largeur` points ; `None` si la barre de lecture est masquée, ou s'il n'y a
/// pas la place entre elle et les commandes de droite.
fn emplacement(zone: Rect, largeur_encart: f32, largeur: f32) -> Option<Rect> {
    let taille = vec2(largeur + 2.0 * REMBOURRAGE, barre_lecture::HAUTEUR);
    let bas_droit = pos2(
        zone.right() - largeur_occupee() - ECART,
        zone.bottom() - MARGE,
    );
    let etiquette = Rect::from_min_size(bas_droit - taille, taille);
    let libre = barre_lecture::bord_droit(zone, largeur_encart)? + ECART;
    (etiquette.left() >= libre).then_some(etiquette)
}

/// Vrai si le pointeur est sur l'étiquette.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, largeur_encart: f32, instance: &str) -> bool {
    let largeur = texte(ui, instance).size().x;
    let position = ui.input(|i| i.pointer.interact_pos());
    emplacement(zone, largeur_encart, largeur)
        .zip(position)
        .is_some_and(|(etiquette, position)| etiquette.contains(position))
}

/// Dessine l'étiquette, s'il y a la place.
pub fn afficher(ui: &Ui, zone: Rect, largeur_encart: f32, instance: &str) {
    let texte = texte(ui, instance);
    let Some(etiquette) = emplacement(zone, largeur_encart, texte.size().x) else {
        return;
    };
    // Clic et glisser ne doivent pas atteindre la photo dessous.
    ui.interact(
        etiquette,
        Id::unique("etiquette_instance"),
        Sense::click_and_drag(),
    )
    .on_hover_text(format!("Photo publiée sur Panoramax, instance {instance}"));
    let peintre = ui.painter_at(zone);
    barre_sombre::fond(&peintre, etiquette);
    peintre.galley(
        etiquette.center() - texte.size() / 2.0,
        texte,
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use eframe::egui::Pos2;

    use super::*;

    fn zone(largeur: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(largeur, 800.0))
    }

    #[test]
    fn l_etiquette_tient_entre_la_barre_de_lecture_et_les_commandes() {
        let zone = zone(1200.0);
        let etiquette = emplacement(zone, 300.0, 120.0).expect("la place");
        let barre = barre_lecture::bord_droit(zone, 300.0).expect("barre");
        assert!(etiquette.left() >= barre + ECART);
        assert_eq!(etiquette.right(), zone.right() - largeur_occupee() - ECART);
        assert_eq!(etiquette.bottom(), zone.bottom() - MARGE);
    }

    #[test]
    fn faute_de_place_l_etiquette_est_masquee() {
        assert!(emplacement(zone(560.0), 200.0, 120.0).is_none());
        assert!(
            emplacement(zone(1200.0), 300.0, 500.0).is_none(),
            "nom trop long"
        );
        assert!(emplacement(zone(150.0), 0.0, 20.0).is_none(), "sans barre");
    }
}
