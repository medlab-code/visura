// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fenêtre « Raccourcis clavier » : aide-mémoire classé par domaine, ouvert depuis l'onglet « Application »,
//! `F1` ou `?`.

use eframe::egui::{Context, Frame, Grid, Id, Label, Margin, Modal, RichText, ScrollArea, Ui};
use interface::theme;

use crate::boite::fiche::{ESPACE_FICHES, fiche, intertitre};

const LARGEUR: f32 = 460.0;
const MARGE: i8 = 24;
const HAUTEUR_MAX: f32 = 520.0;
const HAUTEUR_MIN: f32 = 160.0;
/// Hauteur approximative du titre, des marges, de la bordure et du bouton de fermeture (avec marge de sécurité).
const HAUTEUR_HORS_LISTE: f32 = 168.0;
const ESPACE: f32 = 12.0;

struct Groupe {
    titre: &'static str,
    lignes: &'static [(&'static str, &'static str)],
}

const GROUPES: &[Groupe] = &[
    Groupe {
        titre: "Dossier et fenêtre",
        lignes: &[
            ("Ctrl+S", "Enregistrer le dossier"),
            ("Ctrl+Maj+S", "Enregistrer le dossier sous…"),
            ("Ctrl+O", "Ouvrir un dossier"),
            ("Ctrl+F", "Rechercher un lieu sur la carte"),
            ("F11 / Échap", "Plein écran / quitter le plein écran"),
            ("F1 ou ?", "Afficher ou fermer cet aide-mémoire"),
        ],
    },
    Groupe {
        titre: "Navigation dans la photo",
        lignes: &[
            ("↑ / ↓", "Photo suivante / précédente"),
            ("Espace", "Avancer dans le sens de lecture"),
            ("← / →", "Tourner la vue"),
            ("Maj+← / Maj+→", "Quart de tour à gauche / à droite"),
            ("Maj+↓", "Demi-tour"),
            ("+ / −", "Zoomer / dézoomer"),
            ("C", "Suivre le cap d'une photo à l'autre"),
        ],
    },
    Groupe {
        titre: "Outils et mesures",
        lignes: &[
            ("L", "Mesure de largeur"),
            ("H", "Mesure de hauteur"),
            ("P", "Profil en travers"),
            ("V", "Masquer ou montrer le véhicule"),
            ("Ctrl+Z", "Annuler le dernier geste"),
            ("Ctrl+Y / Ctrl+Maj+Z", "Refaire"),
            ("Échap", "Abandonner le tracé ou fermer la seconde photo"),
        ],
    },
    Groupe {
        titre: "SIG et simulation",
        lignes: &[
            ("Suppr", "Supprimer l'objet SIG ou de simulation ouvert"),
            (
                "Flèches / Entrée / Échap",
                "Ajuster, valider ou annuler un recalage SIG ou le profil",
            ),
            ("Ctrl+D", "Dupliquer l'objet ouvert en simulation"),
            ("A / R", "Avant/après et repères en simulation"),
        ],
    },
];

/// Affiche l'aide-mémoire tant que `ouverte` est vrai ; le bouton, la touche `Échap` ou un clic à côté le ferment.
pub fn fenetre(contexte: &Context, ouverte: &mut bool) {
    if !*ouverte {
        return;
    }
    let cadre = Frame::window(&contexte.global_style()).inner_margin(Margin::same(MARGE));
    let fenetre = Modal::new(Id::unique("raccourcis"))
        .frame(cadre)
        .show(contexte, |ui| {
            ui.set_width(LARGEUR);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Raccourcis clavier").text_style(theme::style_valeur_moyenne()),
                );
            });
            ui.add_space(ESPACE);
            let hauteur = (contexte.content_rect().height() - HAUTEUR_HORS_LISTE)
                .clamp(HAUTEUR_MIN, HAUTEUR_MAX);
            ScrollArea::vertical()
                .id_salt("liste_raccourcis")
                .max_height(hauteur)
                .auto_shrink([false, true])
                .show(ui, afficher_groupes);
            ui.add_space(ESPACE);
            theme::bouton_principal(ui, "Fermer").clicked()
        });
    if fenetre.inner || fenetre.should_close() {
        *ouverte = false;
    }
}

fn afficher_groupes(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    for groupe in GROUPES {
        intertitre(ui, groupe.titre);
        fiche(ui, |ui| {
            Grid::new(("grille_raccourcis", groupe.titre))
                .num_columns(2)
                .spacing([14.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for &(touche, action) in groupe.lignes {
                        ui.label(RichText::new(touche).monospace().strong());
                        ui.add(Label::new(action).wrap());
                        ui.end_row();
                    }
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

    fn ecran() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(827.0, 421.0))
    }

    #[test]
    fn la_fenetre_se_ferme_par_le_bouton_ou_echap() {
        let contexte = Context::default();
        theme::appliquer(&contexte);
        let mut ouverte = true;
        let mut bouton = Pos2::ZERO;
        for image in 0..8 {
            let events = match image {
                3 => vec![Event::PointerMoved(bouton)],
                4 => vec![clic(bouton, true)],
                5 => vec![clic(bouton, false)],
                _ => Vec::new(),
            };
            let entree = RawInput {
                screen_rect: Some(ecran()),
                events,
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| fenetre(ui.ctx(), &mut ouverte));
            sortie.textures_delta.clear();
            if image == 2 {
                bouton = centre_du_texte(&sortie.shapes, "Fermer");
                let zone = contexte
                    .memory(|m| m.area_rect(Id::unique("raccourcis")))
                    .unwrap_or(Rect::NOTHING);
                assert!(ecran().contains_rect(zone), "{zone:?}");
            }
        }
        assert!(!ouverte);

        ouverte = true;
        for events in [
            Vec::new(),
            vec![Event::Key {
                key: Key::Escape,
                physical_key: Some(Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            let entree = RawInput {
                screen_rect: Some(ecran()),
                events,
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| fenetre(ui.ctx(), &mut ouverte));
            sortie.textures_delta.clear();
        }
        assert!(!ouverte);
    }
}
