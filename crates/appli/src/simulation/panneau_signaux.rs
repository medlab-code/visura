// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux posés : page d'un panneau (dessins du mât, emplacement, taille, réglages fins).

use coeur::simulation::modeles::{Format, Gamme, Modele};
use coeur::simulation::objets::{
    AuCarrefour, Dessin, NombreDeMats, Objet, Panneau, Repetition, SectionDeMat, TypeSupport,
};
use eframe::egui::{Align, Button, Frame, Label, Layout, Sense, Slider, Ui, vec2};
use interface::theme::{nombre, selecteur_segmente};

use crate::boite::fiche::{bouton_icone, gras};
use crate::icones::Icone;
use crate::simulation::catalogue::Geste;
use crate::simulation::import::LARGEURS_IMPORTEES;
use crate::simulation::panneau_composants::{
    PAS_AU_CENTIMETRE, aide, glissiere, glissiere_a_la_molette, glissiere_en_metres, reglages_fins,
    titre,
};
use crate::simulation::panneau_objet::{alertes, devant_la_camera, distance_au_bord};
use crate::simulation::{Simulation, panneau_texte, vignettes};

/// Bornes (m) du niveau de l'accotement : fossé ou talus. Choix de Visura.
const NIVEAUX_DE_L_ACCOTEMENT: [f64; 2] = [-1.5, 1.5];
/// Bornes (m) de la hauteur sous panneau : choix de Visura, au-delà de la règle des 2,30 m.
const HAUTEURS: [f64; 2] = [0.0, 3.0];
/// Bornes (degrés) de la rotation : choix de Visura.
const ROTATIONS: [f64; 2] = [-45.0, 45.0];
/// Bornes (degrés) de l'inclinaison : choix de Visura.
const INCLINAISONS: [f64; 2] = [-10.0, 10.0];
/// Bornes (%) de la proportion de l'ensemble : choix de Visura.
const PROPORTIONS: [f64; 2] = [-50.0, 50.0];
/// Degrés sous lesquels un panneau au carrefour fait face.
const EN_FACE: f64 = 0.5;
/// Exemplaires d'une série, et intervalle (m) : choix de Visura.
const EXEMPLAIRES: [u32; 2] = [2, 30];
const INTERVALLES: [f64; 2] = [1.0, 100.0];
/// Intervalle (m) et nombre proposés pour une série : choix de Visura.
const SERIE_PROPOSEE: Repetition = Repetition {
    nombre: 5,
    intervalle: 10.0,
};
const COTE_DE_LA_VIGNETTE: f32 = 56.0;
const COTE_DE_LA_PETITE_VIGNETTE: f32 = 32.0;
/// Place (points) du bouton « Autre » à côté des trois gammes courantes.
const LARGEUR_D_AUTRE: f32 = 80.0;
const BALISE_SANS_GAMME: &str =
    "Une balise cylindrique ne se règle pas en gamme, en hauteur ni en rotation";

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

/// « B14 70 + M9z RAPPEL », ou le code et le nom d'un panneau seul.
pub fn nom_du_panneau(simulation: &Simulation, panneau: &Panneau) -> String {
    let dessins: Vec<Dessin> = panneau.dessins.iter().flatten().copied().collect();
    match dessins[..] {
        [seul] => libelle_du_dessin(simulation, seul).replacen(" — ", " ", 1),
        _ => {
            let noms: Vec<String> = dessins
                .iter()
                .map(|&d| nom_du_dessin(simulation, d))
                .collect();
            noms.join(" + ")
        }
    }
}

pub fn est_cylindre(dessin: Dessin) -> bool {
    matches!(dessin, Dessin::Modele(m) if m.fiche().format == Format::Cylindre)
}

