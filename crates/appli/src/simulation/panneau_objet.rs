// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La page de l'objet choisi, qui prend la place de la liste : retour au projet, réglages essentiels, puis les
//! réglages fins. Les alertes s'affichent dans le pied du panneau (`panneau.rs`) pour ne pas décaler les réglages.
//! Celle d'un panneau est complétée par [`panneau_signaux`].

use coeur::simulation::alertes::{Alerte, Correction, Lieu, correction};
use coeur::simulation::lignes::TypeLigne;
use coeur::simulation::objets::{
    Aplat, Appui, BandeCyclable, Ligne, Marque, Motif, Objet, Panneau, Teinte,
};
use coeur::simulation::peinture::PROLONGEMENT_VERS_VEHICULE;
use eframe::egui::{
    Align, Button, Color32, ComboBox, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui,
    vec2,
};
use interface::theme::{self, COULEUR_VIGILANCE, nombre, selecteur_segmente};

use crate::boite::fiche::{bouton_icone, gras};
use crate::icones::Icone;
use crate::simulation::gestes::LARGEURS_DE_BANDE;
use crate::simulation::panneau_amenagement::nom_de_l_objet;
use crate::simulation::panneau_composants::{
    PAS_AU_CENTIMETRE, aide, glissiere_en_metres, reglages_fins,
};
use crate::simulation::{DECALAGE_MAX, Simulation, panneau_signaux};

/// Largeurs (en u) proposées pour une ligne.
const LARGEURS_DE_LIGNE_U: [f64; 3] = [2.0, 3.0, 5.0];
/// Bornes (m) de la largeur d'un aplat : choix de Visura.
const LARGEURS_D_APLAT: [f64; 2] = [0.3, 6.0];
/// Bornes (m) de l'intervalle entre figurines et pas d'un cran : choix de Visura.
const INTERVALLES: [f64; 2] = [5.0, 100.0];
const PAS_DE_L_INTERVALLE: f64 = 1.0;
/// Pas (m) du début, de la fin et de la distance.
pub const PAS_EN_LONG: f64 = 0.1;
/// Fin (m devant la caméra) proposée quand on en coche une : choix de Visura.
const FIN_PROPOSEE: f64 = 50.0;
const AIDE_AU_CENTIMETRE: &str = "Molette : 1 cm par cran";

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    let Some(rang) = simulation.objet_en_page() else {
        return;
    };
    let pose = simulation.objets()[rang];
    if !en_tete(ui, simulation, rang, pose.visible) {
        return;
    }
    ui.push_id(("objet", rang), |ui| match pose.objet {
        Objet::Panneau(_) => panneau_signaux::page(ui, simulation, rang),
        objet => autre_objet(ui, simulation, rang, objet),
    });
}

/// « ‹ Projet », l'œil, la copie et la corbeille ; faux si la page n'a plus d'objet.
fn en_tete(ui: &mut Ui, simulation: &mut Simulation, rang: usize, visible: bool) -> bool {
    let mut reste = true;
    ui.horizontal(|ui| {
        if ui.button("‹ Projet").on_hover_text("Échap").clicked() {
            simulation.deselectionner();
            reste = false;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if bouton_icone(ui, Icone::Supprimer, "Supprimer (Suppr)").clicked() {
                simulation.supprimer(rang);
                reste = false;
            }
            let possible = simulation.copie_de(rang);
            let clic = ui
                .add_enabled_ui(possible.is_ok(), |ui| {
                    bouton_icone(ui, Icone::Copier, "Dupliquer (Ctrl+D)")
                })
                .inner;
            match possible {
                Ok(_) if clic.clicked() => {
                    simulation.dupliquer(rang);
                    reste = false;
                }
                Ok(_) => {}
                Err(raison) => {
                    clic.on_disabled_hover_text(raison);
                }
            }
            let (icone, infobulle) = if visible {
                (Icone::Oeil, "Masquer")
            } else {
                (Icone::OeilFerme, "Voir")
            };
            if bouton_icone(ui, icone, infobulle).clicked() {
                simulation.basculer_la_visibilite(rang);
            }
        });
    });
    reste
}

