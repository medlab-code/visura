// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Boutons « Longueur » et « Surface » de la barre en haut à gauche de la carte, au style du site (`.etiquette-mesure`
//! de `src/style.css`) : pastille sombre, icône et libellé blancs, jaunes quand l'outil est actif. Dessin et clics
//! seulement : l'état est dans `mesure_carte`.

use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Role, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo, vec2,
};

use crate::mesure_carte::Outil;

/// Jaune de l'outil actif (`#ffd600`), et son fond (30 %).
const JAUNE: Color32 = Color32::from_rgb(0xff, 0xd6, 0x00);
const FOND: Color32 = Color32::from_rgb(52, 53, 57);
const RAYON: u8 = 12;
const MARGE: f32 = 8.0;
const LARGEUR_ICONE: f32 = 20.0;
const LARGEUR_ICONE_SEULE: f32 = 34.0;
const ECART_ICONE: f32 = 5.0;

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

/// Les deux boutons, accolés dans une même pastille ; retourne celui sur lequel l'utilisateur vient de cliquer.
pub fn afficher(ui: &mut Ui, actif: Option<Outil>) -> Option<Outil> {
    let gauche = CornerRadius {
        nw: RAYON,
        sw: RAYON,
        ..CornerRadius::ZERO
    };
    let droite = CornerRadius {
        ne: RAYON,
        se: RAYON,
        ..CornerRadius::ZERO
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut clique = None;
        for (outil, coins) in [(Outil::Longueur, gauche), (Outil::Surface, droite)] {
            if bouton(ui, outil, actif == Some(outil), coins, true) {
                clique = Some(outil);
            }
        }
        clique
    })
    .inner
}

/// Les deux boutons empilés en icônes seules ; retourne celui sur lequel l'utilisateur vient de cliquer.
pub fn afficher_verticale(ui: &mut Ui, actif: Option<Outil>) -> Option<Outil> {
    let haut = CornerRadius {
        nw: RAYON,
        ne: RAYON,
        ..CornerRadius::ZERO
    };
    let bas = CornerRadius {
        sw: RAYON,
        se: RAYON,
        ..CornerRadius::ZERO
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut clique = None;
        for (outil, coins) in [(Outil::Longueur, haut), (Outil::Surface, bas)] {
            if bouton(ui, outil, actif == Some(outil), coins, false) {
                clique = Some(outil);
            }
        }
        clique
    })
    .inner
}

/// Un bouton de la pastille ; vrai s'il vient d'être cliqué.
fn bouton(ui: &mut Ui, outil: Outil, actif: bool, coins: CornerRadius, avec_libelle: bool) -> bool {
    let couleur = if actif { JAUNE } else { Color32::WHITE };
    let texte = avec_libelle.then(|| {
        ui.painter().layout_no_wrap(
            libelle(outil).to_owned(),
            FontId::proportional(13.0),
            couleur,
        )
    });
    let largeur = match &texte {
        Some(galley) => 2.0 * MARGE + LARGEUR_ICONE + ECART_ICONE + galley.size().x,
        None => LARGEUR_ICONE_SEULE,
    };
    let hauteur = ui.spacing().interact_size.y.max(24.0);
    let (rect, reponse) = ui.allocate_exact_size(vec2(largeur, hauteur), Sense::click());
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, actif, libelle(outil)));
    let peintre = ui.painter();
    peintre.rect_filled(rect, coins, FOND);
    if actif {
        peintre.rect_filled(rect, coins, JAUNE.gamma_multiply(0.3));
    } else if reponse.hovered() || reponse.has_focus() {
        peintre.rect_filled(rect, coins, Color32::from_white_alpha(51));
    }
    let icone = if texte.is_some() {
        rect.left_center() + vec2(MARGE + LARGEUR_ICONE / 2.0, 0.0)
    } else {
        rect.center()
    };
    let trait_ = Stroke::new(1.6, couleur);
    match outil {
        Outil::Longueur => dessiner_regle(peintre, icone, trait_),
        Outil::Surface => dessiner_polygone(peintre, icone, trait_),
    }
    if let Some(galley) = texte {
        let place = Align2::RIGHT_CENTER
            .anchor_size(rect.right_center() - vec2(MARGE, 0.0), galley.size())
            .min;
        peintre.galley(place, galley, couleur);
    }
    reponse.on_hover_text(infobulle(outil)).clicked()
}

/// Règle oblique à trois graduations (`Attente.icones.regle` du site, dessinée sur 24 unités).
fn dessiner_regle(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    let echelle = LARGEUR_ICONE / 24.0;
    let point = |(x, y): (f32, f32)| centre + vec2(x - 12.0, y - 12.0) * echelle;
    let contour = [(3.0, 17.0), (17.0, 3.0), (21.0, 7.0), (7.0, 21.0)].map(point);
    peintre.add(Shape::closed_line(contour.to_vec(), trait_));
    for (x, y) in [(7.0, 13.0), (10.0, 10.0), (13.0, 7.0)] {
        peintre.line_segment([point((x, y)), point((x + 2.0, y + 2.0))], trait_);
    }
}

/// Contour d'un polygone à cinq sommets, marqués d'un point.
fn dessiner_polygone(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    let sommets: Vec<Pos2> = [
        (-8.0, 3.0),
        (-5.0, -7.0),
        (5.0, -6.0),
        (9.0, 3.0),
        (0.0, 8.0),
    ]
    .into_iter()
    .map(|(x, y)| centre + Vec2::new(x, y))
    .collect();
    peintre.add(Shape::closed_line(sommets.clone(), trait_));
    for sommet in sommets {
        peintre.circle_filled(sommet, 2.0, trait_.color);
    }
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
