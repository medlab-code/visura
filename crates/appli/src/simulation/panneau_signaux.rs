// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages des panneaux : menu d'ajout, dessins portés par le support, placement, alertes, et affichage des ombres.

use coeur::simulation::alertes::Lieu;
use coeur::simulation::modeles::{Famille, Format, Gamme, Modele};
use coeur::simulation::objets::{Dessin, Objet, Panneau, Repetition};
use coeur::simulation::soleil::Soleil;
use eframe::egui::{Button, ComboBox, RichText, ScrollArea, Slider, Ui};
use interface::theme::nombre;

use crate::boite::fiche::{bouton_icone, gras};
use crate::icones::Icone;
use crate::simulation::import::LARGEURS_IMPORTEES;
use crate::simulation::panneau::{PAS_AU_CENTIMETRE, glissiere_en_metres, vigilance};
use crate::simulation::panneau_amenagement::{SANS_REFERENCE, pourcentage};
use crate::simulation::{DECALAGE_MAX, Simulation};

/// Bornes (m) du niveau de l'accotement : fossé ou talus. Choix de Visura.
const NIVEAUX_DE_L_ACCOTEMENT: [f64; 2] = [-1.5, 1.5];
/// Bornes (m) de la hauteur sous panneau : choix de Visura, au-delà de la règle des 2,30 m.
const HAUTEURS: [f64; 2] = [0.0, 3.0];
/// Bornes (degrés) de la rotation : choix de Visura.
const ROTATIONS: [f64; 2] = [-45.0, 45.0];
/// Exemplaires d'une série, et intervalle (m) : choix de Visura.
const EXEMPLAIRES: [u32; 2] = [2, 30];
const INTERVALLES: [f64; 2] = [1.0, 100.0];
/// Intervalle (m) et nombre proposés pour une série : choix de Visura.
const SERIE_PROPOSEE: Repetition = Repetition {
    nombre: 5,
    intervalle: 10.0,
};
/// Bornes de la luminosité des panneaux (%) : choix de Visura.
const LUMINOSITES: [f32; 2] = [50.0, 150.0];
/// Hauteur (points) des listes de panneaux.
const HAUTEUR_DES_LISTES: f32 = 420.0;
const ETEINDRE_PAR_CIEL_COUVERT: &str = "D'après l'heure de la photo. À éteindre par ciel couvert : les faces sont \
                                         alors éclairées également.";

fn libelle(modele: Modele) -> String {
    let fiche = modele.fiche();
    format!("{} — {}", fiche.code, fiche.nom)
}

/// Nom court d'un dessin : code ou nom du fichier importé.
pub fn nom_du_dessin(simulation: &Simulation, dessin: Dessin) -> String {
    match dessin {
        Dessin::Modele(modele) => modele.fiche().code.to_owned(),
        Dessin::Importe(rang) => simulation
            .importes()
            .get(rang as usize)
            .map_or_else(|| "dessin importé".to_owned(), |d| d.nom.clone()),
    }
}

fn libelle_du_dessin(simulation: &Simulation, dessin: Dessin) -> String {
    match dessin {
        Dessin::Modele(modele) => libelle(modele),
        Dessin::Importe(_) => nom_du_dessin(simulation, dessin),
    }
}

/// « Panneau B14 70 + M9z RAPPEL », précédé d'un repère s'il est en alerte.
pub fn nom_du_panneau(simulation: &Simulation, panneau: &Panneau) -> String {
    let dessins: Vec<String> = panneau
        .dessins
        .iter()
        .flatten()
        .map(|&d| nom_du_dessin(simulation, d))
        .collect();
    let repere = if simulation.alertes_de(panneau).is_empty() {
        ""
    } else {
        "⚠ "
    };
    format!("{repere}Panneau {}", dessins.join(" + "))
}

