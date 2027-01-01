// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Saisie de texte en cours dans la fenêtre principale. À l'appui sur Échap, egui retire le focus du champ avant que
//! l'application lise ses touches : l'état de l'image précédente dit à qui la touche revient.

use eframe::egui::Context;

#[derive(Default)]
pub struct SaisieDeTexte {
    en_fin_d_image: bool,
}

impl SaisieDeTexte {
    /// En début d'image : un champ a la main, ou l'avait encore à l'image précédente.
    pub fn active(&self, contexte: &Context) -> bool {
        self.en_fin_d_image || contexte.text_edit_focused()
    }

    /// En fin d'image.
    pub fn noter(&mut self, contexte: &Context) {
        self.en_fin_d_image = contexte.text_edit_focused();
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Event, Key, Modifiers, RawInput, TextEdit};

    use super::*;

    #[test]
    fn echap_revient_au_champ_qui_avait_la_main() {
        let contexte = Context::default();
        let mut saisie = SaisieDeTexte::default();
        let mut texte = String::new();
        let mut image = |focus: bool, touche: Option<Key>| {
            let evenements = touche.map(|key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let entree = RawInput {
                events: evenements.into_iter().collect(),
                ..RawInput::default()
            };
            let mut active = false;
            let mut sortie = contexte.run_ui(entree, |ui| {
                active = saisie.active(ui.ctx());
                CentralPanel::default().show(ui, |ui| {
                    let champ = ui.add(TextEdit::singleline(&mut texte));
                    if focus {
                        champ.request_focus();
                    }
                });
                saisie.noter(ui.ctx());
            });
            sortie.textures_delta.clear();
            active
        };
        assert!(!image(true, None));
        assert!(image(false, None));
        assert!(image(false, Some(Key::Escape)), "la touche quitte le champ");
        assert!(!image(false, Some(Key::Escape)), "la suivante est libre");
    }
}