/// La page du panneau de rang `rang`.
pub fn page(ui: &mut Ui, simulation: &mut Simulation, rang: usize) {
    // Avant de lire le panneau : la saisie change le dessin qu'il porte
    let a_saisir = panneau_texte::edition(ui, simulation, rang);
    let Some(Objet::Panneau(depart)) = simulation.objets().get(rang).map(|pose| pose.objet) else {
        return;
    };
    let mut panneau = depart;
    let cylindre = panneau.dessins[0].is_some_and(est_cylindre);
    let a_texte = panneau
        .dessins
        .iter()
        .flatten()
        .all(|&d| panneau_texte::est_a_texte(simulation, d));
    // Sous le dessin en grand, « Changer… » vaut pour le texte choisi : un premier dessin sans texte garde le sien
    let premier_a_texte =
        panneau.dessins[0].is_some_and(|d| panneau_texte::est_a_texte(simulation, d));
    if !a_saisir || !premier_a_texte {
        en_tete(ui, simulation, &panneau);
    }
    alertes(ui, simulation, rang);
    // Une correction d'alerte vient de changer le panneau : la page repart de lui à l'image suivante
    if simulation.objets()[rang].objet != Objet::Panneau(depart) {
        return;
    }
    let etendue = simulation
        .calcul()
        .and_then(|calcul| calcul.etendue())
        .map(|(premier, dernier)| [premier.floor(), dernier.ceil()]);
    let cote = simulation.cote_de_la_chaussee();
    titre(ui, "Emplacement");
    let avant_le_choix = panneau.carrefour.is_some();
    if let Some(au_carrefour) = choix_de_l_emplacement(ui, simulation, avant_le_choix) {
        simulation.placer_au_carrefour(rang, au_carrefour);
        return;
    }
    if let Some(carrefour) = &mut panneau.carrefour {
        au_carrefour(ui, simulation, rang, carrefour);
    } else {
        let au_dela = "vers la chaussée et au-delà";
        distance_au_bord(ui, &mut panneau.decalage, -cote, au_dela);
        devant_la_camera(ui, &mut panneau.abscisse, etendue);
    }
    let [min, max] = INCLINAISONS;
    glissiere_a_la_molette(
        ui,
        "inclinaison",
        "Penché à gauche (−) ou à droite (+)",
        &mut panneau.inclinaison,
        min..=max,
        (0.1, 1, "°"),
        "Redresse à l'œil un panneau qui paraît de travers. Molette : 0,1° par cran",
    );
    let mut pourcent = (panneau.echelle - 1.0) * 100.0;
    if glissiere_a_la_molette(
        ui,
        "proportion",
        "Proportion de l'ensemble",
        &mut pourcent,
        PROPORTIONS[0]..=PROPORTIONS[1],
        (1.0, 0, " %"),
        "Ajuste la taille de l'ensemble (panneau et mât) en pourcentage. Molette : 1 % par cran",
    ) {
        panneau.echelle = (1.0 + pourcent / 100.0).clamp(0.5, 1.5);
    }
    // La taille d'un panneau à texte vient de la hauteur de ses lettres, sous « Réglages fins »
    if !a_texte {
        taille(
            ui,
            &mut panneau.gamme,
            cylindre.then_some(BALISE_SANS_GAMME),
        );
    }
    support(ui, simulation, &mut panneau);
    largeurs_importees(ui, simulation, &panneau);
    let supports = simulation.supports_importes();
    let type_support = panneau
        .dessins
        .iter()
        .flatten()
        .filter_map(|&d| match d {
            Dessin::Modele(_) => Some(TypeSupport::Sp),
            Dessin::Importe(rang) => supports.get(rang as usize).copied(),
        })
        .max()
        .unwrap_or(TypeSupport::Sp);
    if panneau.section_de_mat != SectionDeMat::Auto
        && !type_support.sections().contains(&panneau.section_de_mat)
    {
        panneau.section_de_mat = SectionDeMat::Auto;
    }
    let lettres = panneau_texte::lettres(simulation, rang);
    let resume = resume_des_reglages_fins(&panneau, lettres.as_deref());
    reglages_fins(ui, "fins du panneau", &resume, |ui| {
        panneau_texte::choix_de_la_hauteur(ui, simulation, rang);
        reglages_secondaires(ui, &mut panneau, cylindre, type_support);
    });
    if panneau != depart {
        simulation.changer(rang, Objet::Panneau(panneau));
    }
}

/// « Le long de la route » ou « Au carrefour » ; le choix s'il change.
fn choix_de_l_emplacement(
    ui: &mut Ui,
    simulation: &Simulation,
    au_carrefour: bool,
) -> Option<bool> {
    let mut choisi = au_carrefour;
    if simulation.reference_connue() {
        let cases = [
            (
                false,
                "Le long de la route",
                "Au bord de la chaussée tracée",
            ),
            (true, "Au carrefour", "Posé d'un clic, n'importe où au sol"),
        ];
        selecteur_segmente(ui, &mut choisi, &cases);
    } else {
        // Sans bord de route, seule la première case est grisée : le sélecteur commun, dont voici l'aspect, ne le permet pas
        Frame::NONE
            .fill(ui.visuals().extreme_bg_color)
            .corner_radius(8)
            .inner_margin(3)
            .show(ui, |ui| {
                ui.columns(2, |colonnes| {
                    let [route, carrefour] = colonnes else {
                        return;
                    };
                    let taille = vec2(route.available_width(), route.spacing().interact_size.y);
                    route
                        .add_enabled_ui(false, |ui| {
                            ui.add_sized(taille, Button::selectable(!choisi, "Le long de la route"))
                        })
                        .inner
                        .on_disabled_hover_text("Tracez le bord de la route dans « Caler »");
                    let bouton = Button::selectable(choisi, "Au carrefour");
                    if carrefour.add_sized(taille, bouton).clicked() {
                        choisi = true;
                    }
                });
            });
    }
    (choisi != au_carrefour).then_some(choisi)
}