/// Les modèles d'une famille, et les dessins importés ; le choix.
fn choix_d_un_dessin(
    ui: &mut Ui,
    simulation: &Simulation,
    actuel: Option<Dessin>,
) -> Option<Dessin> {
    let mut choisi = None;
    let importes = (0..simulation.importes().len() as u32).map(Dessin::Importe);
    let familles = Famille::TOUTES.map(|famille| {
        let dessins = Modele::tous()
            .filter(|m| m.fiche().famille == famille)
            .map(Dessin::Modele);
        (famille.nom(), dessins.collect::<Vec<_>>())
    });
    for (famille, dessins) in familles
        .into_iter()
        .chain([("Importés", importes.collect())])
        .filter(|(_, dessins)| !dessins.is_empty())
    {
        ui.label(gras(famille));
        for dessin in dessins {
            let texte = libelle_du_dessin(simulation, dessin);
            if ui.selectable_label(actuel == Some(dessin), texte).clicked() {
                choisi = Some(dessin);
            }
        }
    }
    choisi
}

/// Bouton « Panneau » : un menu par famille, puis l'import.
pub fn ajout(ui: &mut Ui, simulation: &mut Simulation) {
    if !simulation.reference_connue() {
        ui.add_enabled(false, Button::new("Panneau"))
            .on_disabled_hover_text(SANS_REFERENCE);
        return;
    }
    let mut modele_choisi = None;
    let mut importer = false;
    ui.menu_button("Panneau", |ui| {
        for famille in Famille::TOUTES {
            ui.menu_button(famille.nom(), |ui| {
                ScrollArea::vertical()
                    .max_height(HAUTEUR_DES_LISTES)
                    .show(ui, |ui| {
                        for modele in Modele::tous().filter(|m| m.fiche().famille == famille) {
                            if ui.button(libelle(modele)).clicked() {
                                modele_choisi = Some(modele);
                                ui.close();
                            }
                        }
                    });
            });
        }
        ui.separator();
        if ui
            .button("Importer un dessin…")
            .on_hover_text("SVG (au 1:5 de préférence), PNG ou JPEG, pour la séance")
            .clicked()
        {
            importer = true;
            ui.close();
        }
    });
    if let Some(modele) = modele_choisi {
        simulation.ajouter(Objet::Panneau(Panneau {
            dessins: [Some(Dessin::Modele(modele)), None, None],
            ..Panneau::default()
        }));
    }
    if importer {
        simulation.demander_un_import();
    }
}

/// Ce qu'on demande à une ligne « Sur le support ».
enum SurLeSupport {
    Changer(usize, Dessin),
    Oter(usize),
    Ajouter,
}

fn support(ui: &mut Ui, simulation: &Simulation, panneau: &mut Panneau) {
    let mut dessins: Vec<Dessin> = panneau.dessins.iter().flatten().copied().collect();
    let mut demande = None;
    ui.label("Sur le support, de haut en bas");
    for (rang, &dessin) in dessins.iter().enumerate() {
        ui.horizontal(|ui| {
            ComboBox::from_id_salt(("support", rang))
                .selected_text(libelle_du_dessin(simulation, dessin))
                .width((ui.available_width() - 40.0).max(80.0))
                .height(HAUTEUR_DES_LISTES)
                .truncate()
                .show_ui(ui, |ui| {
                    if let Some(choisi) = choix_d_un_dessin(ui, simulation, Some(dessin)) {
                        demande = Some(SurLeSupport::Changer(rang, choisi));
                    }
                });
            if dessins.len() > 1 && bouton_icone(ui, Icone::Supprimer, "Ôter").clicked() {
                demande = Some(SurLeSupport::Oter(rang));
            }
        });
    }
    let place = dessins.len() < panneau.dessins.len() && !dessins.iter().any(|&d| est_cylindre(d));
    if place && ui.button("Ajouter dessous").clicked() {
        demande = Some(SurLeSupport::Ajouter);
    }
    match demande {
        Some(SurLeSupport::Changer(rang, dessin)) => dessins[rang] = dessin,
        Some(SurLeSupport::Oter(rang)) => {
            dessins.remove(rang);
        }
        // Un panonceau de distance, le plus courant sous un autre
        Some(SurLeSupport::Ajouter) => {
            dessins.extend(Modele::par_code("M1 150 m").map(Dessin::Modele));
        }
        None => return,
    }
    // Une balise cylindrique est posée au sol, seule
    if let Some(&cylindre) = dessins.iter().find(|&&d| est_cylindre(d)) {
        dessins = vec![cylindre];
    }
    panneau.dessins = std::array::from_fn(|i| dessins.get(i).copied());
}