/// Les alertes non gardées, puis la ligne de celles qu'on garde.
pub fn alertes(ui: &mut Ui, simulation: &mut Simulation, rang: usize) {
    let toutes = simulation.alertes_de_l_objet(rang);
    let a_voir = simulation.alertes_a_voir(rang);
    for alerte in &a_voir {
        bloc_d_alerte(ui, simulation, rang, alerte);
    }
    if toutes.len() > a_voir.len() {
        ui.horizontal(|ui| {
            theme::icone_attention(ui, 14.0);
            ui.label(RichText::new("Gardé par votre choix ·").small().weak());
            if ui.link(RichText::new("Revoir").small()).clicked() {
                simulation.revoir(rang);
            }
        });
    }
}

/// La correction en un clic d'une alerte de panneau, quand elle est simple et sûre.
pub fn correction_possible(
    simulation: &Simulation,
    rang: usize,
    alerte: &Alerte,
) -> Option<(Correction, Panneau)> {
    let Objet::Panneau(panneau) = simulation.objets().get(rang)?.objet else {
        return None;
    };
    let affichage = simulation.affichage();
    let milieu = simulation
        .calcul()?
        .milieu(simulation.objets(), affichage.u_cm);
    if milieu.is_none() && panneau.carrefour.is_none() {
        return None;
    }
    let oppose = |s| milieu.as_ref().map_or(0.0, |m| m.oppose(s));
    correction(
        &panneau,
        alerte.regle,
        affichage.lieu,
        &oppose,
        &simulation.dimensions_importees(),
    )
    .filter(|(_, corrige)| corrige.decalage.abs() <= DECALAGE_MAX)
}

fn texte_de_la_correction(correction: Correction) -> String {
    let metres = |m: f64| {
        let decimales = if (m - m.round()).abs() < 1e-9 { 0 } else { 2 };
        format!("{} m", nombre(m, decimales))
    };
    match correction {
        Correction::Distance(d) => format!("Placer à {}", metres(d)),
        Correction::Hauteur(h) => format!("Mettre à {} m", nombre(h, 2)),
        Correction::Gamme(gamme) => format!("Passer en {}", gamme.nom()),
        Correction::Intervalle(i) => format!("Espacer de {}", metres(i)),
    }
}

/// Un titre court pour chaque règle.
fn titre_de_l_alerte(alerte: &Alerte, lieu: Lieu) -> &'static str {
    use coeur::simulation::alertes::Regle;
    match alerte.regle {
        Regle::PanneauTropPres => "Trop près de la route.",
        Regle::SupportTropPres => "Un peu près de la route.",
        Regle::SupportExclusif => "Support à un seul panneau.",
        Regle::TropBas => "Un peu bas.",
        Regle::TropHaut if lieu == Lieu::Agglomeration => "Un peu haut.",
        Regle::TropHaut => "Trop haut.",
        Regle::Miniature => "Gamme réservée.",
        Regle::J1Serrees => "Balises serrées.",
        Regle::AplatSeul => "Sans marquage.",
    }
}

fn bloc_d_alerte(ui: &mut Ui, simulation: &mut Simulation, rang: usize, alerte: &Alerte) {
    let possible = correction_possible(simulation, rang, alerte);
    let titre = titre_de_l_alerte(alerte, simulation.affichage().lieu);
    let fond = COULEUR_VIGILANCE.gamma_multiply(0.14);
    let cadre = Frame::NONE
        .fill(fond)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin {
            left: 12,
            right: 8,
            top: 7,
            bottom: 7,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(gras(titre));
            ui.label(alerte.texte);
            ui.label(RichText::new(alerte.source).small().weak());
            ui.horizontal_wrapped(|ui| {
                if let Some((correction, corrige)) = possible {
                    let texte =
                        RichText::new(texte_de_la_correction(correction)).color(Color32::BLACK);
                    if ui.add(Button::new(texte).fill(COULEUR_VIGILANCE)).clicked() {
                        simulation.corriger(rang, corrige);
                    }
                }
                if ui
                    .button("Garder ici")
                    .on_hover_text("Ne plus compter ce point à vérifier pour cet objet")
                    .clicked()
                {
                    simulation.garder(rang, alerte.regle);
                }
            });
        });
    let zone = cadre.response.rect;
    let bord = zone.left() + 1.5;
    ui.painter()
        .vline(bord, zone.y_range(), Stroke::new(3.0, COULEUR_VIGILANCE));
    ui.add_space(2.0);
}

