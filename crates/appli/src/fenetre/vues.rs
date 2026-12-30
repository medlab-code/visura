// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les trois zones de la fenêtre, bord à bord : la photo, la carte et la boîte d'informations, là où la disposition
//! et le partage les placent.

use eframe::egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, vec2};
use interface::theme;

use crate::Visura;
use crate::boite::barre_onglets::HAUTEUR_HAUT;
use crate::boite::boite_infos::ReponseBoite;
use crate::boite::fiche::{MARGE_CONTENU, filet};
use crate::carte::espace_carte::CarteAffichee;
use crate::fenetre::disposition::Disposition;
use crate::fenetre::partage::{self, Zones};
use crate::icones::Icone;
use crate::photo::visionneuse::{ActionVisionneuse, ClavierDeLaCarte};

/// Ce que rendent les vues après une image.
pub struct Vues {
    pub reponse_boite: ReponseBoite,
    /// Action de la visionneuse, sinon touche tapée dans la fenêtre de la carte.
    pub action_photo: Option<ActionVisionneuse>,
    pub carte: Option<CarteAffichee>,
}

/// Dessine `contenu` dans `rect`, sur le fond de l'interface et découpé à ses bords. Chaque zone a son propre `Ui` :
/// la molette et les clics de l'une n'atteignent pas l'autre.
fn zone<R>(ui: &mut Ui, nom: &str, rect: Rect, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    let mut ui = ui.new_child(UiBuilder::new().id_salt(nom).max_rect(rect));
    ui.shrink_clip_rect(rect);
    let fond = ui.visuals().panel_fill;
    ui.painter().rect_filled(rect, 0.0, fond);
    contenu(&mut ui)
}

impl Visura {
    /// Affiche la boîte d'informations, la carte et la photo selon la disposition choisie. En plein écran, la photo est
    /// seule.
    pub fn afficher_les_vues(&mut self, ui: &mut Ui, cadre: &eframe::Frame) -> Vues {
        // Choix figés pour l'image : un clic sur un bouton de disposition ne compte qu'à la suivante.
        let echangees = self.affichage.vues_echangees();
        let detachee = self.affichage.carte_detachee();
        let place_boite = self.place_de_la_boite();
        let fenetre = ui.available_rect_before_wrap();
        let zones = (!self.affichage.plein_ecran())
            .then(|| self.affichage.partage.zones(fenetre, place_boite));

        let mut reponse_boite = ReponseBoite::default();
        let (mut action_photo, mut carte) = (None, None);
        let mut photo_affichee = false;
        if let Some(Zones { vue, boite, .. }) = zones {
            reponse_boite = zone(ui, "boite", boite, |ui| {
                if detachee {
                    self.bandeau_carte_detachee(ui);
                }
                self.contenu_de_la_boite(ui)
            });
            if let Some(vue) = vue {
                zone(ui, "petite_vue", vue, |ui| {
                    if echangees {
                        photo_affichee = true;
                        action_photo = self.panneau_photo(ui, 0.0);
                    } else {
                        carte = Some(self.afficher_la_carte(ui));
                    }
                });
            }
        }
        // Après la boîte, qui dit quelle mesure mettre en évidence sur la carte, et avant la photo, que ses touches
        // tournent.
        let mut clavier = ClavierDeLaCarte::default();
        if detachee {
            let (affichee, touches) = self.afficher_la_fenetre_de_la_carte(ui.ctx(), cadre);
            carte = Some(affichee);
            clavier = touches;
        } else {
            self.affichage.fenetre_carte.fermer();
        }
        let principale = zones.map_or(fenetre, |zones| zones.principale);
        zone(ui, "vue_principale", principale, |ui| {
            if echangees {
                carte = Some(self.afficher_la_carte(ui));
            } else {
                photo_affichee = true;
                action_photo = self.panneau_photo(ui, clavier.rotation);
            }
        });
        if carte.is_none() {
            self.carte.noter_cachee();
        }
        if !photo_affichee {
            self.derniere_zone_photo = None;
        }
        if let Some(zones) = &zones {
            self.affichage
                .partage
                .regler(ui, fenetre, zones, place_boite);
        }
        Vues {
            reponse_boite,
            action_photo: action_photo.or(clavier.action),
            carte,
        }
    }

    fn place_de_la_boite(&mut self) -> partage::Boite {
        self.boite.seule = self.affichage.carte_detachee();
        if self.boite.seule {
            partage::Boite::Seule
        } else if self.boite.repliee {
            partage::Boite::Repliee
        } else {
            partage::Boite::Depliee
        }
    }

    /// En haut de la colonne quand la carte est détachée : de quoi la ramener.
    fn bandeau_carte_detachee(&mut self, ui: &mut Ui) {
        let taille = vec2(ui.available_width(), HAUTEUR_HAUT);
        let (bandeau, _) = ui.allocate_exact_size(taille, Sense::hover());
        ui.painter().hline(
            bandeau.x_range(),
            bandeau.bottom() - 0.5,
            filet(ui.visuals()),
        );
        let interieur = bandeau.shrink2(vec2(f32::from(MARGE_CONTENU), 0.0));
        let contenu = UiBuilder::new()
            .max_rect(interieur)
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(contenu, |ui| {
            if ui.button("Remettre ici").clicked() {
                self.affichage.disposition = Disposition::Normale;
                ui.ctx().request_repaint();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                Icone::Detacher.afficher(ui, ui.visuals().weak_text_color());
                theme::note(ui, "Carte dans sa propre fenêtre");
            });
        });
        // Les onglets touchent le bandeau.
        ui.advance_cursor_after_rect(bandeau);
        ui.add_space(-ui.spacing().item_spacing.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Pos2, RawInput, pos2};

    /// Zones, parmi la petite vue et la boîte, qui voient le pointeur posé en `pointeur`.
    fn survol(pointeur: Pos2) -> [bool; 2] {
        let fenetre = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
        let zones = partage::Partage::default().zones(fenetre, partage::Boite::Depliee);
        let entree = RawInput {
            screen_rect: Some(fenetre),
            events: vec![Event::PointerMoved(pointeur)],
            ..RawInput::default()
        };
        let mut survolees = [false; 2];
        let mut sortie = Context::default().run_ui(entree, |ui| {
            let places = [zones.boite, zones.vue.expect("petite vue")];
            for (rang, place) in places.into_iter().enumerate() {
                zone(ui, ["boite", "vue"][rang], place, |ui| {
                    ui.allocate_space(ui.available_size());
                    survolees[rang] = ui.ui_contains_pointer();
                });
            }
        });
        sortie.textures_delta.clear();
        survolees
    }

    #[test]
    fn la_boite_d_informations_n_entre_pas_dans_le_survol_de_la_carte() {
        assert_eq!(survol(pos2(850.0, 700.0)), [true, false], "sur la boîte");
        assert_eq!(survol(pos2(850.0, 200.0)), [false, true], "sur la carte");
    }
}
