// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étape « Caler » : le sol sur des traits, le bord de la route, celui d'en face, puis la route ; le reste dans les
//! réglages fins.

use coeur::simulation::alertes::Lieu;
use coeur::simulation::redressement::TraceDuBord;
use coeur::simulation::traits::{Allure, CalageTraits, RefusCalage, TRAITS_MIN};
use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align, Align2, Button, Color32, Layout, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use interface::theme::{COULEUR_ACCENT, nombre, nombre_signe, selecteur_segmente};

use crate::boite::fiche::{Ligne, bouton_bleu, gras, lignes};
use crate::dessus::vue_dessus::{EtatCalage, texte_raison};
use crate::simulation::calcul::{DISTANCES_DES_LARGEURS, Largeur};
use crate::simulation::panneau_composants::{
    PAS_AU_CENTIMETRE, aide, carte, compte, glissiere_en_metres, pastille, reglages_fins, titre,
    vigilance,
};
use crate::simulation::{DECALAGE_MAX, Pointage, Simulation};

/// Distance fiable (m) sous laquelle on conseille de caler sur des traits.
const DISTANCE_FIABLE_COURTE: f64 = 30.0;
/// Dessin des allures : hauteur du bouton, longueur de ligne montrée (m) et gris de la chaussée.
const HAUTEUR_D_UNE_ALLURE: f32 = 36.0;
const LONGUEUR_DESSINEE_M: f32 = 30.0;
const CHAUSSEE: Color32 = Color32::from_gray(70);
/// Raison de la glissière grisée.
const BORD_OPPOSE_CLIQUE: &str =
    "Le bord d'en face est cliqué : recommencez-le pour revenir à un tracé parallèle";
/// Raison du bouton grisé.
pub const SANS_REFERENCE: &str = "Cliquez d'abord le bord de la route";
/// Largeurs (cm) de l'unité u et leur emploi (IISR 7e partie, § C).
const UNITES_U: [(f64, &str, &str); 3] = [
    (
        5.0,
        "5 cm",
        "5 cm : toutes les autres routes (IISR 7e partie, § C) ; homogène sur tout l'itinéraire",
    ),
    (
        6.0,
        "6 cm",
        "6 cm : routes importantes, notamment à grande circulation (IISR 7e partie, § C) ; homogène sur tout \
         l'itinéraire",
    ),
    (
        7.5,
        "7,5 cm",
        "7,5 cm : routes à chaussées séparées ou à 4 voies de rase campagne (IISR 7e partie, § C) ; homogène sur tout \
         l'itinéraire",
    ),
];

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    aide(
        ui,
        "Montrez la route à Visura : tout ce que vous poserez aura la bonne taille, au bon endroit.",
    );
    le_sol(ui, simulation);
    le_bord(ui, simulation);
    le_bord_d_en_face(ui, simulation);
    la_route(ui, simulation);
    fins(ui, simulation);
}

/// Ce que dit une carte du calage.
struct Tache {
    outil: Pointage,
    numero: usize,
    nom: &'static str,
    faite: bool,
    points: usize,
}

/// Le titre de la carte, avec de quoi la prendre ; active, ses points, « Un point », « Recommencer » et « Terminer ».
fn carte_de_tache(
    ui: &mut Ui,
    simulation: &mut Simulation,
    tache: Tache,
    interdite: Option<&str>,
    contenu: impl FnOnce(&mut Ui, &mut Simulation, bool),
) {
    let active = simulation.pointage() == tache.outil;
    carte(ui, active, |ui| {
        ui.horizontal(|ui| {
            let (zone, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            pastille(ui, zone.center(), tache.numero, tache.faite, active);
            ui.label(gras(tache.nom));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if active {
                    let unite = if tache.outil == Pointage::Traits {
                        "trait"
                    } else {
                        "point"
                    };
                    let texte = compte(tache.points, unite);
                    ui.label(RichText::new(texte).small().weak());
                    return;
                }
                let libelle = if tache.points > 0 {
                    "Reprendre"
                } else {
                    "Cliquer"
                };
                let mut reponse = ui.add_enabled(interdite.is_none(), Button::new(libelle));
                if let Some(raison) = interdite {
                    reponse = reponse.on_disabled_hover_text(raison);
                }
                if reponse.clicked() {
                    simulation.choisir_le_pointage(tache.outil);
                }
            });
        });
        contenu(ui, simulation, active);
        if active {
            boutons_de_la_tache(ui, simulation);
        }
    });
}