/// L'aide, « Cliquer un autre endroit » et la glissière « Tourner » d'un panneau au carrefour.
fn au_carrefour(
    ui: &mut Ui,
    simulation: &mut Simulation,
    rang: usize,
    carrefour: &mut AuCarrefour,
) {
    if simulation.attend_le_pied() == Some(rang) {
        aide(
            ui,
            "Cliquez au sol l'endroit du pied du panneau. Il se tournera vers vous.",
        );
        return;
    }
    let Some(position) = simulation.calcul().map(|c| c.sol.pose().position) else {
        return;
    };
    let mut tourne = carrefour.tourne(position);
    aide(
        ui,
        if tourne.abs() < EN_FACE {
            "Il vous fait face. Glissez-le pour le déplacer."
        } else {
            "Glissez-le pour le déplacer."
        },
    );
    if ui.button("Cliquer un autre endroit").clicked() {
        simulation.attendre_le_pied(rang);
    }
    // La valeur n'est reprise que réglée : la recalculer ferait bouger le cap d'un rien à chaque image
    if glissiere_a_la_molette(
        ui,
        "tourner",
        "Tourner",
        &mut tourne,
        -180.0..=180.0,
        (1.0, 0, "°"),
        "0° : face à vous. Molette : 1° par cran",
    ) {
        carrefour.tourner(position, tourne);
    }
}

/// Vignette, code, nom et « Changer… » du premier dessin.
fn en_tete(ui: &mut Ui, simulation: &mut Simulation, panneau: &Panneau) {
    let Some(dessin) = panneau.dessins[0] else {
        return;
    };
    let nom = libelle_du_dessin(simulation, dessin);
    let (code, nom) = nom.split_once(" — ").map_or((nom.clone(), None), |(c, n)| {
        (c.to_owned(), Some(n.to_owned()))
    });
    let mut changer = false;
    ui.horizontal(|ui| {
        vignette(ui, simulation, dessin, COTE_DE_LA_VIGNETTE);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changer = ui.button("Changer…").clicked();
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(gras(&code));
                if let Some(nom) = nom {
                    aide(ui, &nom);
                }
            });
        });
    });
    if changer {
        simulation.ouvrir_le_catalogue(Geste::Remplacer(0));
    }
}

fn vignette(ui: &mut Ui, simulation: &mut Simulation, dessin: Dessin, cote: f32) {
    let (zone, _) = ui.allocate_exact_size(vec2(cote, cote), Sense::hover());
    if !vignettes::peindre(ui, simulation, dessin, zone) {
        let couleur = ui.visuals().text_color();
        Icone::Panneau.dessiner_a_la_taille(ui, zone, couleur, cote * 0.6);
    }
}

/// Les dessins du mât, du haut vers le bas.
pub fn dessins_de(panneau: &Panneau) -> Vec<Dessin> {
    panneau.dessins.iter().flatten().copied().collect()
}

/// Une balise cylindrique est posée au sol, seule.
pub fn poser_les_dessins(panneau: &mut Panneau, mut dessins: Vec<Dessin>) {
    if let Some(&cylindre) = dessins.iter().find(|&&d| est_cylindre(d)) {
        dessins = vec![cylindre];
    }
    panneau.dessins = std::array::from_fn(|i| dessins.get(i).copied());
}

