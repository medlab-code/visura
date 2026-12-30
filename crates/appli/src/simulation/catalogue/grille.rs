// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La grille du catalogue : des sections de cartes à vignette. Seules les cartes à l'écran font la leur.

use coeur::simulation::objets::Dessin;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Color32, CornerRadius, FontId, Rect, Response, Role, ScrollArea, Sense, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use interface::theme::{self, COULEUR_ACCENT};

use super::{Carte, Choix};
use crate::boite::fiche::gras;
use crate::simulation::Simulation;
use crate::simulation::vignettes::{self, Cle};

pub const TAILLE_DE_CARTE: Vec2 = vec2(136.0, 148.0);
const TAILLE_DE_VIGNETTE: Vec2 = vec2(104.0, 72.0);
const ECART: f32 = 9.0;
const MARGE: f32 = 16.0;
const RAYON: u8 = 8;

/// La grille ; la carte cliquée.
pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) -> Option<Choix> {
    let sections = simulation.sections();
    let catalogue = simulation.catalogue.as_ref()?;
    let actuel = catalogue.actuel().map(Some);
    let recherche = catalogue.recherche.trim().to_owned();
    let cle = (catalogue.rubrique, recherche.is_empty());
    if !recherche.is_empty() && sections.iter().all(|s| s.cartes.is_empty()) {
        sans_reponse(ui, &recherche);
        return None;
    }
    let mut choisi = None;
    // Entrée prendra la première réponse qu'on peut prendre
    let mut a_marquer = !recherche.is_empty();
    ScrollArea::vertical()
        .id_salt(("catalogue", cle))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(ECART);
            let largeur = ui.available_width() - 2.0 * MARGE;
            let par_rang = (((largeur + ECART) / (TAILLE_DE_CARTE.x + ECART)) as usize).max(1);
            ui.add_space(MARGE - ECART);
            for section in &sections {
                if section.cartes.is_empty() {
                    continue;
                }
                if let Some(titre) = section.titre {
                    ui.horizontal(|ui| {
                        ui.add_space(MARGE - ECART);
                        ui.label(gras(titre));
                    });
                }
                for rang in section.cartes.chunks(par_rang) {
                    ui.horizontal(|ui| {
                        ui.add_space(MARGE - ECART);
                        for carte in rang {
                            let marquee = a_marquer && carte.raison.is_none();
                            a_marquer &= !marquee;
                            let encadree = actuel.is_some_and(|a| a == dessin_de(carte.choix));
                            let etat = (encadree, marquee);
                            if afficher_la_carte(ui, simulation, carte, etat).clicked()
                                && carte.raison.is_none()
                            {
                                choisi = Some(carte.choix);
                            }
                        }
                    });
                }
                ui.add_space(4.0);
            }
        });
    choisi
}

/// Le dessin d'une carte, s'il existe déjà.
fn dessin_de(choix: Choix) -> Option<Dessin> {
    match choix {
        Choix::Modele(modele) => Some(Dessin::Modele(modele)),
        Choix::Dessin(dessin) => Some(dessin),
        Choix::Texte(_) => None,
    }
}

fn sans_reponse(ui: &mut Ui, recherche: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.label(gras(&format!("Aucun panneau ne correspond à « {recherche} »")));
        theme::note(
            ui,
            "Un panneau qui manque au catalogue s'ajoute avec « Importer un dessin… », en bas à droite.",
        );
    });
}