fn boutons_de_la_tache(ui: &mut Ui, simulation: &mut Simulation) {
    let points = !simulation.points_en_cours().is_empty();
    ui.horizontal(|ui| {
        let vide = "Aucun point cliqué";
        if ui
            .add_enabled(points, Button::new("Un point"))
            .on_hover_text("Ôter le dernier point")
            .on_disabled_hover_text(vide)
            .clicked()
        {
            simulation.retirer_le_dernier_point();
        }
        if ui
            .add_enabled(points, Button::new("Recommencer"))
            .on_disabled_hover_text(vide)
            .clicked()
        {
            simulation.effacer_la_liste();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let libelle = if points { "Terminer" } else { "Passer" };
            if ui
                .add(bouton_bleu(libelle))
                .on_hover_text("Entrée")
                .clicked()
            {
                simulation.terminer();
            }
        });
    });
}

fn le_sol(ui: &mut Ui, simulation: &mut Simulation) {
    let traits = simulation.saisie().traits.len();
    let calage = simulation.calcul().and_then(|c| c.calage.clone());
    let tache = Tache {
        outil: Pointage::Traits,
        numero: 1,
        nom: "Le sol",
        faite: matches!(calage, Some(Ok(_))),
        points: traits,
    };
    carte_de_tache(ui, simulation, tache, None, |ui, simulation, _| {
        let fiable = simulation
            .calcul()
            .map(|c| (c.distance_fiable, c.sol.cale()));
        match &calage {
            Some(Ok(calage)) => aide(ui, &resume_du_calage(simulation, calage)),
            Some(Err(RefusCalage::PeriodeIndecise)) => aide(
                ui,
                "Pas encore assez pour connaître l'espacement des traits : cliquez le suivant, ou montrez à quoi \
                 ressemble la ligne.",
            ),
            Some(Err(refus)) if traits >= TRAITS_MIN => vigilance(ui, &refus.to_string()),
            _ if traits == 0 => aide(
                ui,
                &format!(
                    "Le début d'au moins {TRAITS_MIN} traits successifs d'une ligne discontinue, sans en sauter. Visura \
                     reconnaît leur espacement."
                ),
            ),
            _ => aide(
                ui,
                &format!("Cliqués : {traits} sur {TRAITS_MIN} au moins."),
            ),
        }
        let indecis = matches!(calage, Some(Err(RefusCalage::PeriodeIndecise)));
        if indecis || simulation.saisie().allure.is_some() {
            choix_de_l_allure(ui, simulation);
        }
        if let Some((distance, cale)) = fiable.filter(|&(d, _)| d < DISTANCE_FIABLE_COURTE) {
            let texte = format!("Distance fiable : {} m", nombre(distance, 0));
            if cale {
                vigilance(ui, &texte);
            } else {
                vigilance(ui, &format!("{texte}. Calez le sol sur des traits."));
            }
        }
        etat_du_sol_en_alerte(ui, simulation);
    });
}

/// « Calé sur 6 traits, un tous les 6,50 m. Fiable jusqu'à 62 m. »
fn resume_du_calage(simulation: &Simulation, calage: &CalageTraits) -> String {
    let fiable = simulation.calcul().map_or(0.0, |c| c.distance_fiable);
    format!(
        "Calé sur {} traits, un tous les {} m. Fiable jusqu'à {} m.",
        calage.traits,
        nombre(calage.periode, 2),
        nombre(fiable, 0)
    )
}

/// Ce du relief et de la pose qui doit se voir sans déplier.
fn etat_du_sol_en_alerte(ui: &mut Ui, simulation: &mut Simulation) {
    let Some(posee) = simulation.posee() else {
        aide(ui, "Calage de la photo en cours…");
        return;
    };
    if posee.etat == EtatCalage::NonCalee {
        vigilance(
            ui,
            "Photo non calée par Visura : calez le sol sur des traits avant de vous y fier.",
        );
    }
    if posee.pose.sol_plat.is_some() {
        return;
    }
    let mut reessayer = false;
    match simulation.relief() {
        None => aide(ui, "Lecture du relief en cours…"),
        Some(Ok(())) => {}
        Some(Err(raison)) => {
            vigilance(ui, &raison.texte());
            reessayer = raison.peut_reessayer() && ui.button("Réessayer").clicked();
        }
    }
    if reessayer {
        simulation.reessayer_la_lecture();
    }
}

