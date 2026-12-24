// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Boutons de la barre d'outils de la carte, tous au même style, et ses outils « Longueur » et « Surface ». Dessin et
//! clics seulement : l'état des mesures est dans `mesure_carte`.

use eframe::egui::{
    Color32, CursorIcon, Response, Role, Sense, TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use interface::theme;

use crate::icones::{COTE, Icone};
use crate::mesures::mesure_carte::Outil;

/// Largeur d'un bouton sans libellé, et de la barre verticale.
pub const LARGEUR_ICONE_SEULE: f32 = 34.0;
pub const HAUTEUR: f32 = 30.0;
const RAYON: f32 = 6.0;
const MARGE: f32 = 8.0;
const ECART_ICONE: f32 = 6.0;

/// Bouton de la barre : icône, libellé éventuel ; bleu s'il est allumé, sans fond au repos.
pub fn bouton_de_barre(
    ui: &mut Ui,
    icone: Icone,
    libelle: Option<&str>,
    allume: bool,
    infobulle: &str,
) -> Response {
    let couleur = if allume {
        Color32::WHITE
    } else {
        ui.visuals().text_color()
    };
    let texte = libelle.map(|libelle| {
        let police = TextStyle::Body.resolve(ui.style());
        ui.painter()
            .layout_no_wrap(libelle.to_owned(), police, couleur)
    });
    let largeur = texte.as_ref().map_or(LARGEUR_ICONE_SEULE, |texte| {
        2.0 * MARGE + COTE + ECART_ICONE + texte.size().x
    });
    let (rect, reponse) = ui.allocate_exact_size(vec2(largeur, HAUTEUR), Sense::click());
    let actif = ui.is_enabled();
    let nom = libelle.unwrap_or(infobulle);
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, actif, allume, nom));
    if allume {
        ui.painter().rect_filled(rect, RAYON, theme::COULEUR_ACTION);
    } else if reponse.hovered() || reponse.has_focus() {
        let fond = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(rect, RAYON, fond);
    }
    let mut place_icone = rect;
    if let Some(texte) = texte {
        place_icone.set_width(2.0 * MARGE + COTE);
        let place = pos2(
            place_icone.right() - MARGE + ECART_ICONE,
            rect.center().y - texte.size().y / 2.0,
        );
        ui.painter().galley(place, texte, couleur);
    }
    icone.dessiner(ui, place_icone, couleur);
    reponse
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(infobulle)
}

fn libelle(outil: Outil) -> &'static str {
    match outil {
        Outil::Longueur => "Longueur",
        Outil::Surface => "Surface",
    }
}

fn infobulle(outil: Outil) -> &'static str {
    match outil {
        Outil::Longueur => {
            "Mesurer une longueur : deux clics sur la carte (Échap ou clic droit pour abandonner, un nouveau clic sur le bouton pour l'éteindre)"
        }
        Outil::Surface => {
            "Mesurer une surface : un clic par sommet, puis un clic sur le premier sommet ou un double clic (Échap ou clic droit pour abandonner, un nouveau clic sur le bouton pour l'éteindre)"
        }
    }
}

/// Les deux outils, à la suite des éléments de `ui`, avec leur nom si `avec_libelle` ; retourne celui sur lequel
/// l'utilisateur vient de cliquer.
pub fn afficher(ui: &mut Ui, actif: Option<Outil>, avec_libelle: bool) -> Option<Outil> {
    let mut clique = None;
    for (outil, icone) in [
        (Outil::Longueur, Icone::Mesures),
        (Outil::Surface, Icone::Surface),
    ] {
        let libelle = avec_libelle.then(|| libelle(outil));
        if bouton_de_barre(ui, icone, libelle, actif == Some(outil), infobulle(outil)).clicked() {
            clique = Some(outil);
        }
    }
    clique
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_outil_a_son_infobulle_qui_dit_comment_s_en_sortir() {
        for outil in [Outil::Longueur, Outil::Surface] {
            assert!(infobulle(outil).contains("Échap"));
        }
        assert!(infobulle(Outil::Surface).contains("double clic"));
    }
}