/// Distance au bord de la route, positive vers `sens` ; `decalage` est compté depuis la référence.
pub fn distance_au_bord(ui: &mut Ui, decalage: &mut f64, sens: f64, au_dela: &str) {
    let mut distance = sens * *decalage;
    let libelle = if distance < 0.0 {
        format!("Distance au bord de la route (− : {au_dela})")
    } else {
        "Distance au bord de la route".to_owned()
    };
    if glissiere_en_metres(
        ui,
        "distance au bord",
        &libelle,
        &mut distance,
        -DECALAGE_MAX..=DECALAGE_MAX,
        PAS_AU_CENTIMETRE,
        AIDE_AU_CENTIMETRE,
    ) {
        *decalage = sens * distance;
    }
}

/// L'abscisse, dans les bouts de la ligne de référence.
pub fn devant_la_camera(ui: &mut Ui, abscisse: &mut f64, etendue: Option<[f64; 2]>) {
    let Some([min, max]) = etendue else {
        return;
    };
    let libelle = if *abscisse < 0.0 {
        "Devant la caméra (− : derrière)"
    } else {
        "Devant la caméra"
    };
    glissiere_en_metres(
        ui,
        "devant",
        libelle,
        abscisse,
        min..=max,
        PAS_EN_LONG,
        "Le long de la route. Molette : 0,10 m par cran",
    );
}

/// La page d'un objet au sol.
fn autre_objet(ui: &mut Ui, simulation: &mut Simulation, rang: usize, depart: Objet) {
    let cote = simulation.cote_de_la_chaussee();
    let brut = simulation.calcul().and_then(|calcul| calcul.etendue());
    let etendue = brut.map(|(premier, dernier)| [premier.floor(), dernier.ceil()]);
    let etendue_ruban = brut.map(|(premier, dernier)| {
        [
            premier.min(-PROLONGEMENT_VERS_VEHICULE).floor(),
            dernier.ceil(),
        ]
    });
    ui.label(gras(&nom_de_l_objet(simulation, &depart)));
    let mut objet = depart;
    let mut appui = None;
    match &mut objet {
        Objet::Bande(bande) => page_de_la_bande(ui, bande, etendue_ruban),
        Objet::Ligne(ligne) => appui = page_de_la_ligne(ui, ligne, etendue_ruban, cote),
        Objet::Marque(marque) => page_de_la_marque(ui, marque, etendue, cote),
        Objet::Aplat(aplat) => page_de_l_aplat(ui, aplat, etendue_ruban, cote),
        Objet::Panneau(_) => {}
    }
    if let Some(appui) = appui {
        simulation.placer_depuis(rang, appui);
    } else if objet != depart {
        simulation.changer(rang, objet);
    }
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
        glissiere_en_metres(
            ui,
            libelle,
            libelle,
            v,
            min..=max,
            PAS_EN_LONG,
            "Molette : 0,10 m par cran",
        );
    }
}

