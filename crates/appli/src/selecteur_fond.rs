// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Choix du fond de carte : un bouton au nom du fond affiché, et la liste verticale des fonds, ouverte tant que le
//! pointeur est sur le bouton ou sur elle.

use eframe::egui::{
    Align, Button, Id, Layout, Popup, Pos2, Rect, RectAlign, Response, Shape, Stroke, Ui, vec2,
};

use crate::carte::Fond;

/// Écart entre le bouton et la liste.
const ECART: f32 = 4.0;

/// Zone qui tient la liste ouverte : le bouton, la liste et l'espace entre les deux (vertical ou horizontal).
fn tient_ouverte(bouton: Rect, liste: Rect, pointeur: Pos2) -> bool {
    if bouton.contains(pointeur) || liste.contains(pointeur) {
        return true;
    }
    if liste.top() >= bouton.bottom() {
        let passage = Rect::from_min_max(
            Pos2::new(bouton.left().min(liste.left()), bouton.bottom()),
            Pos2::new(bouton.right().max(liste.right()), liste.top()),
        );
        return passage.contains(pointeur);
    }
    if liste.left() >= bouton.right() {
        let passage = Rect::from_min_max(
            Pos2::new(bouton.right(), bouton.top().min(liste.top())),
            Pos2::new(liste.left(), bouton.bottom().max(liste.bottom())),
        );
        return passage.contains(pointeur);
    }
    false
}

/// Affiche le bouton textuel et la liste au-dessous ; change `fond` au clic.
pub fn afficher(ui: &mut Ui, fond: &mut Fond) -> Response {
    let bouton = ui.button(format!("{} ⏷", fond.nom()));
    afficher_avec_bouton(ui, fond, bouton, RectAlign::BOTTOM_START)
}

/// Affiche le bouton en icône seule et la liste à droite ; change `fond` au clic.
pub fn afficher_icone(ui: &mut Ui, fond: &mut Fond) -> Response {
    let bouton = ui
        .add(Button::new("").min_size(vec2(34.0, 0.0)))
        .on_hover_text(format!("Fond de carte : {}", fond.nom()));
    let couleur = ui.style().interact(&bouton).text_color();
    let trait_ = Stroke::new(1.6, couleur);
    let centre = bouton.rect.center();
    let point = |(x, y): (f32, f32)| centre + vec2(x, y);
    let haut: Vec<Pos2> = [(0.0, -7.0), (8.0, -3.5), (0.0, 0.0), (-8.0, -3.5)]
        .into_iter()
        .map(point)
        .collect();
    ui.painter().add(Shape::closed_line(haut, trait_));
    for decalage in [0.0, 3.5] {
        let chevron: Vec<Pos2> = [(-8.0, decalage), (0.0, decalage + 3.5), (8.0, decalage)]
            .into_iter()
            .map(point)
            .collect();
        ui.painter().add(Shape::line(chevron, trait_));
    }
    afficher_avec_bouton(ui, fond, bouton, RectAlign::RIGHT_START)
}

