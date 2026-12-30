// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Le panneau des réglages de la simulation : en-tête et étapes fixes, contenu de l'étape, pied fixe. Fiche de l'onglet
//! « Simulation », et panneau flottant en plein écran (`docs/SIMULATION.md` § 4).

use eframe::egui::containers::menu::{MenuButton, MenuConfig};
use eframe::egui::{
    Align, Align2, Context, FontId, Id, Layout, PopupCloseBehavior, Rect, Role, ScrollArea, Sense,
    TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use interface::theme::{self, COULEUR_ACCENT};

use crate::boite::fiche::{bouton_icone, gras};
use crate::icones::Icone;
use crate::simulation::Simulation;
use crate::simulation::etape::Etape;
use crate::simulation::panneau_composants::{
    bouton_large, noter_le_defilement, pastille, vigilance,
};
use crate::simulation::{
    panneau_amenagement, panneau_caler, panneau_images, panneau_objet, panneau_presenter,
    panneau_retoucher, panneau_vues,
};

/// Marge (points) du panneau flottant.
pub const MARGE: i8 = 12;
/// Largeur (points) du contenu du panneau flottant, et sa largeur sur un écran étroit : avec les marges, environ 372 et
/// 340 points.
const LARGEUR: f32 = 346.0;
const LARGEUR_ETROITE: f32 = 314.0;
/// Largeur (points) de la fenêtre sous laquelle l'écran est étroit.
const ECRAN_ETROIT: f32 = 1400.0;
const HAUTEUR_DES_ETAPES: f32 = 46.0;
/// Hauteur (points) la plus petite du contenu qui défile.
const HAUTEUR_MIN_DU_CONTENU: f32 = 80.0;

/// Largeur du contenu du panneau flottant dans cette fenêtre.
pub fn largeur(contexte: &Context) -> f32 {
    if contexte.content_rect().width() < ECRAN_ETROIT {
        LARGEUR_ETROITE
    } else {
        LARGEUR
    }
}

/// `hauteur_max` : celle du panneau flottant, où seul le contenu défile ; `None` : la boîte, qui défile elle-même.
pub fn afficher(ui: &mut Ui, simulation: &mut Simulation, hauteur_max: Option<f32>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    let haut = ui.cursor().top();
    en_tete(ui, simulation);
    if simulation.replie {
        return;
    }
    // La file change de vue : le panneau reste en place, grisé, avec son avancement
    let en_file = simulation.export.en_file();
    if !en_file && !simulation.photo_possible() {
        ui.label("La simulation demande une photo à 360° qui a son cap");
        return;
    }
    ui.add_enabled_ui(!en_file, |ui| etapes(ui, simulation));
    ui.separator();
    let Some(hauteur_max) = hauteur_max else {
        ui.add_enabled_ui(!en_file, |ui| contenu(ui, simulation));
        pied(ui, simulation);
        return;
    };
    // La hauteur du pied, que rien ne dit d'avance, est celle de l'image précédente
    let id = Id::unique("simulation : hauteur du pied");
    let du_pied = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    // L'espacement sous le contenu n'est compté ni avec l'en-tête ni avec le pied
    let pris = ui.cursor().top() - haut + du_pied + ui.spacing().item_spacing.y;
    let libre = (hauteur_max - pris).max(HAUTEUR_MIN_DU_CONTENU);
    // Chaque page repart de son début
    ScrollArea::vertical()
        .id_salt((simulation.etape(), simulation.objet_en_page()))
        .max_height(libre)
        .min_scrolled_height(libre)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_enabled_ui(!en_file, |ui| contenu(ui, simulation));
        });
    let avant = ui.cursor().top();
    pied(ui, simulation);
    let mesure = ui.cursor().top() - avant;
    if (mesure - du_pied).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, mesure));
        ui.ctx().request_repaint();
    }
}

fn en_tete(ui: &mut Ui, simulation: &mut Simulation) {
    ui.horizontal(|ui| {
        Icone::Crayon.afficher(ui, theme::bleu_texte(ui));
        ui.label(gras("Simulation"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (icone, infobulle) = if simulation.replie {
                (Icone::Deplier, "Déplier le panneau")
            } else {
                (Icone::Replier, "Replier le panneau")
            };
            if bouton_icone(ui, icone, infobulle).clicked() {
                simulation.replie = !simulation.replie;
            }
            menu_des_vues(ui, simulation);
        });
    });
}