fn est_cylindre(dessin: Dessin) -> bool {
    matches!(dessin, Dessin::Modele(m) if m.fiche().format == Format::Cylindre)
}

fn glissiere(ui: &mut Ui, libelle: &str, valeur: &mut f64, [min, max]: [f64; 2], aide: &str) {
    ui.label(libelle).on_hover_text(aide);
    ui.push_id(libelle, |ui| {
        let molette = format!("Molette : {} m par cran", nombre(PAS_AU_CENTIMETRE, 2));
        glissiere_en_metres(ui, valeur, min..=max, PAS_AU_CENTIMETRE, &molette);
    });
}

fn gamme(ui: &mut Ui, gamme: &mut Gamme) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Gamme");
        for choix in Gamme::TOUTES {
            ui.selectable_value(gamme, choix, choix.nom());
        }
    });
}

fn placement(ui: &mut Ui, panneau: &mut Panneau, etendue: Option<[f64; 2]>, cylindre: bool) {
    ui.add_enabled_ui(!cylindre, |ui| gamme(ui, &mut panneau.gamme));
    let decalages = [-DECALAGE_MAX, DECALAGE_MAX];
    glissiere(ui, "Décalage", &mut panneau.decalage, decalages, "Du pied");
    if let Some(bornes) = etendue {
        glissiere(
            ui,
            "Distance",
            &mut panneau.abscisse,
            bornes,
            "Le long de la route",
        );
    }
    ui.add_enabled_ui(!cylindre, |ui| {
        let aide = "Du pied au bas du dernier panneau";
        glissiere(
            ui,
            "Hauteur sous panneau",
            &mut panneau.hauteur,
            HAUTEURS,
            aide,
        );
    });
    glissiere(
        ui,
        "Niveau de l'accotement",
        &mut panneau.pied,
        NIVEAUX_DE_L_ACCOTEMENT,
        "Fossé (négatif) ou talus (positif), par rapport à la chaussée prolongée",
    );
    ui.add_enabled_ui(!cylindre, |ui| {
        ui.label("Rotation vers l'extérieur");
        let [min, max] = ROTATIONS;
        ui.add(
            Slider::new(&mut panneau.rotation, min..=max)
                .step_by(1.0)
                .fixed_decimals(0)
                .suffix("°"),
        );
    });
    ui.add_enabled_ui(!cylindre, |ui| {
        ui.checkbox(
            &mut panneau.retourne,
            "Retourner (lu en venant de l'autre sens)",
        );
    });
}

fn serie(ui: &mut Ui, repetition: &mut Option<Repetition>) {
    let mut en_serie = repetition.is_some();
    if ui.checkbox(&mut en_serie, "En série").changed() {
        *repetition = en_serie.then_some(SERIE_PROPOSEE);
    }
    let Some(serie) = repetition else {
        return;
    };
    let [min, max] = EXEMPLAIRES;
    ui.label("Nombre");
    ui.add(Slider::new(&mut serie.nombre, min..=max));
    let aide = "Entre deux exemplaires, vers l'avant";
    glissiere(ui, "Intervalle", &mut serie.intervalle, INTERVALLES, aide);
}

/// Largeur des dessins importés que porte le panneau.
fn largeurs_importees(ui: &mut Ui, simulation: &mut Simulation, panneau: &Panneau) {
    let rangs = panneau.dessins.iter().flatten().filter_map(|&d| match d {
        Dessin::Importe(rang) => Some(rang as usize),
        Dessin::Modele(_) => None,
    });
    for rang in rangs {
        let Some(dessin) = simulation.importes().get(rang) else {
            continue;
        };
        let (nom, mut largeur) = (dessin.nom.clone(), dessin.taille[0]);
        let avant = largeur;
        ui.push_id(("import", rang), |ui| {
            let aide = "La hauteur suit ; vaut pour tous les panneaux qui le portent";
            let libelle = format!("Largeur de « {nom} »");
            glissiere(ui, &libelle, &mut largeur, LARGEURS_IMPORTEES, aide);
        });
        if largeur != avant {
            simulation.regler_la_largeur_importee(rang, largeur);
        }
    }
}

