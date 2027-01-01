// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Appui qui referme un menu ou un panneau ouvert : le clic qui en résulte ne fait rien d'autre là où il tombe.

use eframe::egui::{Context, Id, Popup};

/// Où le clic agirait.
#[derive(Clone, Copy, Debug, Hash)]
pub enum Surface {
    Photo,
    Carte,
}

impl Surface {
    fn id(self) -> Id {
        Id::unique(("appui_de_fermeture", self))
    }
}

/// À chaque image, avant les menus et panneaux de la surface : retient si l'appui qui commence en trouve un ouvert.
/// `panneau_ouvert` : un panneau qui n'est pas un menu d'egui, et qu'un appui à côté referme.
pub fn suivre(contexte: &Context, surface: Surface, panneau_ouvert: bool) {
    if contexte.input(|i| i.pointer.any_pressed()) {
        let referme = panneau_ouvert || Popup::is_any_open(contexte);
        contexte.data_mut(|d| d.insert_temp(surface.id(), referme));
    }
}

/// L'appui en cours, ou qui vient d'être relâché, a refermé un menu ou un panneau.
pub fn en_cours(contexte: &Context, surface: Surface) -> bool {
    contexte.input(|i| i.pointer.any_down() || i.pointer.any_released())
        && contexte
            .data(|d| d.get_temp(surface.id()))
            .unwrap_or_default()
}