/// « Sur le même mât » : les dessins sous le premier, et de quoi en ajouter.
fn support(ui: &mut Ui, simulation: &mut Simulation, panneau: &mut Panneau) {
    let dessins = dessins_de(panneau);
    let raison = if dessins.iter().any(|&d| est_cylindre(d)) {
        Some("Une balise cylindrique est posée au sol, seule")
    } else {
        (dessins.len() >= panneau.dessins.len()).then_some("Trois panneaux au plus sur un mât")
    };
    let mut geste = None;
    ui.horizontal(|ui| {
        ui.label(gras("Sur le même mât"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut reponse = ui.add_enabled(raison.is_none(), Button::new("+ Ajouter dessous"));
            if let Some(raison) = raison {
                reponse = reponse.on_disabled_hover_text(raison);
            }
            if reponse.clicked() {
                geste = Some(Geste::Dessous);
            }
        });
    });
    let mut ote = None;
    for (rang, &dessin) in dessins.iter().enumerate().skip(1) {
        let nom = libelle_du_dessin(simulation, dessin);
        ui.horizontal(|ui| {
            vignette(ui, simulation, dessin, COTE_DE_LA_PETITE_VIGNETTE);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if bouton_icone(ui, Icone::Supprimer, "Ôter").clicked() {
                    ote = Some(rang);
                }
                if ui.button("Changer…").clicked() {
                    geste = Some(Geste::Remplacer(rang));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(nom).truncate());
                });
            });
        });
    }
    if let Some(rang) = ote {
        let mut restants = dessins;
        restants.remove(rang);
        poser_les_dessins(panneau, restants);
    }
    if let Some(geste) = geste {
        simulation.ouvrir_le_catalogue(geste);
    }
}

/// « Petite, Normale, Grande », et les deux autres gammes sous « Autre ».
fn taille(ui: &mut Ui, gamme: &mut Gamme, sans_effet: Option<&str>) {
    titre(ui, "Taille");
    let courantes = [
        (Gamme::Petite, "Petite", "Gamme petite"),
        (Gamme::Normale, "Normale", "Gamme normale"),
        (Gamme::Grande, "Grande", "Gamme grande"),
    ];
    let mut choisie = *gamme;
    let reponse = ui.add_enabled_ui(sans_effet.is_none(), |ui| {
        // Le sélecteur prend toute la largeur qu'on lui laisse : « Autre » reste sur sa ligne
        let cases = (ui.available_width() - LARGEUR_D_AUTRE).max(0.0);
        ui.horizontal(|ui| {
            ui.allocate_ui(vec2(cases, ui.spacing().interact_size.y), |ui| {
                selecteur_segmente(ui, &mut choisie, &courantes);
            });
            ui.menu_button("Autre ▾", |ui| {
                for autre in [Gamme::Miniature, Gamme::TresGrande] {
                    if ui.selectable_label(*gamme == autre, autre.nom()).clicked() {
                        choisie = autre;
                        ui.close();
                    }
                }
            });
        });
        if !courantes.iter().any(|&(g, ..)| g == *gamme) {
            aide(ui, &format!("Gamme choisie : {}", gamme.nom()));
        }
    });
    if let Some(raison) = sans_effet {
        reponse.response.on_disabled_hover_text(raison);
        aide(ui, raison);
    }
    *gamme = choisie;
}

/// Largeur des dessins importés que porte le panneau.
fn largeurs_importees(ui: &mut Ui, simulation: &mut Simulation, panneau: &Panneau) {
    let rangs = panneau.dessins.iter().flatten().filter_map(|&d| match d {
        Dessin::Importe(rang) => Some(rang as usize),
        Dessin::Modele(_) => None,
    });
    for rang in rangs {
        let dessin = simulation.importes().get(rang);
        let Some(dessin) = dessin.filter(|d| d.compose.is_none()) else {
            continue;
        };
        let (nom, mut largeur) = (dessin.nom.clone(), dessin.taille[0]);
        let avant = largeur;
        ui.push_id(("import", rang), |ui| {
            let libelle = format!("Largeur de « {nom} »");
            let [min, max] = LARGEURS_IMPORTEES;
            glissiere_en_metres(
                ui,
                "largeur",
                &libelle,
                &mut largeur,
                min..=max,
                PAS_AU_CENTIMETRE,
                "La hauteur suit ; vaut pour tous les panneaux qui le portent",
            );
        });
        if largeur != avant {
            simulation.regler_la_largeur_importee(rang, largeur);
        }
    }
}

