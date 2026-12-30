// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fenêtre « À propos » : version, licence, auteur, sources de données, bibliothèques externes et polices avec leur
//! licence.

use std::ops::RangeInclusive;

use eframe::egui::{
    Align, Context, Frame, Grid, Id, Image, Label, Layout, Margin, Modal, RichText, ScrollArea, Ui,
    include_image,
};
use interface::theme;

use crate::boite::fiche::{Ligne, fiche, lignes};
use crate::fenetre::presentation;

/// Bibliothèques intégrées (Linux et Windows) : nom, versions, licence ; produite par `tools/licences.sh`.
const BIBLIOTHEQUES: &str = include_str!("../../licences.tsv");

/// Polices des panneaux à texte (`assets/simulation/polices/`) et code repris : nom, version, licence.
const POLICES: &str = "Typoroute L1, © Gwenaël Jouvin\t2002\tSIL OFL 1.1\n\
                       L2 et L4 provisoires\t—\tEtalab 2.0\n\
                       PhotoCraft, © ArtCraft Team\te3a4bb5\tMIT";

/// La plus longue ligne de la présentation y tient.
const LARGEUR: f32 = 450.0;
const LARGEUR_BANDEAU: f32 = 360.0;
const MARGE: i8 = 24;
/// Hauteur de la liste des bibliothèques, réduite si la fenêtre de l'application est basse.
const HAUTEUR_BIBLIOTHEQUES: RangeInclusive<f32> = 60.0..=240.0;
/// Hauteur du reste de la fenêtre, marges comprises.
const HAUTEUR_HORS_LISTE: f32 = 592.0;
/// Espace entre deux blocs de la fenêtre.
const ESPACE: f32 = 14.0;

/// Affiche la fenêtre tant que `ouverte` est vrai ; le bouton, la touche Échap ou un clic à côté la ferment.
pub fn fenetre(contexte: &Context, ouverte: &mut bool) {
    if !*ouverte {
        return;
    }
    let cadre = Frame::window(&contexte.global_style()).inner_margin(Margin::same(MARGE));
    let fenetre = Modal::new(Id::unique("a_propos"))
        .frame(cadre)
        .show(contexte, |ui| {
            ui.set_width(LARGEUR);
            ui.vertical_centered(afficher_presentation);
            ui.add_space(ESPACE);
            fiche(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Min), afficher_mentions);
            });
            ui.add_space(8.0);
            afficher_bibliotheques(ui);
            ui.add_space(ESPACE);
            theme::bouton_principal(ui, "Fermer").clicked()
        });
    if fenetre.inner || fenetre.should_close() {
        *ouverte = false;
    }
}

fn afficher_presentation(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add(Image::new(include_image!("../../../../assets/bandeau.svg")).max_width(LARGEUR_BANDEAU));
    theme::note(ui, &format!("Version {}", env!("CARGO_PKG_VERSION")));
    ui.add_space(ESPACE);
    presentation::afficher(ui);
}

fn afficher_mentions(ui: &mut Ui) {
    let auteur = format!("© 2026 {}", env!("CARGO_PKG_AUTHORS"));
    lignes(
        ui,
        &[
            Ligne::new("Auteur", auteur),
            Ligne::new("Licence", "GNU GPL version 2 ou ultérieure"),
            Ligne::new("Fonds de carte", "© IGN"),
            Ligne::new("Photos", "Panoramax, licence de chaque photo"),
            Ligne::new("Police", "Inter, © The Inter Project Authors"),
            Ligne::new("Licence de la police", "SIL Open Font License 1.1"),
            Ligne::new("Logo Rust", "Rust Foundation, CC BY 4.0, recoloré"),
        ],
    );
}

fn afficher_bibliotheques(ui: &mut Ui) {
    let lignes: Vec<Vec<&str>> = POLICES
        .lines()
        .chain(BIBLIOTHEQUES.lines())
        .map(|ligne| ligne.split('\t').collect())
        .collect();
    theme::ligne_repliable(
        ui,
        "repli_bibliotheques",
        "Bibliothèques et polices",
        &lignes.len().to_string(),
        |ui| afficher_liste(ui, &lignes),
    );
}

fn afficher_liste(ui: &mut Ui, lignes: &[Vec<&str>]) {
    let place = ui.ctx().content_rect().height() - HAUTEUR_HORS_LISTE;
    ScrollArea::vertical()
        .max_height(place.clamp(*HAUTEUR_BIBLIOTHEQUES.start(), *HAUTEUR_BIBLIOTHEQUES.end()))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            Grid::new("bibliotheques")
                .num_columns(3)
                .spacing([12.0, 4.0])
                .max_col_width(150.0)
                .striped(true)
                .show(ui, |ui| {
                    for titre in ["Nom", "Version", "Licence"] {
                        ui.label(RichText::new(titre).small().weak());
                    }
                    ui.end_row();
                    for champs in lignes {
                        for champ in champs {
                            ui.add(Label::new(RichText::new(*champ).small()).wrap());
                        }
                        ui.end_row();
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use eframe::egui::{Event, Pos2, RawInput, Rect, vec2};

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

    #[test]
    fn chaque_bibliotheque_est_citee_une_seule_fois() {
        let mut vues = HashSet::new();
        for ligne in BIBLIOTHEQUES.lines() {
            let champs: Vec<&str> = ligne.split('\t').collect();
            let [nom, versions, licence] = champs[..] else {
                panic!("trois champs attendus : {ligne}");
            };
            assert!(vues.insert((nom, licence)), "{nom} citée deux fois");
            assert!(!versions.contains('('), "{ligne}");
        }
    }

    #[test]
    fn la_liste_depliee_tient_dans_une_fenetre_basse() {
        let contexte = Context::default();
        egui_extras::install_image_loaders(&contexte);
        theme::appliquer(&contexte);
        let ecran = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 650.0));
        let (mut zone, mut titre) = (Rect::NOTHING, Pos2::ZERO);
        let mut hauteur_repliee = 0.0;
        for image in 0..16 {
            let events = match image {
                4 => vec![Event::PointerMoved(titre)],
                5 => vec![clic(titre, true)],
                6 => vec![clic(titre, false)],
                _ => Vec::new(),
            };
            let entree = RawInput {
                screen_rect: Some(ecran),
                time: Some(f64::from(image) * 0.1),
                events,
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| fenetre(ui.ctx(), &mut true));
            sortie.textures_delta.clear();
            zone = contexte
                .memory(|memoire| memoire.area_rect(Id::unique("a_propos")))
                .unwrap_or(Rect::NOTHING);
            if image == 3 {
                titre = centre_du_texte(&sortie.shapes, "Bibliothèques et polices");
                hauteur_repliee = zone.height();
            }
        }
        assert!(zone.height() > hauteur_repliee, "la liste est dépliée");
        assert!(ecran.contains_rect(zone), "{zone:?}");
    }
}
