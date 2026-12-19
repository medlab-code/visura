// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Choix du fond de carte : un bouton au nom du fond affiché, et la liste verticale des fonds, ouverte tant que le
//! pointeur est sur le bouton ou sur elle.

use eframe::egui::{Align, Id, Layout, Popup, Pos2, Rect, Response, Ui};

use crate::carte::Fond;

/// Écart entre le bouton et la liste.
const ECART: f32 = 4.0;

/// Zone qui tient la liste ouverte : le bouton, la liste et l'espace entre les deux.
fn tient_ouverte(bouton: Rect, liste: Rect, pointeur: Pos2) -> bool {
    let passage = Rect::from_min_max(
        Pos2::new(liste.left(), bouton.top().min(liste.top())),
        Pos2::new(
            bouton.right().min(liste.right()),
            bouton.bottom().max(liste.bottom()),
        ),
    );
    bouton.contains(pointeur) || liste.contains(pointeur) || passage.contains(pointeur)
}

/// Affiche le bouton, et la liste si elle est ouverte ; change `fond` au clic.
pub fn afficher(ui: &mut Ui, fond: &mut Fond) -> Response {
    let bouton = ui.button(format!("{} ⏷", fond.nom()));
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
    fn image(contexte: &Context, fond: &mut Fond, evenements: Vec<Event>) -> (Rect, Option<Rect>) {
        let mut bouton = Rect::NOTHING;
        let entree = RawInput {
            events: evenements,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| bouton = afficher(ui, fond).rect);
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
        let (bouton, liste) = image(&contexte, &mut fond, Vec::new());
        assert_eq!(liste, None);
        image(
            &contexte,
            &mut fond,
            vec![Event::PointerMoved(bouton.center())],
        );
        image(&contexte, &mut fond, Vec::new());
        let (bouton, liste) = image(&contexte, &mut fond, Vec::new());
        let liste = liste.expect("liste ouverte au survol");
        assert!(liste.top() >= bouton.bottom(), "sous le bouton");
        assert!(liste.height() > 2.0 * bouton.height(), "liste verticale");
        // Entre le bouton et la liste, elle reste ouverte.
        let entre = pos2(bouton.center().x, (bouton.bottom() + liste.top()) / 2.0);
        let (_, passage) = image(&contexte, &mut fond, vec![Event::PointerMoved(entre)]);
        assert!(passage.is_some());
        // Dernier choix de la liste : le Plan IGN.
        let dernier = pos2(liste.center().x, liste.bottom() - 12.0);
        image(&contexte, &mut fond, vec![Event::PointerMoved(dernier)]);
        image(&contexte, &mut fond, vec![clic(dernier, true)]);
        image(&contexte, &mut fond, vec![clic(dernier, false)]);
        assert_eq!(fond, Fond::PlanIgn);
        let ailleurs = pos2(590.0, 390.0);
        image(&contexte, &mut fond, vec![Event::PointerMoved(ailleurs)]);
        let (_, liste) = image(&contexte, &mut fond, Vec::new());
        assert_eq!(liste, None, "fermée en partant");
    }
}