/// Façon de relier les clics des deux bords, et l'écart de ceux du bord de chaussée à la ligne tracée.
fn choix_du_trace(ui: &mut Ui, simulation: &mut Simulation) {
    let actuel = simulation.saisie().trace;
    let mut trace = actuel;
    ui.label("Entre vos clics, la ligne est");
    selecteur_segmente(
        ui,
        &mut trace,
        &[
            (
                TraceDuBord::Redresse,
                "Redressée",
                "La plus régulière à la précision des clics : la peinture n'ondule pas",
            ),
            (
                TraceDuBord::ParLesClics,
                "Telle que cliquée",
                "Passe par chaque clic : pour un bord vraiment irrégulier",
            ),
        ],
    );
    if trace != actuel {
        simulation.choisir_le_trace(trace);
    }
    let ecart = simulation.calcul().and_then(|c| c.ecart_aux_clics);
    if let Some(ecart) = ecart.filter(|_| trace == TraceDuBord::Redresse) {
        aide(
            ui,
            &format!(
                "Vos clics s'écartent de {} m au plus de la ligne tracée.",
                nombre(ecart, 2)
            ),
        );
    }
}

fn points_hors_du_sol(ui: &mut Ui, hors: usize) {
    if hors > 0 {
        vigilance(ui, &format!("Points hors du sol, ignorés : {hors}"));
    }
}

fn le_bord(ui: &mut Ui, simulation: &mut Simulation) {
    let points = simulation.saisie().bord.len();
    let tache = Tache {
        outil: Pointage::Bord,
        numero: 2,
        nom: "Le bord de la route",
        faite: points >= 2,
        points,
    };
    carte_de_tache(ui, simulation, tache, None, |ui, simulation, active| {
        aide(ui, "Du côté de l'aménagement. 3 ou 4 points suffisent.");
        points_hors_du_sol(ui, simulation.calcul().map_or(0, |c| c.hors_du_sol));
        if active || points >= 2 {
            choix_du_trace(ui, simulation);
        }
    });
}

fn le_bord_d_en_face(ui: &mut Ui, simulation: &mut Simulation) {
    let points = simulation.saisie().bord_oppose.len();
    let interdite = (!simulation.reference_connue()).then_some(SANS_REFERENCE);
    let tache = Tache {
        outil: Pointage::BordOppose,
        numero: 3,
        nom: "Le bord d'en face",
        faite: points >= 2,
        points,
    };
    carte_de_tache(ui, simulation, tache, interdite, |ui, simulation, _| {
        if points >= 2 {
            aide(ui, &format!("{points} points : la largeur est mesurée."));
        } else {
            aide(ui, "Facultatif. Donne la largeur qui reste aux voitures.");
        }
        let hors = simulation.calcul().map_or(0, |c| c.hors_du_sol_oppose);
        points_hors_du_sol(ui, hors);
    });
}

fn la_route(ui: &mut Ui, simulation: &mut Simulation) {
    titre(ui, "La route");
    let mut reglages = simulation.affichage();
    selecteur_segmente(
        ui,
        &mut reglages.lieu,
        &[
            (
                Lieu::RaseCampagne,
                "Rase campagne",
                "Pour les alertes d'implantation des panneaux",
            ),
            (
                Lieu::Agglomeration,
                "Agglomération",
                "Pour les alertes d'implantation des panneaux",
            ),
        ],
    );
    ui.label("Largeur unité u");
    selecteur_segmente(
        ui,
        &mut reglages.u_cm,
        &UNITES_U.map(|(u, libelle, aide)| (u, libelle, aide)),
    );
    aide(
        ui,
        "Ces deux choix règlent les tailles proposées et les points à vérifier.",
    );
    if reglages != simulation.affichage() {
        simulation.regler_l_affichage(reglages);
    }
}

fn fins(ui: &mut Ui, simulation: &mut Simulation) {
    reglages_fins(ui, "fins du calage", "Tracé de contrôle", |ui| {
        if let Some(Ok(calage)) = simulation.calcul().and_then(|c| c.calage.as_ref()) {
            aide(ui, &texte_du_calage(calage));
        }
        titre(ui, "Tracé de contrôle");
        controle(ui, simulation);
        etat_du_relief(ui, simulation);
    });
}

/// Les allures possibles, dessinées ; recliquer celle qui est choisie l'enlève.
fn choix_de_l_allure(ui: &mut Ui, simulation: &mut Simulation) {
    let actuelle = simulation.saisie().allure;
    for allure in Allure::TOUTES {
        let choisie = actuelle == Some(allure);
        if ligne_dessinee(ui, allure, choisie).clicked() {
            simulation.choisir_l_allure((!choisie).then_some(allure));
        }
    }
}

fn texte_de_l_allure(allure: Allure) -> &'static str {
    match allure {
        Allure::VideCourt => "Vides plus courts que les traits",
        Allure::VideEgal => "Vides à peu près comme les traits",
        Allure::VideLong => "Vides bien plus longs que les traits",
    }
}