fn alertes(ui: &mut Ui, simulation: &Simulation, panneau: &Panneau) {
    for alerte in simulation.alertes_de(panneau) {
        vigilance(ui, &format!("{} — {}", alerte.texte, alerte.source));
    }
}

/// Réglages du panneau de rang `rang`.
pub fn reglages(ui: &mut Ui, simulation: &mut Simulation, rang: usize, etendue: Option<[f64; 2]>) {
    let Some(Objet::Panneau(depart)) = simulation.objets().get(rang).map(|pose| pose.objet) else {
        return;
    };
    let mut panneau = depart;
    let cylindre = panneau.dessins[0].is_some_and(est_cylindre);
    support(ui, simulation, &mut panneau);
    placement(ui, &mut panneau, etendue, cylindre);
    serie(ui, &mut panneau.repetition);
    if panneau != depart {
        simulation.changer(rang, Objet::Panneau(panneau));
    }
    largeurs_importees(ui, simulation, &panneau);
    alertes(ui, simulation, &panneau);
}

/// « 43° de haut, au sud-ouest ».
fn texte_du_soleil(soleil: Option<Soleil>) -> String {
    const POINTS: [&str; 8] = [
        "au nord",
        "au nord-est",
        "à l'est",
        "au sud-est",
        "au sud",
        "au sud-ouest",
        "à l'ouest",
        "au nord-ouest",
    ];
    let Some(soleil) = soleil else {
        return "Photo sans date : pas d'ombre".to_owned();
    };
    if soleil.hauteur <= 0.0 {
        return "Soleil : sous l'horizon, pas d'ombre".to_owned();
    }
    let point = POINTS[(soleil.azimut / 45.0).round() as usize % POINTS.len()];
    format!("Soleil : {}° de haut, {point}", nombre(soleil.hauteur, 0))
}

/// Lieu, ombres et luminosité, communs à toutes les photos.
pub fn affichage(ui: &mut Ui, simulation: &mut Simulation) {
    let mut reglages = simulation.affichage();
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut reglages.lieu, Lieu::RaseCampagne, "Rase campagne")
            .on_hover_text("Pour les alertes d'implantation des panneaux");
        ui.selectable_value(&mut reglages.lieu, Lieu::Agglomeration, "Agglomération");
    });
    ui.checkbox(&mut reglages.ombres, "Ombres portées")
        .on_hover_text(ETEINDRE_PAR_CIEL_COUVERT);
    if reglages.ombres {
        pourcentage(ui, "Force des ombres", &mut reglages.force_des_ombres);
    }
    ui.label("Luminosité des panneaux");
    let mut cent = (reglages.luminosite_des_panneaux * 100.0).round();
    let [min, max] = LUMINOSITES;
    let luminosite = Slider::new(&mut cent, min..=max)
        .step_by(1.0)
        .fixed_decimals(0)
        .suffix(" %");
    if ui.add(luminosite).changed() {
        reglages.luminosite_des_panneaux = cent / 100.0;
    }
    ui.label(
        RichText::new(texte_du_soleil(simulation.soleil()))
            .small()
            .weak(),
    );
    if reglages != simulation.affichage() {
        simulation.regler_l_affichage(reglages);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::scene;

    #[test]
    fn le_soleil_se_dit_en_une_ligne() {
        let soleil = Soleil {
            azimut: 230.0,
            hauteur: 43.2,
        };
        assert_eq!(
            texte_du_soleil(Some(soleil)),
            "Soleil : 43° de haut, au sud-ouest"
        );
        assert!(texte_du_soleil(None).contains("sans date"));
    }

    #[test]
    fn les_reglages_d_un_panneau_s_affichent_sans_le_changer() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        let avant = simulation.objets()[0];
        let contexte = eframe::egui::Context::default();
        contexte
            .run_ui(Default::default(), |ui| {
                crate::simulation::panneau_amenagement::afficher(ui, &mut simulation);
            })
            .textures_delta
            .clear();
        assert_eq!(simulation.objets()[0], avant);
    }
}
