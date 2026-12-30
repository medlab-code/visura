// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étape « Retoucher » : effacer une ligne, ôter un objet, garder devant ; la tâche en cours et ses réglages ; la liste
//! de ce qui est déjà retouché.

use coeur::simulation::effacement::{Copie, DECALAGE_IMPOSE_MAX, Effacement};
use coeur::simulation::tampon::{DECALAGE_CAP_MAX, DECALAGE_ELEVATION_MAX, SourceDuTampon};
use eframe::egui::{Align, Button, Layout, RichText, Ui};
use interface::theme::selecteur_segmente;

use crate::boite::fiche::{bouton_bleu, gras};
use crate::icones::Icone;
use crate::simulation::panneau_caler::SANS_REFERENCE;
use crate::simulation::panneau_composants::{
    Demande, LigneDeListe, PAS_AU_CENTIMETRE, Vignette, aide, carte, compte, glissiere,
    glissiere_en_metres, largeur_de_tuile, ligne_de_liste, reglages_fins, titre, tuile, vigilance,
};
use crate::simulation::retrait::{Avancement, Genre};
use crate::simulation::{Pointage, Simulation};

/// Bornes (m) de la largeur effacée : choix de Visura, d'une ligne fine à une large bande.
const LARGEURS_EFFACEES: [f64; 2] = [0.10, 1.50];
/// Décalage (m) proposé quand l'utilisateur choisit l'enrobé copié : choix de Visura, le deuxième candidat.
const DECALAGE_PROPOSE: f64 = 0.85;
/// Décalage proposé (degrés) quand on impose une source là où l'automatisme n'en a pas : choix de Visura.
const SOURCE_PROPOSEE: [f64; 2] = [5.0, 0.0];
/// Pas (degrés) des glissières de la source.
const PAS_EN_DEGRES: f64 = 0.05;
const CALCUL_EN_COURS: &str = "Calcul en cours…";
const SANS_PEINTURE: &str =
    "Aucune peinture trouvée : cochez « Effacer toute la bande » dans les réglages fins";
const SANS_SOURCE: &str = "Rien à copier ici : choisissez vous-même l'enrobé copié";
const SANS_SOURCE_DU_TAMPON: &str = "Aucune source ne convient : choisissez-la et glissez-la";
const SOURCE_GENEE: &str =
    "La source passe sous le véhicule ou sur un autre objet à ôter : glissez-la ailleurs";
fn echec(raison: &str) -> String {
    format!("Calcul impossible ({raison}) : l'ancienne méthode est employée")
}

/// Les trois outils : icône, nom sur la tuile, raison s'il faut un bord.
const OUTILS: [(Pointage, Icone, &str, bool); 3] = [
    (
        Pointage::Effacements,
        Icone::Gomme,
        "Effacer une ligne",
        true,
    ),
    (Pointage::Tampons, Icone::Oter, "Ôter un objet", false),
    (Pointage::Masques, Icone::Devant, "Garder devant", false),
];

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    aide(
        ui,
        "Ôtez ce qui ne sera plus là. Gardez devant ce qui doit y rester.",
    );
    outils(ui, simulation);
    aide(
        ui,
        "« Garder devant » : une voiture, une branche ou des herbes, derrière lesquelles le projet passera.",
    );
    tache_en_cours(ui, simulation);
    deja_retouche(ui, simulation);
}

fn outils(ui: &mut Ui, simulation: &mut Simulation) {
    let actuel = simulation.pointage();
    let reference = simulation.reference_connue();
    let largeur = largeur_de_tuile(ui);
    ui.horizontal(|ui| {
        for (outil, icone, nom, demande_un_bord) in OUTILS {
            let possible = reference || !demande_un_bord;
            let reponse = ui
                .add_enabled_ui(possible, |ui| {
                    tuile(ui, icone, nom, largeur, actuel == outil)
                })
                .inner
                .on_disabled_hover_text(SANS_REFERENCE);
            if reponse.clicked() {
                simulation.choisir_le_pointage(outil);
                simulation.commencer_un_autre();
            }
        }
    });
}