/// « Lettres de 100 mm · hauteur 1,00 m · tourné de 3° · un seul ».
fn resume_des_reglages_fins(panneau: &Panneau, lettres: Option<&str>) -> String {
    let mut parts = Vec::new();
    let hauteur = lettres.map_or_else(
        || "Hauteur".to_owned(),
        |lettres| format!("Lettres de {lettres} · hauteur"),
    );
    parts.push(format!("{hauteur} {} m", nombre(panneau.hauteur, 2)));
    match panneau.nombre_de_mats {
        NombreDeMats::Auto => {}
        NombreDeMats::Un => parts.push("1 mât".to_owned()),
        NombreDeMats::Deux => parts.push("2 mâts".to_owned()),
    }
    if panneau.section_de_mat != SectionDeMat::Auto {
        parts.push(panneau.section_de_mat.libelle().to_owned());
    }
    // Au carrefour, la rotation et la série n'ont pas d'effet
    if panneau.carrefour.is_none() {
        parts.push(format!("tourné de {}°", nombre(panneau.rotation, 0)));
        let serie = panneau.repetition.map_or_else(
            || "un seul".to_owned(),
            |serie| format!("répété {} fois", serie.nombre),
        );
        parts.push(serie);
    }
    parts.join(" · ")
}

fn reglages_secondaires(
    ui: &mut Ui,
    panneau: &mut Panneau,
    cylindre: bool,
    type_support: TypeSupport,
) {
    let au_centimetre = "Molette : 1 cm par cran";
    ui.add_enabled_ui(!cylindre, |ui| {
        let [min, max] = HAUTEURS;
        glissiere_en_metres(
            ui,
            "hauteur",
            "Hauteur sous le panneau",
            &mut panneau.hauteur,
            min..=max,
            PAS_AU_CENTIMETRE,
            au_centimetre,
        );
    });
    let reponse = ui.add_enabled_ui(!cylindre, |ui| {
        titre(ui, "Nombre de mâts");
        selecteur_segmente(
            ui,
            &mut panneau.nombre_de_mats,
            &[
                (
                    NombreDeMats::Auto,
                    "Auto",
                    "1 mât jusqu'à 1,30 m, 2 mâts au-delà",
                ),
                (NombreDeMats::Un, "1 mât", "Un seul mât centré"),
                (NombreDeMats::Deux, "2 mâts", "Deux mâts écartés"),
            ],
        );
        titre(ui, &format!("Section du mât ({})", type_support.code()));
        let mut options = vec![(
            SectionDeMat::Auto,
            SectionDeMat::Auto.libelle(),
            type_support.infobulle_auto(),
        )];
        for &section in type_support.sections() {
            options.push((section, section.libelle(), section.infobulle()));
        }
        selecteur_segmente(ui, &mut panneau.section_de_mat, &options);
    });
    if cylindre {
        reponse
            .response
            .on_disabled_hover_text("Une balise cylindrique n'a pas de mât");
    }
    let [min, max] = NIVEAUX_DE_L_ACCOTEMENT;
    glissiere_en_metres(
        ui,
        "pied",
        "Pied : fossé (−) ou talus (+)",
        &mut panneau.pied,
        min..=max,
        PAS_AU_CENTIMETRE,
        au_centimetre,
    );
    if panneau.carrefour.is_some() {
        return;
    }
    ui.add_enabled_ui(!cylindre, |ui| {
        let [min, max] = ROTATIONS;
        glissiere(
            ui,
            "rotation",
            "Tourné vers l'extérieur",
            &mut panneau.rotation,
            min..=max,
            (1.0, 0, "°"),
        );
        ui.checkbox(&mut panneau.retourne, "Vu de dos, pour l'autre sens");
    });
    serie(ui, &mut panneau.repetition);
}

fn serie(ui: &mut Ui, repetition: &mut Option<Repetition>) {
    let mut en_serie = repetition.is_some();
    if ui
        .checkbox(&mut en_serie, "Répéter le long de la route")
        .changed()
    {
        *repetition = en_serie.then_some(SERIE_PROPOSEE);
    }
    let Some(serie) = repetition else {
        return;
    };
    let [min, max] = EXEMPLAIRES;
    ui.label("Nombre");
    ui.add(Slider::new(&mut serie.nombre, min..=max));
    let [min, max] = INTERVALLES;
    glissiere_en_metres(
        ui,
        "intervalle",
        "Intervalle entre deux, vers l'avant",
        &mut serie.intervalle,
        min..=max,
        PAS_AU_CENTIMETRE,
        "Molette : 1 cm par cran",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::scene;

    #[test]
    fn les_reglages_d_un_panneau_s_affichent_sans_le_changer() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        let avant = simulation.objets()[0];
        let contexte = eframe::egui::Context::default();
        contexte
            .run_ui(Default::default(), |ui| {
                crate::simulation::panneau_objet::afficher(ui, &mut simulation);
            })
            .textures_delta
            .clear();
        assert_eq!(simulation.objets()[0], avant);
    }
}
