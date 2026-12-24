// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étiquette « Panoramax | IGN | producteur », en haut au centre de la photo : l'instance qui publie la photo et qui l'a
//! prise. Les consignes de la barre du haut prennent sa place le temps d'une mesure. Même police que l'encart du lieu et
//! des dates.

use std::sync::Arc;

use eframe::egui::{
    Color32, FontId, Galley, Id, Rect, Sense, TextFormat, Ui, text::LayoutJob, vec2,
};
use interface::theme::famille_grasse;

use crate::barre_sombre;
use crate::photo::barre_photo;

/// Marge à gauche et à droite du texte.
const REMBOURRAGE: f32 = 12.0;
const TAILLE_POLICE: f32 = 13.0;

fn texte(ui: &Ui, instance: &str, producteur: Option<&str>) -> Arc<Galley> {
    let mut texte = LayoutJob::default();
    let mut ajouter = |morceau: &str, police, couleur| {
        texte.append(morceau, 0.0, TextFormat::simple(police, couleur));
    };
    let grasse = FontId::new(TAILLE_POLICE, famille_grasse());
    let normale = FontId::proportional(TAILLE_POLICE);
    ajouter("Panoramax", grasse, Color32::WHITE);
    for nom in [Some(instance), producteur].into_iter().flatten() {
        ajouter("  |  ", normale.clone(), Color32::from_white_alpha(120));
        ajouter(nom, normale.clone(), Color32::WHITE);
    }
    ui.painter().layout_job(texte)
}

/// Emplacement de l'étiquette pour un texte de `largeur` points ; `None` s'il n'y a pas la place entre les boutons du haut.
fn emplacement(zone: Rect, largeur: f32) -> Option<Rect> {
    let place = barre_photo::place_du_centre(zone)?;
    let taille = vec2(largeur + 2.0 * REMBOURRAGE, place.height());
    (taille.x <= place.width()).then(|| Rect::from_center_size(place.center(), taille))
}

/// Emplacement et texte de l'étiquette : sans le producteur s'il ne tient pas, `None` si l'instance seule ne tient pas.
fn mise_en_page(
    ui: &Ui,
    zone: Rect,
    instance: &str,
    producteur: Option<&str>,
) -> Option<(Rect, Arc<Galley>)> {
    [producteur, None].into_iter().find_map(|producteur| {
        let texte = texte(ui, instance, producteur);
        Some((emplacement(zone, texte.size().x)?, texte))
    })
}

/// Vrai si le pointeur est sur l'étiquette.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, instance: &str, producteur: Option<&str>) -> bool {
    let position = ui.input(|i| i.pointer.interact_pos());
    mise_en_page(ui, zone, instance, producteur)
        .zip(position)
        .is_some_and(|((etiquette, _), position)| etiquette.contains(position))
}

/// Dessine l'étiquette, s'il y a la place.
pub fn afficher(ui: &Ui, zone: Rect, instance: &str, producteur: Option<&str>) {
    let Some((etiquette, texte)) = mise_en_page(ui, zone, instance, producteur) else {
        return;
    };
    let mut aide = format!("Photo publiée sur Panoramax, instance {instance}");
    if let Some(producteur) = producteur {
        aide.push_str(&format!(", par {producteur}"));
    }
    // Clic et glisser ne doivent pas atteindre la photo dessous.
    ui.interact(
        etiquette,
        Id::unique("etiquette_instance"),
        Sense::click_and_drag(),
    )
    .on_hover_text(aide);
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
    use eframe::egui::{Context, Pos2};

    use super::*;
    use crate::photo::barre_photo::Demande;

    fn zone(largeur: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(largeur, 800.0))
    }

    #[test]
    fn l_etiquette_est_en_haut_au_centre_a_la_hauteur_des_boutons() {
        let zone = zone(1200.0);
        let etiquette = emplacement(zone, 120.0).expect("la place");
        let gauche = barre_photo::rectangle_du_groupe(zone, Demande::Largeur).expect("groupe");
        let droite = barre_photo::rectangle_du_groupe(zone, Demande::PleinEcran).expect("groupe");
        assert_eq!(etiquette.center().x, zone.center().x);
        assert_eq!(etiquette.y_range(), gauche.y_range());
        assert!(gauche.right() < etiquette.left() && etiquette.right() < droite.left());
    }

    #[test]
    fn faute_de_place_l_etiquette_est_masquee() {
        assert!(emplacement(zone(560.0), 120.0).is_none());
        assert!(emplacement(zone(1200.0), 700.0).is_none(), "nom trop long");
        assert!(emplacement(zone(150.0), 20.0).is_none(), "sans barre");
    }

    #[test]
    fn le_producteur_suit_l_instance_et_cede_la_place_le_premier() {
        let producteur = Some("Conseil départemental de la Côte-d'Or");
        let affiche = |largeur| {
            let mut lu = None;
            let mut sortie = Context::default().run_ui(Default::default(), |ui| {
                lu = mise_en_page(ui, zone(largeur), "IGN", producteur)
                    .map(|(_, texte)| texte.text().to_owned());
            });
            sortie.textures_delta.clear();
            lu
        };
        let entiere = "Panoramax  |  IGN  |  Conseil départemental de la Côte-d'Or";
        assert_eq!(affiche(1600.0).as_deref(), Some(entiere));
        assert_eq!(affiche(800.0).as_deref(), Some("Panoramax  |  IGN"));
        assert_eq!(affiche(600.0), None);
    }
}
