// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages de l'aménagement : unité u, objets posés et leurs réglages, largeur restante et affichage.

use coeur::simulation::lignes::TypeLigne;
use coeur::simulation::objets::{
    Appui, BandeCyclable, Ligne, Marque, Motif, Objet, largeur_restante,
};
use eframe::egui::{Align, Button, ComboBox, Layout, RichText, Slider, Ui};
use interface::theme::nombre;

use crate::boite::fiche::{bouton_icone, gras};
use crate::icones::Icone;
use crate::simulation::calcul::Largeur;
use crate::simulation::gestes::LARGEURS_DE_BANDE;
use crate::simulation::panneau::{
    PAS_AU_CENTIMETRE, glissiere_en_metres, tableau_des_distances, vigilance,
};
use crate::simulation::{DECALAGE_MAX, Simulation, panneau_signaux};

/// Largeur (u) de l'axe posé au milieu : celle d'un axe sur une route ordinaire (IISR 7e partie).
const LARGEUR_D_AXE_U: f64 = 2.0;
/// Raison des boutons grisés.
pub const SANS_REFERENCE: &str = "Cliquez d'abord le bord de chaussée";
/// Largeurs (cm) de l'unité u et leur emploi (IISR 7e partie, § C).
const UNITES_U: [(f64, &str); 3] = [
    (
        5.0,
        "5 cm : toutes les autres routes (IISR 7e partie, § C) ; homogène sur tout l'itinéraire",
    ),
    (
        6.0,
        "6 cm : routes importantes, notamment à grande circulation (IISR 7e partie, § C) ; homogène sur tout \
         l'itinéraire",
    ),
    (
        7.5,
        "7,5 cm : routes à chaussées séparées ou à 4 voies de rase campagne (IISR 7e partie, § C) ; homogène sur tout \
         l'itinéraire",
    ),
];
/// Largeurs (en u) proposées pour une ligne.
const LARGEURS_DE_LIGNE_U: [f64; 3] = [2.0, 3.0, 5.0];
/// Largeur (m) sous laquelle la chaussée restante est signalée : deux voies de 2,50 m, repère de Visura.
const LARGEUR_RESTANTE_MIN: f64 = 5.0;
const REPERE: &str = "Repère de Visura (2 × 2,50 m), pas une règle";
/// Bornes (m) de l'intervalle entre figurines et pas d'un cran : choix de Visura.
const INTERVALLES: [f64; 2] = [5.0, 100.0];
const PAS_DE_L_INTERVALLE: f64 = 1.0;
/// Pas (m) du début, de la fin et de la distance.
const PAS_EN_LONG: f64 = 0.1;
/// Fin (m devant la caméra) proposée quand on en coche une : choix de Visura.
const FIN_PROPOSEE: f64 = 50.0;

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(gras("Aménagement"));
    unite_u(ui, simulation);
    ajouts(ui, simulation);
    if let Some(message) = simulation.message_de_l_import() {
        vigilance(ui, message);
    }
    liste(ui, simulation);
    reglages_de_l_objet(ui, simulation);
    largeur_libre(ui, simulation);
    ui.separator();
    affichage(ui, simulation);
}

fn unite_u(ui: &mut Ui, simulation: &mut Simulation) {
    let mut reglages = simulation.affichage();
    ui.horizontal_wrapped(|ui| {
        ui.label("Largeur unité u");
        for (u_cm, aide) in UNITES_U {
            let decimales = usize::from(u_cm.fract() != 0.0);
            let libelle = format!("{} cm", nombre(u_cm, decimales));
            ui.selectable_value(&mut reglages.u_cm, u_cm, libelle)
                .on_hover_text(aide);
        }
    });
    if reglages != simulation.affichage() {
        simulation.regler_l_affichage(reglages);
    }
}

