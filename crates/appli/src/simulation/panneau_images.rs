// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! « Images à enregistrer » de l'étape « Présenter » : les vues en vignettes à cocher, les images de chacune, leur
//! taille ; au pied, le bouton, le dossier et l'avancement.

use eframe::egui::{
    Align, Align2, Color32, FontId, Label, Layout, Rect, Response, RichText, Role, ScrollArea,
    Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use interface::theme::{self, COULEUR_ACCENT, COULEUR_DANGER, selecteur_segmente};

use crate::simulation::Simulation;
use crate::simulation::export::{Taille, VueAEnregistrer, chemin_court};
use crate::simulation::panneau_composants::{aide, bouton_large, titre};

const CONSEIL_DU_VEHICULE: &str =
    "Masquez le véhicule pour effacer et peindre jusqu'en bas de l'image";
/// Largeur (points) du panneau sous laquelle le choix de la taille s'abrège.
const LARGEUR_ETROITE: f32 = 330.0;
/// Hauteur d'une vignette, en part de sa largeur.
const PROPORTION: f32 = 0.56;
/// Rangées de vignettes montrées avant que la liste défile.
const RANGEES: f32 = 2.0;
/// Côté (points) de la case à cocher d'une vignette.
const CASE: f32 = 18.0;
/// Morceau de la vignette à 360° montré : devant le véhicule, là où est le projet.
const CENTRE_DE_LA_PHOTO: Rect = Rect::from_min_max(pos2(0.34, 0.34), pos2(0.66, 0.70));
const FOND_DU_NOM: Color32 = Color32::from_black_alpha(170);
const VOILE_D_UNE_VUE_GRISEE: Color32 = Color32::from_black_alpha(130);

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    titre(ui, "Images à enregistrer");
    vignettes(ui, simulation);
    let choix = &mut simulation.export.images;
    ui.checkbox(&mut choix.avant, "Avant");
    ui.checkbox(&mut choix.apres, "Après");
    ui.checkbox(&mut choix.cote_a_cote, "Les deux côte à côte");
    // Étroit, les dimensions ne sont dites qu'en infobulle
    let etroit = ui.available_width() < LARGEUR_ETROITE;
    let textes = Taille::TOUTES.map(|taille| {
        let usage = match taille {
            Taille::Hd => "Écran",
            Taille::Uhd => "Impression",
        };
        let dimensions = taille.nom();
        let libelle = if etroit {
            usage.to_owned()
        } else {
            format!("{usage} {dimensions}")
        };
        (taille, libelle, dimensions)
    });
    let options = textes
        .each_ref()
        .map(|(taille, libelle, aide)| (*taille, libelle.as_str(), aide.as_str()));
    selecteur_segmente(ui, &mut simulation.export.taille, &options);
    aide(
        ui,
        "La mention « Simulation, image retouchée » et l'origine de la photo sont toujours inscrites.",
    );
    if simulation
        .export
        .situation
        .is_some_and(|s| s.vehicule_a_masquer)
    {
        aide(ui, CONSEIL_DU_VEHICULE);
    }
}

fn vignettes(ui: &mut Ui, simulation: &mut Simulation) {
    let vues = simulation.vues_a_enregistrer();
    let ecart = ui.spacing().item_spacing.x;
    let largeur = ((ui.available_width() - ecart) / 2.0).floor();
    let hauteur = (largeur * PROPORTION).round();
    let rangees = |ui: &mut Ui, simulation: &mut Simulation| {
        for paire in vues.chunks(2) {
            ui.horizontal(|ui| {
                for vue in paire {
                    vignette(ui, simulation, vue, vec2(largeur, hauteur));
                }
            });
        }
    };
    if vues.len() as f32 > 2.0 * RANGEES {
        // Un tiers de rangée de plus dit qu'il y en a d'autres
        let max = hauteur * (RANGEES + 0.35) + RANGEES * ui.spacing().item_spacing.y;
        ScrollArea::vertical()
            .id_salt("vues à enregistrer")
            .max_height(max)
            .show(ui, |ui| rangees(ui, simulation));
    } else {
        rangees(ui, simulation);
    }
}

fn nom_de_la_vue(vue: &VueAEnregistrer) -> String {
    let affichee = if vue.affichee { ", affichée" } else { "" };
    format!("Vue {}{affichee}", vue.vue.numero)
}