fn tache_en_cours(ui: &mut Ui, simulation: &mut Simulation) {
    let outil = simulation.pointage();
    let nom = match outil {
        Pointage::Effacements => "Ligne en cours",
        Pointage::Tampons => "Objet en cours",
        Pointage::Masques => "Masque en cours",
        _ => return,
    };
    let points = simulation.points_en_cours().len();
    carte(ui, true, |ui| {
        ui.horizontal(|ui| {
            ui.label(gras(nom));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(compte(points, "point")).small().weak());
            });
        });
        match outil {
            Pointage::Effacements => {
                if let Some(rang) = simulation.effacement_choisi() {
                    reglages_de_la_ligne(ui, simulation, rang);
                } else {
                    aide(ui, "Suivez la ligne à effacer, un clic à chaque bout.");
                }
            }
            Pointage::Tampons => {
                if let Some(rang) = simulation.tampon_choisi() {
                    source_du_tampon(ui, simulation, rang);
                } else {
                    aide(
                        ui,
                        "Entourez ce qui ne sera plus là, puis Entrée : l'endroit est rebouché d'après ses alentours.",
                    );
                }
            }
            _ => aide(
                ui,
                "Entourez ce qui passe devant la peinture : voiture, branche, herbe.",
            ),
        }
        ui.horizontal(|ui| {
            let vide = "Aucun point cliqué";
            if ui
                .add_enabled(points > 0, Button::new("Un point"))
                .on_hover_text("Ôter le dernier point")
                .on_disabled_hover_text(vide)
                .clicked()
            {
                simulation.retirer_le_dernier_point();
            }
            if ui
                .add_enabled(points > 0, Button::new("Recommencer"))
                .on_disabled_hover_text(vide)
                .clicked()
            {
                simulation.effacer_la_liste();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let libelle = if points > 0 { "Terminer" } else { "Annuler" };
                if ui
                    .add(bouton_bleu(libelle))
                    .on_hover_text("Entrée")
                    .clicked()
                {
                    simulation.terminer();
                }
            });
        });
    });
}

/// Ce qui est à choisir pour une ligne effacée : sa largeur et l'enrobé copié.
fn reglages_de_la_ligne(ui: &mut Ui, simulation: &mut Simulation, rang: usize) {
    let effacement: Effacement = simulation.saisie().effacements[rang].clone();
    let compte = simulation.calcul().and_then(|calcul| calcul.compte(rang));
    let (sans_source, hors, choisi) = compte.map_or((false, 0, None), |compte| {
        let premier = compte.troncons.iter().flatten().next();
        (
            compte.sans_source,
            compte.hors_du_sol,
            premier.map(|station| station.decalage),
        )
    });
    if hors > 0 {
        vigilance(ui, &format!("Points hors du sol, ignorés : {hors}"));
    }
    let (mut largeur, mut copie) = (effacement.largeur, effacement.copie);
    let mut toute_la_bande = effacement.toute_la_bande;
    ui.push_id(("effacement", rang), |ui| {
        let [min, max] = LARGEURS_EFFACEES;
        glissiere_en_metres(
            ui,
            "largeur",
            "Largeur effacée",
            &mut largeur,
            min..=max,
            PAS_AU_CENTIMETRE,
            "Molette : 1 cm par cran",
        );
        enrobe_copie(ui, &mut copie, choisi);
        if copie == Copie::Auto {
            let resume = if toute_la_bande {
                "Toute la bande est effacée"
            } else {
                "La peinture trouvée est effacée"
            };
            reglages_fins(ui, "ligne", resume, |ui| {
                ui.checkbox(&mut toute_la_bande, "Effacer toute la bande")
                    .on_hover_text("Pour une peinture trop usée pour être trouvée");
            });
        }
    });
    let avancement = simulation.avancement(Genre::Ligne, rang);
    match avancement {
        Some(Avancement::Calcul) => aide(ui, CALCUL_EN_COURS),
        Some(Avancement::Pret(0)) => vigilance(ui, SANS_PEINTURE),
        Some(Avancement::Echec(raison)) => vigilance(ui, &echec(raison)),
        _ => {}
    }
    // Sans source, seule l'ancienne méthode est gênée
    let ancienne = copie != Copie::Auto || matches!(avancement, Some(Avancement::Echec(_)));
    if sans_source && ancienne {
        vigilance(ui, SANS_SOURCE);
    }
    if (largeur, copie, toute_la_bande)
        != (
            effacement.largeur,
            effacement.copie,
            effacement.toute_la_bande,
        )
    {
        simulation.regler_l_effacement(rang, largeur, copie, toute_la_bande);
    }
}