fn ajouts(ui: &mut Ui, simulation: &mut Simulation) {
    let reference = simulation.reference_connue();
    ui.horizontal_wrapped(|ui| {
        let axe = Ligne {
            type_ligne: TypeLigne::T1,
            largeur_u: LARGEUR_D_AXE_U,
            decalage: 0.0,
            appui: Appui::Milieu,
            ..Ligne::default()
        };
        for (libelle, objet) in [
            ("Bande cyclable", Objet::Bande(BandeCyclable::default())),
            ("Axe au milieu", Objet::Ligne(axe)),
            ("Ligne", Objet::Ligne(Ligne::default())),
            ("Motif", Objet::Marque(Marque::default())),
        ] {
            if ui
                .add_enabled(reference, Button::new(libelle))
                .on_disabled_hover_text(SANS_REFERENCE)
                .clicked()
            {
                simulation.ajouter(objet);
            }
            if matches!(objet, Objet::Bande(_)) {
                panneau_signaux::ajout(ui, simulation);
            }
        }
    });
}

fn nom_de_l_objet(simulation: &Simulation, objet: &Objet) -> String {
    match objet {
        Objet::Bande(bande) => format!("Bande cyclable {} m", nombre(bande.largeur, 2)),
        Objet::Ligne(ligne) => format!(
            "Ligne {} {}u{}",
            ligne.type_ligne.nom(),
            nombre(ligne.largeur_u, 0),
            match ligne.appui {
                Appui::Bord => "",
                Appui::Milieu => ", au milieu",
            }
        ),
        Objet::Marque(marque) => format!("Motif : {}", marque.motif.nom()),
        Objet::Panneau(panneau) => panneau_signaux::nom_du_panneau(simulation, panneau),
    }
}

/// Ce que demande une ligne d'une liste.
pub enum Demande {
    Choisir(usize),
    Basculer(usize),
    Supprimer(usize),
}

/// Une ligne de liste : œil, nom qu'on choisit, corbeille.
pub fn ligne_de_la_liste(
    ui: &mut Ui,
    rang: usize,
    nom: String,
    visible: bool,
    choisi: bool,
) -> Option<Demande> {
    let mut demande = None;
    ui.horizontal(|ui| {
        let (oeil, infobulle) = if visible {
            (Icone::Oeil, "Masquer")
        } else {
            (Icone::OeilFerme, "Voir")
        };
        if bouton_icone(ui, oeil, infobulle).clicked() {
            demande = Some(Demande::Basculer(rang));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if bouton_icone(ui, Icone::Supprimer, "Supprimer").clicked() {
                demande = Some(Demande::Supprimer(rang));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if ui.add(Button::selectable(choisi, nom).truncate()).clicked() {
                    demande = Some(Demande::Choisir(rang));
                }
            });
        });
    });
    demande
}

fn liste(ui: &mut Ui, simulation: &mut Simulation) {
    let choisi = simulation.choisi();
    let mut demande = None;
    for (rang, pose) in simulation.objets().iter().enumerate() {
        let nom = nom_de_l_objet(simulation, &pose.objet);
        let ligne = ligne_de_la_liste(ui, rang, nom, pose.visible, choisi == Some(rang));
        demande = ligne.or(demande);
    }
    match demande {
        Some(Demande::Choisir(rang)) => simulation.choisir(rang),
        Some(Demande::Basculer(rang)) => simulation.basculer_la_visibilite(rang),
        Some(Demande::Supprimer(rang)) => simulation.supprimer(rang),
        None => {}
    }
}

fn reglages_de_l_objet(ui: &mut Ui, simulation: &mut Simulation) {
    let Some(rang) = simulation.choisi() else {
        return;
    };
    let Some(pose) = simulation.objets().get(rang) else {
        return;
    };
    let mut objet = pose.objet;
    let etendue = simulation
        .calcul()
        .and_then(|calcul| calcul.etendue())
        .map(|(premier, dernier)| [premier.floor(), dernier.ceil()]);
    if let Objet::Ligne(ligne) = objet
        && let Some(appui) = choix_de_l_appui(ui, ligne.appui)
    {
        simulation.placer_depuis(rang, appui);
        return;
    }
    if matches!(objet, Objet::Panneau(_)) {
        ui.push_id(("objet", rang), |ui| {
            panneau_signaux::reglages(ui, simulation, rang, etendue);
        });
        return;
    }
    ui.push_id(("objet", rang), |ui| match &mut objet {
        Objet::Bande(bande) => reglages_de_la_bande(ui, bande, etendue),
        Objet::Ligne(ligne) => reglages_de_la_ligne(ui, ligne, etendue),
        Objet::Marque(marque) => reglages_de_la_marque(ui, marque, etendue),
        Objet::Panneau(_) => {}
    });
    if objet != simulation.objets()[rang].objet {
        simulation.changer(rang, objet);
    }
}