fn vignette(ui: &mut Ui, simulation: &mut Simulation, vue: &VueAEnregistrer, taille: Vec2) {
    let possible = vue.raison.is_none();
    let cochee = possible && !simulation.export.decochees.contains(&vue.vue.photo);
    let sens = if possible {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (zone, reponse) = ui.allocate_exact_size(taille, sens);
    let nom = nom_de_la_vue(vue);
    reponse.widget_info(|| WidgetInfo::selected(Role::CheckBox, possible, cochee, &nom));
    peindre(ui, simulation, vue, zone, cochee);
    let reponse: Response = match vue.raison {
        Some(raison) => reponse.on_hover_text(raison),
        None => reponse,
    };
    if reponse.clicked() {
        let decochees = &mut simulation.export.decochees;
        if !decochees.remove(&vue.vue.photo) {
            decochees.insert(vue.vue.photo.clone());
        }
    }
}

fn peindre(ui: &Ui, simulation: &Simulation, vue: &VueAEnregistrer, zone: Rect, cochee: bool) {
    let peintre = ui.painter_at(zone);
    peintre.rect_filled(zone, 6.0, ui.visuals().faint_bg_color);
    let police = TextStyle::Small.resolve(ui.style());
    match simulation.export.vignettes.get(&vue.vue.photo) {
        Some(texture) => {
            peintre.image(texture.id(), zone, CENTRE_DE_LA_PHOTO, Color32::WHITE);
        }
        None => {
            peintre.text(
                zone.center(),
                Align2::CENTER_CENTER,
                format!("Vue {}", vue.vue.numero),
                FontId::new(police.size + 2.0, theme::famille_grasse()),
                ui.visuals().weak_text_color(),
            );
        }
    }
    let nom = match vue.raison {
        Some(_) => format!("Vue {} : rien à montrer", vue.vue.numero),
        None => nom_de_la_vue(vue),
    };
    if !cochee && vue.raison.is_some() {
        peintre.rect_filled(zone, 6.0, VOILE_D_UNE_VUE_GRISEE);
    }
    let bandeau = Rect::from_min_max(pos2(zone.left(), zone.bottom() - 18.0), zone.right_bottom());
    peintre.rect_filled(bandeau, 0.0, FOND_DU_NOM);
    peintre.text(
        bandeau.left_center() + vec2(6.0, 0.0),
        Align2::LEFT_CENTER,
        nom,
        police,
        Color32::WHITE,
    );
    if vue.raison.is_none() {
        case_a_cocher(ui, zone, cochee);
    }
    let trait_ = if cochee {
        Stroke::new(2.0, COULEUR_ACCENT)
    } else {
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
    };
    ui.painter()
        .rect_stroke(zone, 6.0, trait_, StrokeKind::Inside);
}

fn case_a_cocher(ui: &Ui, zone: Rect, cochee: bool) {
    let case = Rect::from_min_size(zone.min + vec2(6.0, 6.0), vec2(CASE, CASE));
    let fond = if cochee { COULEUR_ACCENT } else { FOND_DU_NOM };
    let peintre = ui.painter();
    peintre.rect_filled(case, 4.0, fond);
    peintre.rect_stroke(
        case,
        4.0,
        Stroke::new(1.0, Color32::WHITE),
        StrokeKind::Inside,
    );
    if cochee {
        let trait_ = Stroke::new(2.0, Color32::BLACK);
        let point = |x: f32, y: f32| case.min + vec2(x * CASE, y * CASE);
        peintre.line_segment([point(0.22, 0.52), point(0.42, 0.72)], trait_);
        peintre.line_segment([point(0.42, 0.72), point(0.78, 0.3)], trait_);
    }
}

/// Le bouton du pied, le dossier, et ce que dit la dernière file.
pub fn pied(ui: &mut Ui, simulation: &mut Simulation) {
    message(ui, simulation);
    let proposees = simulation
        .vues_a_enregistrer()
        .iter()
        .filter(|v| v.raison.is_none())
        .count();
    let cochees = simulation.vues_cochees().len();
    let raison = simulation
        .export
        .raison_de_l_interdiction(proposees, cochees);
    let principal = raison.is_none();
    let texte = texte_du_bouton(cochees * simulation.export.images.nombre());
    let mut reponse = ui
        .add_enabled_ui(principal, |ui| bouton_large(ui, &texte, principal))
        .inner;
    if let Some(raison) = raison {
        reponse = reponse.on_disabled_hover_text(raison);
    }
    if reponse.clicked() {
        simulation.export.demander();
        ui.ctx().request_repaint();
    }
    // Un bouton grisé se dit survolé aussi.
    if reponse.enabled() && reponse.hovered() {
        let image = ui.ctx().cumulative_pass_nr();
        if !simulation.export.cadre_a_montrer(image) {
            ui.ctx().request_repaint();
        }
        simulation.export.noter_le_survol(image);
    }
    dossier(ui, simulation);
}

fn texte_du_bouton(nombre: usize) -> String {
    match nombre {
        0 => "Enregistrer les images".to_owned(),
        1 => "Enregistrer l'image".to_owned(),
        n => format!("Enregistrer les {n} images"),
    }
}

fn dossier(ui: &mut Ui, simulation: &mut Simulation) {
    let dossier = simulation.export.dossier_des_images();
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Changer…").clicked() {
                simulation.export.changer_de_dossier(ui.ctx());
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (court, entier) = match &dossier {
                    Ok(chemin) => (chemin_court(chemin), chemin.display().to_string()),
                    Err(erreur) => ("Dossier introuvable".to_owned(), erreur.clone()),
                };
                ui.add(Label::new(RichText::new(court).weak()).truncate())
                    .on_hover_text(entier);
            });
        });
    });
}

fn message(ui: &mut Ui, simulation: &Simulation) {
    if simulation.export.en_ecriture() {
        ui.label("Écriture des images…");
        return;
    }
    let Some(issue) = simulation.export.issue() else {
        return;
    };
    let couleur = issue
        .erreur
        .then(|| theme::texte_colore(ui, COULEUR_DANGER));
    let mut texte = RichText::new(&issue.texte).small();
    if let Some(couleur) = couleur {
        texte = texte.color(couleur);
    }
    // Sélectionnable : le chemin se copie.
    ui.add(Label::new(texte).selectable(true).wrap());
    if let Some(dossier) = &issue.dossier {
        crate::enregistrer_sous::lien_ouvrir_dossier(ui, dossier);
    }
}

/// Pendant la file : où elle en est, et « Annuler », seul bouton qui agisse alors.
pub fn avancement(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(simulation.export.avancement());
    let reponse = bouton_large(ui, "Annuler", false).on_hover_text("Ou la touche Échap");
    simulation.export.bouton_annuler = Some(reponse.rect);
    if reponse.clicked() {
        simulation.export.annuler();
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_bouton_compte_les_images() {
        assert_eq!(texte_du_bouton(6), "Enregistrer les 6 images");
        assert_eq!(texte_du_bouton(1), "Enregistrer l'image");
        assert_eq!(texte_du_bouton(0), "Enregistrer les images");
    }
}