/// « Comment l'effacer » ; `choisi` : le décalage que l'automatisme a pris.
fn enrobe_copie(ui: &mut Ui, copie: &mut Copie, choisi: Option<f64>) {
    ui.label("Comment l'effacer");
    let mut auto = *copie == Copie::Auto;
    let avant = auto;
    selecteur_segmente(
        ui,
        &mut auto,
        &[
            (true, "Reboucher tout seul", "D'après les alentours"),
            (
                false,
                "Copier à côté",
                "L'enrobé au décalage que vous réglez",
            ),
        ],
    );
    if auto != avant {
        let depart = choisi.unwrap_or(DECALAGE_PROPOSE);
        *copie = if auto {
            Copie::Auto
        } else {
            Copie::Decalage((depart * 100.0).round() / 100.0)
        };
    }
    if let Copie::Decalage(decalage) = copie {
        let bornes = -DECALAGE_IMPOSE_MAX..=DECALAGE_IMPOSE_MAX;
        glissiere_en_metres(
            ui,
            "copie",
            "Décalage copié (+ : à droite)",
            decalage,
            bornes,
            PAS_AU_CENTIMETRE,
            "Molette : 1 cm par cran",
        );
    }
}

/// La zone de la photo qui recouvre l'objet ôté.
fn source_du_tampon(ui: &mut Ui, simulation: &mut Simulation, rang: usize) {
    let mut source = simulation.saisie().tampons[rang].source;
    let avant = source;
    let tamponne = simulation.calcul().and_then(|calcul| calcul.tamponne(rang));
    let (trouvee, sans_source, source_genee) = tamponne.map_or((None, false, false), |t| {
        (t.decalage, t.sans_source, t.source_genee)
    });
    ui.label("Comment l'ôter");
    let mut auto = source == SourceDuTampon::Auto;
    let etait_auto = auto;
    selecteur_segmente(
        ui,
        &mut auto,
        &[
            (true, "Reboucher tout seul", "D'après les alentours"),
            (
                false,
                "Copier une zone que je choisis",
                "Glissez le cadre en tirets",
            ),
        ],
    );
    if auto != etait_auto {
        let [cap, elevation] = trouvee
            .unwrap_or(SOURCE_PROPOSEE)
            .map(|v| (v * 100.0).round() / 100.0);
        source = if auto {
            SourceDuTampon::Auto
        } else {
            SourceDuTampon::Decalage { cap, elevation }
        };
    }
    if let SourceDuTampon::Decalage { cap, elevation } = &mut source {
        ui.push_id(("tampon", rang), |ui| {
            glissiere_en_degres(ui, "De côté (+ : à droite)", cap, DECALAGE_CAP_MAX);
            let libelle = "En hauteur (+ : vers le haut)";
            glissiere_en_degres(ui, libelle, elevation, DECALAGE_ELEVATION_MAX);
        });
        aide(ui, "Ou glissez le cadre en tirets sur la photo.");
    }
    match simulation.avancement(Genre::Objet, rang) {
        Some(Avancement::Calcul) => aide(ui, CALCUL_EN_COURS),
        Some(Avancement::Echec(raison)) => vigilance(ui, &echec(raison)),
        _ => {}
    }
    if sans_source {
        vigilance(ui, SANS_SOURCE_DU_TAMPON);
    }
    if source_genee {
        vigilance(ui, SOURCE_GENEE);
    }
    if source != avant {
        simulation.regler_la_source(rang, source);
    }
}

fn glissiere_en_degres(ui: &mut Ui, libelle: &str, valeur: &mut f64, max: f64) {
    let format = (PAS_EN_DEGRES, 2, "°");
    glissiere(ui, libelle, libelle, valeur, -max..=max, format);
}