/// « Vue 2 sur 2 » ; rien tant que le projet n'est vu que d'une photo.
fn menu_des_vues(ui: &mut Ui, simulation: &mut Simulation) {
    let vues = simulation.vues_de_l_amenagement();
    if vues.len() < 2 {
        return;
    }
    let ici = simulation.photo_affichee();
    let Some(rang) = vues.iter().position(|v| Some(&v.photo) == ici.as_ref()) else {
        return;
    };
    let titre = format!("Vue {} sur {} ▾", rang + 1, vues.len());
    // La glissière du décalage ne doit pas refermer le menu
    let ouvert = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    MenuButton::new(titre).config(ouvert).ui(ui, |ui| {
        panneau_vues::menu(ui, simulation, &vues);
    });
}

/// La rangée des quatre étapes, numérotées, cochées quand elles ont de quoi servir à la suivante.
fn etapes(ui: &mut Ui, simulation: &mut Simulation) {
    let courante = simulation.etape();
    let largeur = ui.available_width() / Etape::TOUTES.len() as f32;
    let mut choisie = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (rang, etape) in Etape::TOUTES.into_iter().enumerate() {
            let taille = vec2(largeur, HAUTEUR_DES_ETAPES);
            let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
            let ici = etape == courante;
            let faite = !ici && simulation.etape_faite(etape);
            reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, ici, etape.nom()));
            if reponse.clicked() {
                choisie = Some(etape);
            }
            if reponse.hovered() {
                let fond = ui.visuals().widgets.hovered.weak_bg_fill;
                ui.painter().rect_filled(zone, 6.0, fond);
            }
            let centre = pos2(zone.center().x, zone.top() + 12.0);
            pastille(ui, centre, rang + 1, faite, ici);
            let couleur = if ici {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            let taille_du_texte = TextStyle::Body.resolve(ui.style()).size - 0.5;
            let famille = if ici {
                theme::famille_grasse()
            } else {
                TextStyle::Body.resolve(ui.style()).family
            };
            ui.painter().text(
                pos2(zone.center().x, zone.bottom() - 6.0),
                Align2::CENTER_BOTTOM,
                etape.nom(),
                FontId::new(taille_du_texte, famille),
                couleur,
            );
            if ici {
                let bas = Rect::from_min_max(
                    pos2(zone.left() + 4.0, zone.bottom() - 3.0),
                    zone.right_bottom() - vec2(4.0, 0.0),
                );
                ui.painter().rect_filled(bas, 1.0, COULEUR_ACCENT);
            }
        }
    });
    if let Some(etape) = choisie {
        simulation.aller_a(etape);
    }
}

fn contenu(ui: &mut Ui, simulation: &mut Simulation) {
    if let Some(avertissement) = simulation.avertissement_de_seance() {
        vigilance(ui, avertissement);
    }
    panneau_vues::en_haut(ui, simulation);
    if simulation.objet_en_page().is_some() {
        panneau_objet::afficher(ui, simulation);
    } else {
        match simulation.etape() {
            Etape::Caler => panneau_caler::afficher(ui, simulation),
            Etape::Retoucher => panneau_retoucher::afficher(ui, simulation),
            Etape::Amenager => panneau_amenagement::afficher(ui, simulation),
            Etape::Presenter => panneau_presenter::afficher(ui, simulation),
        }
    }
    noter_le_defilement(ui);
}

/// Points à vérifier et action suivante ; sur la page d'un objet, ses alertes (sans décaler les réglages au-dessus).
fn pied(ui: &mut Ui, simulation: &mut Simulation) {
    if simulation.export.en_file() {
        ui.separator();
        panneau_images::avancement(ui, simulation);
        return;
    }
    if let Some(rang) = simulation.objet_en_page() {
        if !simulation.alertes_de_l_objet(rang).is_empty() {
            ui.separator();
            panneau_objet::alertes(ui, simulation, rang);
        }
        return;
    }
    ui.separator();
    points_a_verifier(ui, simulation);
    match simulation.etape().suivante() {
        Some(suivante) => {
            // Une seule action bleue : celle qui termine la tâche en cours, sinon celle-ci
            let principal = !simulation.trace_en_cours();
            let texte = format!("{}  >", suivante.invitation());
            if bouton_large(ui, &texte, principal).clicked() {
                simulation.aller_a(suivante);
            }
        }
        None => panneau_images::pied(ui, simulation),
    }
}

fn points_a_verifier(ui: &mut Ui, simulation: &mut Simulation) {
    let points = simulation.points_a_verifier();
    if points == 0 {
        return;
    }
    ui.horizontal(|ui| {
        theme::icone_attention(ui, 14.0);
        let pluriel = if points > 1 { "s" } else { "" };
        ui.label(format!("{points} point{pluriel} à vérifier"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Voir").clicked() {
                simulation.voir_le_premier_point();
            }
        });
    });
}

#[cfg(test)]
mod tests;