/// Vignette, code et nom ; `(encadree, marquee)` : le dessin actuel, et la réponse qu'Entrée prendra.
fn afficher_la_carte(
    ui: &mut Ui,
    simulation: &mut Simulation,
    carte: &Carte,
    (encadree, marquee): (bool, bool),
) -> Response {
    let actif = carte.raison.is_none();
    let sens = if actif {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (zone, reponse) = ui.allocate_exact_size(TAILLE_DE_CARTE, sens);
    reponse.widget_info(|| WidgetInfo::labeled(Role::Button, actif, &carte.entier));
    #[cfg(test)]
    tests::noter(ui, zone);
    if !ui.is_rect_visible(zone) {
        return reponse;
    }
    let visuels = ui.visuals();
    let survolee = actif && (reponse.hovered() || marquee);
    let fond = if survolee {
        visuels.widgets.hovered.weak_bg_fill
    } else {
        visuels.faint_bg_color
    };
    let (fond, trait_) = if encadree {
        (
            fond.lerp_to_gamma(COULEUR_ACCENT, 0.12),
            Stroke::new(1.5, COULEUR_ACCENT),
        )
    } else {
        (fond, Stroke::NONE)
    };
    let texte = if actif {
        visuels.text_color()
    } else {
        visuels.weak_text_color()
    };
    let attenue = visuels.weak_text_color();
    let voile = visuels.window_fill;
    ui.painter().rect(
        zone,
        CornerRadius::same(RAYON),
        fond,
        trait_,
        StrokeKind::Inside,
    );
    let image = Rect::from_min_size(
        pos2(
            zone.center().x - TAILLE_DE_VIGNETTE.x / 2.0,
            zone.top() + 12.0,
        ),
        TAILLE_DE_VIGNETTE,
    );
    let cle = match carte.choix {
        Choix::Modele(modele) => Cle::Dessin(Dessin::Modele(modele)),
        Choix::Texte(rang) => Cle::Depart(rang),
        Choix::Dessin(dessin) => Cle::Dessin(dessin),
    };
    vignettes::peindre_sans_a_coup(ui, simulation, cle, image);
    if !actif {
        let efface = Color32::from_rgba_unmultiplied(voile.r(), voile.g(), voile.b(), 180);
        ui.painter().rect_filled(image, 0.0, efface);
    }
    let mut police = TextStyle::Body.resolve(ui.style());
    police.family = theme::famille_grasse();
    let haut = image.bottom() + 8.0;
    ecrire(ui, &carte.code, police, texte, (zone, haut), 1);
    let police = TextStyle::Small.resolve(ui.style());
    ecrire(ui, &carte.nom, police, attenue, (zone, haut + 19.0), 2);
    match carte.raison {
        Some(raison) => reponse.on_hover_text(format!("{}\n{raison}", carte.entier)),
        None => reponse.on_hover_text(&carte.entier),
    }
}

/// Un texte centré, coupé au-delà de `rangs` lignes.
fn ecrire(
    ui: &Ui,
    texte: &str,
    police: FontId,
    couleur: Color32,
    (zone, haut): (Rect, f32),
    rangs: usize,
) {
    let mut mise = LayoutJob::simple(texte.to_owned(), police, couleur, zone.width() - 8.0);
    mise.halign = Align::Center;
    mise.wrap.max_rows = rangs;
    mise.wrap.break_anywhere = rangs == 1;
    let galley = ui.painter().layout_job(mise);
    ui.painter()
        .galley(pos2(zone.center().x, haut), galley, couleur);
}

#[cfg(test)]
pub mod tests {
    use eframe::egui::{Id, Rect, Ui};

    fn id() -> Id {
        Id::unique("catalogue : cartes posées")
    }

    /// Retient les cartes posées à cette image, avec la zone où elles sont vues.
    pub fn noter(ui: &Ui, carte: Rect) {
        let vue = ui.clip_rect();
        let image = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|d| {
            let notees = d.get_temp_mut_or_default::<(u64, Vec<(Rect, Rect)>)>(id());
            if notees.0 != image {
                *notees = (image, Vec::new());
            }
            notees.1.push((carte, vue));
        });
    }

    pub fn cartes(contexte: &eframe::egui::Context) -> Vec<(Rect, Rect)> {
        contexte
            .data(|d| d.get_temp::<(u64, Vec<(Rect, Rect)>)>(id()))
            .map_or_else(Vec::new, |n| n.1)
    }
}
