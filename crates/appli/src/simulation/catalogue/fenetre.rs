// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La fenêtre « Choisir un panneau » : titre et recherche, rubriques à gauche, grille, pied. Entrée prend la première
//! réponse ; Échap vide la recherche, puis ferme, comme la croix et un clic à côté.

use eframe::egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, Frame, Id, Image, Key, Label, Layout,
    Margin, Modal, Modifiers, Rect, Response, RichText, Role, ScrollArea, Sense, Stroke, TextEdit,
    TextStyle, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use interface::theme::{self, COULEUR_ACCENT};

use super::{Geste, Rubrique, grille};
use crate::boite::fiche::{bouton_icone, filet, gras};
use crate::icones::Icone;
use crate::simulation::{Simulation, panneau};

/// Taille (points) la plus grande, et ce qui reste au moins libre de chaque côté.
const TAILLE_MAX: Vec2 = vec2(1240.0, 940.0);
const BORD: f32 = 24.0;
/// Écart entre le panneau de la simulation, à gauche, et la fenêtre quand l'écran laisse la place des deux.
const ECART_DU_PANNEAU: f32 = 20.0;
const HAUTEUR_DE_L_EN_TETE: f32 = 60.0;
const HAUTEUR_DU_PIED: f32 = 52.0;
const LARGEUR_DES_RUBRIQUES: f32 = 196.0;
const HAUTEUR_D_UNE_RUBRIQUE: f32 = 30.0;
const MARGE: f32 = 14.0;
const RAYON: u8 = 8;

/// Affiche la fenêtre si elle est demandée ; rend son emplacement.
pub fn fenetre(contexte: &Context, simulation: &mut Simulation) -> Option<Rect> {
    simulation.fermer_le_catalogue_perime();
    let catalogue = simulation.catalogue.as_mut()?;
    // Avant le champ : Échap et Entrée sont pour la fenêtre
    let (echap, entree) = contexte.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::Escape),
            i.modifiers.is_none() && i.key_pressed(Key::Enter),
        )
    });
    if echap {
        if catalogue.recherche.is_empty() {
            simulation.catalogue = None;
            return None;
        }
        catalogue.recherche.clear();
        catalogue.focaliser = true;
    }
    let ecran = contexte.content_rect().size();
    // Le filet du cadre compte dans la place prise
    let taille = (ecran - Vec2::splat(2.0 * BORD + 2.0)).min(TAILLE_MAX);
    let style = contexte.global_style();
    let cadre = Frame::popup(&style).inner_margin(Margin::ZERO);
    let mut fermer = false;
    let mut choisi = None;
    let id = Id::unique("catalogue");
    // À côté du panneau quand l'écran le permet, sinon au milieu
    let du_panneau =
        panneau::largeur(contexte) + 2.0 * f32::from(panneau::MARGE) + ECART_DU_PANNEAU;
    let gauche = du_panneau + ECART_DU_PANNEAU;
    let decalage = if gauche + taille.x + BORD <= ecran.x {
        (gauche - (ecran.x - taille.x) / 2.0).max(0.0)
    } else {
        0.0
    };
    let place = Modal::default_area(id).anchor(Align2::CENTER_CENTER, vec2(decalage, 0.0));
    let fenetre = Modal::new(id)
        .area(place)
        .frame(cadre)
        .show(contexte, |ui| {
            let (zone, _) = ui.allocate_exact_size(taille, Sense::hover());
            let haut = zone.top() + HAUTEUR_DE_L_EN_TETE;
            let bas = zone.bottom() - HAUTEUR_DU_PIED;
            let gauche = zone.left() + LARGEUR_DES_RUBRIQUES;
            let trait_ = filet(ui.visuals());
            ui.painter().hline(zone.x_range(), haut, trait_);
            ui.painter().hline(zone.x_range(), bas, trait_);
            ui.painter().vline(gauche, haut..=bas, trait_);
            dans(
                ui,
                Rect::from_min_max(zone.min, pos2(zone.right(), haut)),
                |ui| {
                    fermer |= en_tete(ui, simulation);
                },
            );
            let rubriques =
                Rect::from_min_max(pos2(zone.left(), haut + 1.0), pos2(gauche, bas - 1.0));
            dans(ui, rubriques, |ui| colonne(ui, simulation));
            let grille = Rect::from_min_max(
                pos2(gauche + 1.0, haut + 1.0),
                pos2(zone.right(), bas - 1.0),
            );
            dans(ui, grille, |ui| choisi = grille::afficher(ui, simulation));
            let pied = Rect::from_min_max(pos2(zone.left(), bas + 1.0), zone.max);
            dans(ui, pied, |ui| fermer |= pied_de_fenetre(ui, simulation));
        });
    if entree && let Some(catalogue) = &mut simulation.catalogue {
        let premiere = (!catalogue.recherche.trim().is_empty())
            .then(|| simulation.sections())
            .into_iter()
            .flatten()
            .flat_map(|section| section.cartes)
            .find(|carte| carte.raison.is_none());
        match premiere {
            Some(carte) => choisi = Some(carte.choix),
            None => {
                if let Some(catalogue) = &mut simulation.catalogue {
                    catalogue.focaliser = true;
                }
                contexte.request_repaint();
            }
        }
    }
    if let Some(choix) = choisi {
        simulation.choisir_au_catalogue(choix);
        contexte.request_repaint();
    } else if fermer || fenetre.should_close() {
        simulation.catalogue = None;
        contexte.request_repaint();
    }
    Some(fenetre.response.rect)
}