fn afficher_avec_bouton(
    ui: &mut Ui,
    fond: &mut Fond,
    bouton: Response,
    alignement: RectAlign,
) -> Response {
    let id = Id::unique("liste_des_fonds");
    let id_cadre = id.with("cadre");
    let precedente = ui.data(|d| d.get_temp::<Option<Rect>>(id_cadre)).flatten();
    let pointeur = ui.input(|i| i.pointer.latest_pos());
    let ouverte = bouton.hovered()
        || precedente
            .zip(pointeur)
            .is_some_and(|(liste, p)| tient_ouverte(bouton.rect, liste, p));
    let liste = Popup::from_response(&bouton)
        .id(id)
        .align(alignement)
        .open(ouverte)
        .gap(ECART)
        .layout(Layout::top_down_justified(Align::Min))
        .show(|ui| {
            for propose in Fond::TOUS {
                ui.selectable_value(fond, propose, propose.nom());
            }
        });
    let cadre = liste.map(|liste| liste.response.rect);
    ui.data_mut(|d| d.insert_temp(id_cadre, cadre));
    bouton
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, RawInput, pos2, vec2};

    /// Une image du sélecteur ; rend le cadre du bouton et celui de la liste ouverte.
    fn image(
        contexte: &Context,
        fond: &mut Fond,
        evenements: Vec<Event>,
        icone_seule: bool,
    ) -> (Rect, Option<Rect>) {
        let mut bouton = Rect::NOTHING;
        let entree = RawInput {
            events: evenements,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            bouton = if icone_seule {
                afficher_icone(ui, fond).rect
            } else {
                afficher(ui, fond).rect
            };
        });
        sortie.textures_delta.clear();
        let id = Id::unique("liste_des_fonds").with("cadre");
        (
            bouton,
            contexte.data(|d| d.get_temp::<Option<Rect>>(id)).flatten(),
        )
    }

    fn clic(p: Pos2, enfonce: bool) -> Event {
        Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed: enfonce,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn la_liste_s_ouvre_au_survol_se_parcourt_et_se_ferme_en_partant() {
        let contexte = Context::default();
        let mut fond = Fond::default();
        let (bouton, liste) = image(&contexte, &mut fond, Vec::new(), false);
        assert_eq!(liste, None);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(bouton.center())],
            false,
        );
        image(&contexte, &mut fond, Vec::new(), false);
        let (bouton, liste) = image(&contexte, &mut fond, Vec::new(), false);
        let liste = liste.expect("liste ouverte au survol");
        assert!(liste.top() >= bouton.bottom(), "sous le bouton");
        assert!(liste.height() > 2.0 * bouton.height(), "liste verticale");
        // Entre le bouton et la liste, elle reste ouverte.
        let entre = pos2(bouton.center().x, (bouton.bottom() + liste.top()) / 2.0);
        let (_, passage) = image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(entre)],
            false,
        );
        assert!(passage.is_some());
        // Dernier choix de la liste : le Plan IGN.
        let dernier = pos2(liste.center().x, liste.bottom() - 12.0);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(dernier)],
            false,
        );
        image(&contexte, &mut fond, vec![clic(dernier, true)], false);
        image(&contexte, &mut fond, vec![clic(dernier, false)], false);
        assert_eq!(fond, Fond::PlanIgn);
        let ailleurs = pos2(590.0, 390.0);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(ailleurs)],
            false,
        );
        let (_, liste) = image(&contexte, &mut fond, Vec::new(), false);
        assert_eq!(liste, None, "fermée en partant");
    }

    #[test]
    fn en_icone_la_liste_s_ouvre_a_droite_et_reste_ouverte_au_passage() {
        let contexte = Context::default();
        let mut fond = Fond::default();
        let (bouton, liste) = image(&contexte, &mut fond, Vec::new(), true);
        assert_eq!(liste, None);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(bouton.center())],
            true,
        );
        image(&contexte, &mut fond, Vec::new(), true);
        let (bouton, liste) = image(&contexte, &mut fond, Vec::new(), true);
        let liste = liste.expect("liste ouverte au survol");
        assert!(liste.left() >= bouton.right(), "à droite du bouton");
        // Entre le bouton et la liste, elle reste ouverte.
        let entre = pos2((bouton.right() + liste.left()) / 2.0, bouton.center().y);
        let (_, passage) = image(&contexte, &mut fond, vec![Event::PointerMoved(entre)], true);
        assert!(passage.is_some());
        // Dernier choix de la liste : le Plan IGN.
        let dernier = pos2(liste.center().x, liste.bottom() - 12.0);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(dernier)],
            true,
        );
        image(&contexte, &mut fond, vec![clic(dernier, true)], true);
        image(&contexte, &mut fond, vec![clic(dernier, false)], true);
        assert_eq!(fond, Fond::PlanIgn);
        let ailleurs = pos2(590.0, 390.0);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(ailleurs)],
            true,
        );
        let (_, liste) = image(&contexte, &mut fond, Vec::new(), true);
        assert_eq!(liste, None, "fermée en partant");
    }
}