/// « Placée depuis : le bord / le milieu » ; l'appui choisi s'il change.
fn choix_de_l_appui(ui: &mut Ui, actuel: Appui) -> Option<Appui> {
    let mut appui = actuel;
    ui.horizontal_wrapped(|ui| {
        ui.label("Placée depuis");
        ui.selectable_value(&mut appui, Appui::Bord, "le bord");
        ui.selectable_value(&mut appui, Appui::Milieu, "le milieu")
            .on_hover_text(
                "Le milieu de la largeur laissée aux voitures, entre la bande cyclable et le bord opposé",
            );
    });
    (appui != actuel).then_some(appui)
}

fn reglage_en_metres(ui: &mut Ui, libelle: &str, valeur: &mut f64, [min, max]: [f64; 2], pas: f64) {
    ui.label(libelle);
    let aide = format!("Molette : {} m par cran", nombre(pas, 2));
    ui.push_id(libelle, |ui| {
        glissiere_en_metres(ui, valeur, min..=max, pas, &aide);
    });
}

fn reglage_du_decalage(ui: &mut Ui, decalage: &mut f64) {
    let bornes = [-DECALAGE_MAX, DECALAGE_MAX];
    reglage_en_metres(ui, "Décalage", decalage, bornes, PAS_AU_CENTIMETRE);
}

/// Case « Début à » ou « Fin à » ; décochée : le bout de la ligne de référence.
fn borne(
    ui: &mut Ui,
    libelle: &str,
    valeur: &mut Option<f64>,
    etendue: Option<[f64; 2]>,
    proposee: f64,
) {
    let Some([min, max]) = etendue else {
        return;
    };
    let mut coche = valeur.is_some();
    if ui.checkbox(&mut coche, libelle).changed() {
        *valeur = coche.then_some(proposee.max(min).min(max));
    }
    if let Some(v) = valeur {
        let aide = format!("Molette : {} m par cran", nombre(PAS_EN_LONG, 2));
        ui.push_id(libelle, |ui| {
            glissiere_en_metres(ui, v, min..=max, PAS_EN_LONG, &aide);
        });
    }
}

fn bornes_en_long(
    ui: &mut Ui,
    debut: &mut Option<f64>,
    fin: &mut Option<f64>,
    etendue: Option<[f64; 2]>,
) {
    borne(ui, "Début à", debut, etendue, 0.0);
    borne(ui, "Fin à", fin, etendue, FIN_PROPOSEE);
}

fn reglages_de_la_bande(ui: &mut Ui, bande: &mut BandeCyclable, etendue: Option<[f64; 2]>) {
    reglage_en_metres(
        ui,
        "Largeur",
        &mut bande.largeur,
        LARGEURS_DE_BANDE,
        PAS_AU_CENTIMETRE,
    );
    ui.checkbox(&mut bande.figurines, "Figurines vélo");
    if bande.figurines {
        reglage_en_metres(
            ui,
            "Intervalle",
            &mut bande.intervalle,
            INTERVALLES,
            PAS_DE_L_INTERVALLE,
        );
    }
    bornes_en_long(ui, &mut bande.debut, &mut bande.fin, etendue);
}

fn reglages_de_la_ligne(ui: &mut Ui, ligne: &mut Ligne, etendue: Option<[f64; 2]>) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Type");
        for type_ligne in TypeLigne::TOUS {
            ui.selectable_value(&mut ligne.type_ligne, type_ligne, type_ligne.nom());
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Largeur");
        for largeur in LARGEURS_DE_LIGNE_U {
            let libelle = format!("{}u", nombre(largeur, 0));
            ui.selectable_value(&mut ligne.largeur_u, largeur, libelle);
        }
    });
    reglage_du_decalage(ui, &mut ligne.decalage);
    bornes_en_long(ui, &mut ligne.debut, &mut ligne.fin, etendue);
}

fn reglages_de_la_marque(ui: &mut Ui, marque: &mut Marque, etendue: Option<[f64; 2]>) {
    ComboBox::from_label("Motif")
        .selected_text(marque.motif.nom())
        .show_ui(ui, |ui| {
            for motif in Motif::TOUS {
                ui.selectable_value(&mut marque.motif, motif, motif.nom());
            }
        });
    reglage_du_decalage(ui, &mut marque.decalage);
    if let Some(bornes) = etendue {
        reglage_en_metres(ui, "Distance", &mut marque.abscisse, bornes, PAS_EN_LONG);
    }
    ui.checkbox(
        &mut marque.retournee,
        "Retourné (lu en venant de l'autre sens)",
    );
}