/// Bouton qui montre la ligne vue de dessus, à l'échelle, sur un fond de chaussée.
fn ligne_dessinee(ui: &mut Ui, allure: Allure, choisie: bool) -> Response {
    let texte = texte_de_l_allure(allure);
    let taille = vec2(ui.available_width(), HAUTEUR_D_UNE_ALLURE);
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, choisie, texte));
    let contour = if choisie {
        Stroke::new(2.0, COULEUR_ACCENT)
    } else if reponse.hovered() {
        ui.visuals().widgets.hovered.bg_stroke
    } else {
        Stroke::NONE
    };
    let peintre = ui.painter_at(zone);
    peintre.rect(zone, 4.0, CHAUSSEE, contour, StrokeKind::Inside);
    let modulation = allure.modulations()[0];
    let points_par_metre = zone.width() / LONGUEUR_DESSINEE_M;
    let trait_ = modulation.trait_m() as f32 * points_par_metre;
    let periode = modulation.periode() as f32 * points_par_metre;
    let mut gauche = zone.left() + 8.0;
    while gauche < zone.right() {
        let peinture = Rect::from_min_size(pos2(gauche, zone.top() + 7.0), vec2(trait_, 4.0));
        peintre.rect_filled(peinture, 0.0, Color32::WHITE);
        gauche += periode;
    }
    peintre.text(
        pos2(zone.center().x, zone.bottom() - 4.0),
        Align2::CENTER_BOTTOM,
        texte,
        TextStyle::Small.resolve(ui.style()),
        Color32::WHITE,
    );
    reponse
}

/// « Calé sur 6 traits : tangage +0,83°, hauteur −0,02 m, écart moyen 0,04 m ».
fn texte_du_calage(calage: &CalageTraits) -> String {
    let ecart = calage.ecarts.iter().map(|e| e.abs()).sum::<f64>() / calage.ecarts.len() as f64;
    format!(
        "Calé sur {} traits : tangage {}°, hauteur {} m, écart moyen {} m",
        calage.traits,
        nombre_signe(calage.correction.tangage, 2),
        nombre_signe(calage.correction.hauteur, 2),
        nombre(ecart, 2)
    )
}

fn etat_du_relief(ui: &mut Ui, simulation: &Simulation) {
    let Some(posee) = simulation.posee() else {
        return;
    };
    if let Some(raison) = posee.pose.sol_plat {
        aide(ui, &format!("Sol plat : {}", texte_raison(raison)));
    } else if simulation.relief().is_some_and(|r| r.is_ok()) {
        aide(ui, "Relief LiDAR HD lu");
    }
}

/// Le tracé parallèle au bord et la largeur qui les sépare.
pub fn controle(ui: &mut Ui, simulation: &mut Simulation) {
    let clique = simulation.bord_oppose_clique();
    ui.add_enabled_ui(!clique, |ui| reglage_du_trace(ui, simulation));
    if clique {
        aide(ui, BORD_OPPOSE_CLIQUE);
    }
    largeurs(ui, simulation);
}

fn reglage_du_trace(ui: &mut Ui, simulation: &mut Simulation) {
    let mut decalage = simulation.saisie().decalage;
    let change = glissiere_en_metres(
        ui,
        "trace",
        "Écart depuis le bord cliqué",
        &mut decalage,
        -DECALAGE_MAX..=DECALAGE_MAX,
        PAS_AU_CENTIMETRE,
        "Négatif : à gauche du véhicule. Molette : 1 cm par cran",
    );
    if change {
        simulation.regler_le_decalage(decalage);
    }
}

/// La largeur entre le bord et le tracé, avec son incertitude aux distances fiables.
fn largeurs(ui: &mut Ui, simulation: &Simulation) {
    let largeurs = simulation
        .calcul()
        .map_or([None; 4], |calcul| calcul.traces.largeurs);
    tableau_des_distances(ui, largeurs.map(|l| l.map(texte_de_la_largeur)));
    aide(
        ui,
        "« — » : au-delà de la distance fiable, hors des bords cliqués, ou sans ligne",
    );
}

/// « 5,36 m ± 0,19 m ».
fn texte_de_la_largeur(largeur: Largeur) -> String {
    format!(
        "{} m ± {} m",
        nombre(largeur.metres, 2),
        nombre(largeur.incertitude, 2)
    )
}

/// Une ligne « à … m » par distance des largeurs ; « — » sans valeur.
pub fn tableau_des_distances(ui: &mut Ui, valeurs: [Option<String>; 4]) {
    let libelles = DISTANCES_DES_LARGEURS.map(|d| format!("à {d} m"));
    let lignes_des_distances: Vec<Ligne> = libelles
        .iter()
        .zip(valeurs)
        .map(|(libelle, valeur)| Ligne::new(libelle, valeur.unwrap_or_else(|| "—".to_owned())))
        .collect();
    ui.scope(|ui| lignes(ui, &lignes_des_distances));
}

#[cfg(test)]
mod tests;