/// Un contenu borné à `zone`.
fn dans(ui: &mut Ui, zone: Rect, contenu: impl FnOnce(&mut Ui)) {
    let mut enfant = ui.new_child(
        UiBuilder::new()
            .max_rect(zone)
            .layout(Layout::top_down(Align::Min)),
    );
    enfant.set_clip_rect(zone.intersect(ui.clip_rect()));
    contenu(&mut enfant);
}

/// Titre, champ de recherche et croix ; vrai pour fermer.
fn en_tete(ui: &mut Ui, simulation: &mut Simulation) -> bool {
    let titre = simulation.titre_du_catalogue();
    let Some(catalogue) = &mut simulation.catalogue else {
        return false;
    };
    let zone = ui.max_rect().shrink2(vec2(MARGE, 12.0));
    let mut ligne = ui.new_child(
        UiBuilder::new()
            .max_rect(zone)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut ligne;
    let corps = TextStyle::Body.resolve(ui.style()).size;
    ui.label(gras(&titre).size(corps * 1.15));
    ui.add_space(6.0);
    let mut fermer = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        fermer = bouton_icone(ui, Icone::Croix, "Fermer").clicked();
        ui.add_space(4.0);
        let id = Id::unique("catalogue : recherche");
        let cercle = if ui.memory(|m| m.has_focus(id)) {
            Stroke::new(1.5, COULEUR_ACCENT)
        } else {
            filet(ui.visuals())
        };
        let reponse = Frame::NONE
            .fill(ui.visuals().extreme_bg_color)
            .stroke(cercle)
            .corner_radius(CornerRadius::same(RAYON))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    Icone::Recherche.afficher(ui, ui.visuals().weak_text_color());
                    ui.add(
                        TextEdit::singleline(&mut catalogue.recherche)
                            .id(id)
                            .frame(Frame::NONE)
                            .hint_text("Un code ou un mot : C113, virage, 70…")
                            .align(Align2::LEFT_CENTER)
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner
            })
            .inner;
        if std::mem::take(&mut catalogue.focaliser) {
            reponse.request_focus();
        }
    });
    fermer
}

/// Les rubriques ; rien n'y est choisi tant qu'une recherche remplit la grille.
fn colonne(ui: &mut Ui, simulation: &mut Simulation) {
    let rubriques = simulation.rubriques();
    let Some(catalogue) = &mut simulation.catalogue else {
        return;
    };
    // « Mes dessins » peut disparaître sous les yeux
    if !rubriques.contains(&catalogue.rubrique) {
        catalogue.rubrique = Rubrique::Proposes;
    }
    let cherche = !catalogue.recherche.trim().is_empty();
    ScrollArea::vertical()
        .id_salt("catalogue : rubriques")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(8.0);
            for rubrique in rubriques {
                if rubrique == Rubrique::Agglomeration {
                    let (zone, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover());
                    let trait_ = filet(ui.visuals());
                    ui.painter()
                        .hline(zone.shrink(10.0).x_range(), zone.center().y, trait_);
                }
                let ici = !cherche && catalogue.rubrique == rubrique;
                if ligne_de_rubrique(ui, rubrique.nom(), ici).clicked() {
                    catalogue.rubrique = rubrique;
                    catalogue.recherche.clear();
                    catalogue.focaliser = true;
                }
            }
        });
}

fn ligne_de_rubrique(ui: &mut Ui, nom: &str, ici: bool) -> Response {
    let taille = vec2(ui.available_width(), HAUTEUR_D_UNE_RUBRIQUE);
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, ici, nom));
    let zone = zone.shrink2(vec2(8.0, 0.0));
    if ici {
        ui.painter().rect_filled(zone, 6.0, COULEUR_ACCENT);
    } else if reponse.hovered() {
        let fond = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(zone, 6.0, fond);
    }
    let mut police = TextStyle::Body.resolve(ui.style());
    let couleur = if ici {
        police.family = theme::famille_grasse();
        Color32::BLACK
    } else {
        ui.visuals().text_color()
    };
    ui.painter().text(
        zone.left_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        nom,
        police,
        couleur,
    );
    reponse
}

/// Ce que fait un clic, et de quoi importer un dessin ; vrai pour fermer.
fn pied_de_fenetre(ui: &mut Ui, simulation: &mut Simulation) -> bool {
    let Some(geste) = simulation.catalogue.as_ref().map(|c| c.geste) else {
        return false;
    };
    let effet = match geste {
        Geste::Ajouter if !simulation.reference_connue() => {
            "Un clic choisit le panneau ; vous cliquerez ensuite au sol l'endroit de son pied."
        }
        Geste::Ajouter => {
            "Un clic pose le panneau au bord de la route, à la bonne taille et à la bonne hauteur."
        }
        Geste::Remplacer(_) => "Un clic change le dessin ; l'emplacement et les réglages restent.",
        Geste::Dessous => "Un clic ajoute le panneau sous les autres, sur le même mât.",
    };
    let zone = ui.max_rect().shrink2(vec2(MARGE, 10.0));
    let mut ligne = ui.new_child(
        UiBuilder::new()
            .max_rect(zone)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let ui = &mut ligne;
    let couleur = ui.visuals().text_color();
    let (adresse, svg) = Icone::Importer.source();
    let image = Image::from_bytes(adresse, svg.as_bytes())
        .tint(couleur)
        .fit_to_exact_size(Vec2::splat(16.0));
    let importer = ui.add(Button::image_and_text(image, "Importer un dessin…"));
    let importe = importer
        .on_hover_text(
            "SVG (au 1:5 de préférence), PNG ou JPEG : il est posé comme un nouveau panneau",
        )
        .clicked();
    if importe {
        simulation.demander_un_import();
    }
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add(Label::new(RichText::new(effet).small().weak()).truncate());
    });
    importe
}