/// La chaussée qui reste entre les bandes visibles et le tracé de contrôle.
fn largeur_libre(ui: &mut Ui, simulation: &Simulation) {
    let objets = simulation.objets();
    let bande_visible = objets
        .iter()
        .any(|pose| pose.visible && matches!(pose.objet, Objet::Bande(_)));
    let Some(calcul) = simulation.calcul().filter(|_| bande_visible) else {
        return;
    };
    let u_cm = simulation.affichage().u_cm;
    let restante = |chaussee: f64| largeur_restante(chaussee, objets, u_cm);
    if calcul.bord_oppose.is_some() {
        restantes_aux_distances(ui, calcul.traces.largeurs, restante);
        return;
    }
    let restante = restante(calcul.traces.decalage.abs());
    let incertitude = calcul.traces.largeurs[0].map(|l| l.incertitude);
    let texte = format!(
        "Largeur restante : {}",
        texte_de_la_restante(restante, incertitude)
    );
    if restante < LARGEUR_RESTANTE_MIN {
        vigilance(ui, &format!("{texte}. {REPERE}"));
    } else {
        ui.label(texte);
    }
    ui.label(
        RichText::new(
            "Jusqu'au tracé bleu, supposé parallèle : cliquez le bord opposé si la route change de largeur",
        )
        .small()
        .weak(),
    );
}

/// La chaussée restante à chacune des distances, la route n'ayant pas partout la même largeur.
fn restantes_aux_distances(
    ui: &mut Ui,
    largeurs: [Option<Largeur>; 4],
    restante: impl Fn(f64) -> f64,
) {
    let restantes = largeurs.map(|l| l.map(|l| (restante(l.metres), l.incertitude)));
    ui.label("Largeur restante");
    tableau_des_distances(
        ui,
        restantes.map(|r| r.map(|(metres, u)| texte_de_la_restante(metres, Some(u)))),
    );
    if restantes
        .iter()
        .flatten()
        .any(|&(metres, _)| metres < LARGEUR_RESTANTE_MIN)
    {
        vigilance(ui, &format!("Largeur restante étroite. {REPERE}"));
    }
}

/// « 5,36 m ± 0,19 m, soit 2 × 2,68 m ».
fn texte_de_la_restante(restante: f64, incertitude: Option<f64>) -> String {
    let incertitude = incertitude.map_or_else(String::new, |u| format!(" ± {} m", nombre(u, 2)));
    format!(
        "{} m{incertitude}, soit 2 × {} m",
        nombre(restante, 2),
        nombre(restante / 2.0, 2)
    )
}

/// Glissière de 0 à 100 % d'une part de 0 à 1.
pub fn pourcentage(ui: &mut Ui, libelle: &str, part: &mut f32) {
    ui.label(libelle);
    let mut cent = (*part * 100.0).round();
    let glissiere = Slider::new(&mut cent, 0.0..=100.0)
        .step_by(1.0)
        .fixed_decimals(0)
        .suffix(" %");
    if ui.add(glissiere).changed() {
        *part = cent / 100.0;
    }
}

pub fn affichage(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(gras("Affichage"));
    let mut reglages = simulation.affichage();
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut reglages.projet_visible, "Projet")
            .on_hover_text("Décochée : la photo d'origine, pour comparer");
        ui.checkbox(&mut reglages.reperes, "Repères")
            .on_hover_text("Lignes verte et bleue, traits en travers et points");
        ui.checkbox(&mut reglages.image_redressee, "Image redressée")
            .on_hover_text("Corrige l'appareil penché, à l'écran et dans l'export ; décochée : la photo telle quelle");
    });
    pourcentage(ui, "Usure de la peinture", &mut reglages.usure);
    pourcentage(ui, "Éclaircir à l'ombre", &mut reglages.eclaircissement);
    if reglages != simulation.affichage() {
        simulation.regler_l_affichage(reglages);
    }
    panneau_signaux::affichage(ui, simulation);
}