/// Un élément de la liste : son outil, son rang, ce qu'il dit.
struct Element {
    outil: Pointage,
    rang: usize,
    /// Le rebouchage en attente ou manqué.
    avancement: Option<Avancement>,
    icone: Icone,
    nom: String,
    points: usize,
    visible: bool,
}

/// Les lignes effacées, puis les objets ôtés, puis les masques.
fn elements(simulation: &Simulation) -> Vec<Element> {
    let saisie = simulation.saisie();
    let element = |outil, rang: usize, icone, nom: &str, points, visible| Element {
        outil,
        rang,
        avancement: match outil {
            Pointage::Effacements => simulation.avancement(Genre::Ligne, rang).cloned(),
            Pointage::Tampons => simulation.avancement(Genre::Objet, rang).cloned(),
            _ => None,
        },
        icone,
        nom: format!("{nom} {}", rang + 1),
        points,
        visible,
    };
    let lignes = saisie.effacements.iter().enumerate().map(|(rang, e)| {
        let outil = Pointage::Effacements;
        element(
            outil,
            rang,
            Icone::Gomme,
            "Ligne effacée",
            e.points.len(),
            e.visible,
        )
    });
    let tampons = saisie.tampons.iter().enumerate().map(|(rang, t)| {
        let outil = Pointage::Tampons;
        element(
            outil,
            rang,
            Icone::Oter,
            "Objet ôté",
            t.points.len(),
            t.visible,
        )
    });
    let masques = saisie.masques.iter().enumerate().map(|(rang, m)| {
        let outil = Pointage::Masques;
        element(
            outil,
            rang,
            Icone::Devant,
            "Gardé devant",
            m.points.len(),
            m.visible,
        )
    });
    lignes.chain(tampons).chain(masques).collect()
}

fn deja_retouche(ui: &mut Ui, simulation: &mut Simulation) {
    titre(ui, "Déjà retouché");
    let elements = elements(simulation);
    if elements.is_empty() {
        aide(ui, "Rien pour l'instant.");
        return;
    }
    let en_cours = match simulation.pointage() {
        Pointage::Effacements => simulation.effacement_choisi(),
        Pointage::Tampons => simulation.tampon_choisi(),
        Pointage::Masques => simulation.masque_choisi(),
        _ => None,
    };
    let outil = simulation.pointage();
    let mut demande = None;
    for element in elements {
        let ligne = LigneDeListe {
            vignette: Vignette::Icone(element.icone),
            nom: element.nom,
            detail: match &element.avancement {
                Some(Avancement::Calcul) => CALCUL_EN_COURS.to_owned(),
                Some(Avancement::Echec(_)) => "Calcul impossible".to_owned(),
                Some(Avancement::Pret(0)) => "Rien trouvé".to_owned(),
                _ => compte(element.points, "point"),
            },
            alerte: matches!(
                element.avancement,
                Some(Avancement::Echec(_) | Avancement::Pret(0))
            ),
            visible: element.visible,
            dupliquer: None,
            choisie: element.outil == outil && en_cours == Some(element.rang),
            infobulle: "Reprendre",
        };
        if let Some(d) = ligne_de_liste(ui, simulation, ligne) {
            demande = Some((element.outil, element.rang, d));
        }
    }
    match demande {
        Some((outil, rang, Demande::Choisir)) => simulation.reprendre(outil, rang),
        Some((Pointage::Effacements, rang, Demande::Basculer)) => {
            simulation.basculer_l_effacement(rang);
        }
        Some((Pointage::Tampons, rang, Demande::Basculer)) => simulation.basculer_le_tampon(rang),
        Some((_, rang, Demande::Basculer)) => simulation.basculer_le_masque(rang),
        Some((Pointage::Effacements, rang, Demande::Supprimer)) => {
            simulation.supprimer_l_effacement(rang);
        }
        Some((Pointage::Tampons, rang, Demande::Supprimer)) => simulation.supprimer_le_tampon(rang),
        Some((_, rang, Demande::Supprimer)) => simulation.supprimer_le_masque(rang),
        Some((_, _, Demande::Dupliquer)) | None => {}
    }
}