/// « de 3,0 m à 40,0 m », ou « sur toute la ligne ».
fn resume_en_long(debut: Option<f64>, fin: Option<f64>) -> String {
    let metres = |m: f64| format!("{} m", nombre(m, 1));
    match (debut, fin) {
        (None, None) => "sur toute la longueur".to_owned(),
        (Some(d), None) => format!("à partir de {}", metres(d)),
        (None, Some(f)) => format!("jusqu'à {}", metres(f)),
        (Some(d), Some(f)) => format!("de {} à {}", metres(d), metres(f)),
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

fn page_de_la_bande(ui: &mut Ui, bande: &mut BandeCyclable, etendue: Option<[f64; 2]>) {
    let [min, max] = LARGEURS_DE_BANDE;
    glissiere_en_metres(
        ui,
        "largeur",
        "Largeur",
        &mut bande.largeur,
        min..=max,
        PAS_AU_CENTIMETRE,
        AIDE_AU_CENTIMETRE,
    );
    ui.checkbox(&mut bande.figurines, "Figurines vélo");
    if bande.figurines {
        let [min, max] = INTERVALLES;
        glissiere_en_metres(
            ui,
            "intervalle",
            "Intervalle entre les vélos",
            &mut bande.intervalle,
            min..=max,
            PAS_DE_L_INTERVALLE,
            "Molette : 1 m par cran",
        );
    }
    let resume = resume_en_long(bande.debut, bande.fin);
    reglages_fins(ui, "fins de la bande", &resume, |ui| {
        bornes_en_long(ui, &mut bande.debut, &mut bande.fin, etendue);
    });
}

/// La page d'une ligne ; l'appui choisi s'il change.
fn page_de_la_ligne(
    ui: &mut Ui,
    ligne: &mut Ligne,
    etendue: Option<[f64; 2]>,
    cote: f64,
) -> Option<Appui> {
    ui.label("Type");
    let types = TypeLigne::TOUS.map(|t| (t, t.nom(), t.nom()));
    selecteur_segmente(ui, &mut ligne.type_ligne, &types);
    ui.label("Largeur");
    let largeurs = LARGEURS_DE_LIGNE_U.map(|u| (u, format!("{}u", nombre(u, 0))));
    selecteur_segmente(
        ui,
        &mut ligne.largeur_u,
        &std::array::from_fn::<_, 3, _>(|i| (largeurs[i].0, largeurs[i].1.as_str(), "En unités u")),
    );
    match ligne.appui {
        Appui::Bord => distance_au_bord(ui, &mut ligne.decalage, cote, "sur l'accotement"),
        // Depuis le milieu, le décalage se compte de part et d'autre
        Appui::Milieu => {
            glissiere_en_metres(
                ui,
                "milieu",
                "Écart au milieu de la chaussée (+ : à droite)",
                &mut ligne.decalage,
                -DECALAGE_MAX..=DECALAGE_MAX,
                PAS_AU_CENTIMETRE,
                AIDE_AU_CENTIMETRE,
            );
        }
    }
    let mut appui = ligne.appui;
    let resume = format!(
        "{} · {}",
        match appui {
            Appui::Bord => "placée depuis le bord",
            Appui::Milieu => "placée depuis le milieu",
        },
        resume_en_long(ligne.debut, ligne.fin)
    );
    reglages_fins(ui, "fins de la ligne", &resume, |ui| {
        ui.label("Placée depuis");
        selecteur_segmente(
            ui,
            &mut appui,
            &[
                (Appui::Bord, "le bord", "Du bord de chaussée cliqué"),
                (
                    Appui::Milieu,
                    "le milieu",
                    "Le milieu de la largeur laissée aux voitures, entre la bande cyclable et le bord d'en face",
                ),
            ],
        );
        bornes_en_long(ui, &mut ligne.debut, &mut ligne.fin, etendue);
    });
    (appui != ligne.appui).then_some(appui)
}

fn page_de_la_marque(ui: &mut Ui, marque: &mut Marque, etendue: Option<[f64; 2]>, cote: f64) {
    ui.label("Motif");
    ComboBox::from_id_salt("motif")
        .width(ui.available_width() - 16.0)
        .selected_text(marque.motif.nom())
        .show_ui(ui, |ui| {
            for motif in Motif::TOUS {
                ui.selectable_value(&mut marque.motif, motif, motif.nom());
            }
        });
    distance_au_bord(ui, &mut marque.decalage, cote, "sur l'accotement");
    devant_la_camera(ui, &mut marque.abscisse, etendue);
    ui.checkbox(
        &mut marque.retournee,
        "Retourné (lu en venant de l'autre sens)",
    );
}

fn page_de_l_aplat(ui: &mut Ui, aplat: &mut Aplat, etendue: Option<[f64; 2]>, cote: f64) {
    ui.label("Teinte");
    let teintes = Teinte::TOUTES.map(|t| (t, t.nom(), t.nom()));
    selecteur_segmente(ui, &mut aplat.teinte, &teintes);
    let [min, max] = LARGEURS_D_APLAT;
    glissiere_en_metres(
        ui,
        "largeur",
        "Largeur",
        &mut aplat.largeur,
        min..=max,
        PAS_AU_CENTIMETRE,
        AIDE_AU_CENTIMETRE,
    );
    distance_au_bord(ui, &mut aplat.decalage, cote, "sur l'accotement");
    aide(ui, "La distance va jusqu'au milieu du revêtement.");
    let resume = resume_en_long(aplat.debut, aplat.fin);
    reglages_fins(ui, "fins de l'aplat", &resume, |ui| {
        bornes_en_long(ui, &mut aplat.debut, &mut aplat.fin, etendue);
    });
    ui.add_space(vec2(0.0, 2.0).y);
}
