// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étape « Aménager » : les tuiles d'ajout, la liste de ce qui est dans le projet et la coupe de la route. La page d'un
//! objet est dans [`panneau_objet`](crate::simulation::panneau_objet).

use coeur::simulation::alertes::Regle;
use coeur::simulation::lignes::TypeLigne;
use coeur::simulation::objets::{
    Aplat, Appui, BandeCyclable, LARGEUR_LIGNE_DE_BANDE_U, Ligne, Marque, Objet, Panneau,
    largeur_de_ligne, largeur_restante,
};
use eframe::egui::{Align2, Color32, FontId, Id, Rect, Sense, TextStyle, Ui, pos2, vec2};
use interface::theme::{self, COULEUR_ACCENT, nombre};

use crate::boite::fiche::gras;
use crate::icones::Icone;
use crate::simulation::calcul::Largeur;
use crate::simulation::catalogue::Geste;
use crate::simulation::dessin::a_tant_de_vous;
use crate::simulation::etape::Etape;
use crate::simulation::panneau_caler::{SANS_REFERENCE, tableau_des_distances};
use crate::simulation::panneau_composants::{
    Demande, LigneDeListe, Vignette, aide, largeur_de_tuile, ligne_de_liste, titre, tuile,
    vigilance,
};
use crate::simulation::{Pointage, Simulation, panneau_signaux};

/// Largeur (u) de l'axe posé au milieu : celle d'un axe sur une route ordinaire (IISR 7e partie).
const LARGEUR_D_AXE_U: f64 = 2.0;
/// Largeur (m) sous laquelle la chaussée restante est signalée : deux voies de 2,50 m, repère de Visura.
const LARGEUR_RESTANTE_MIN: f64 = 5.0;
const REPERE: &str = "Repère de Visura (2 × 2,50 m), pas une règle";

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    ajouts(ui, simulation);
    if let Some(message) = simulation.message_de_l_import() {
        vigilance(ui, message);
    }
    liste(ui, simulation);
    coupe_de_la_route(ui, simulation);
}

/// Les six tuiles « Ajouter ».
fn ajouts(ui: &mut Ui, simulation: &mut Simulation) {
    titre(ui, "Ajouter");
    let reference = simulation.reference_connue();
    // Un panneau se pose aussi sans bord de route, au carrefour : la photo calée suffit
    let calee = simulation.calcul().is_some();
    let largeur = largeur_de_tuile(ui);
    let id_choix = Id::unique("simulation : choix de ligne");
    let mut choix_de_ligne =
        reference && ui.data(|d| d.get_temp::<bool>(id_choix)).unwrap_or(false);
    let proposer = |ui: &mut Ui, actif: bool, icone, libelle, choisie| {
        ui.add_enabled_ui(actif, |ui| tuile(ui, icone, libelle, largeur, choisie))
            .inner
            .on_disabled_hover_text(SANS_REFERENCE)
    };
    ui.horizontal(|ui| {
        if proposer(ui, reference, Icone::Bande, "Bande cyclable", false).clicked() {
            choix_de_ligne = false;
            simulation.ajouter(Objet::Bande(BandeCyclable::default()));
        }
        if proposer(ui, calee, Icone::Panneau, "Panneau…", false).clicked() {
            choix_de_ligne = false;
            simulation.ouvrir_le_catalogue(Geste::Ajouter);
        }
        if proposer(ui, reference, Icone::LigneAuSol, "Ligne", choix_de_ligne).clicked() {
            choix_de_ligne = !choix_de_ligne;
        }
    });
    if choix_de_ligne {
        ui.horizontal(|ui| {
            if menu_de_ligne(ui, simulation) {
                choix_de_ligne = false;
            }
        });
    }
    ui.horizontal(|ui| {
        if proposer(
            ui,
            reference,
            Icone::MarqueAuSol,
            "Flèche, vélo au sol",
            false,
        )
        .clicked()
        {
            choix_de_ligne = false;
            simulation.ajouter(Objet::Marque(Marque::default()));
        }
        if proposer(
            ui,
            reference,
            Icone::Revetement,
            "Revêtement de couleur",
            false,
        )
        .clicked()
        {
            choix_de_ligne = false;
            simulation.ajouter(Objet::Aplat(Aplat::default()));
        }
        if proposer(ui, calee, Icone::Importer, "Dessin importé…", false)
            .on_hover_text("SVG (au 1:5 de préférence), PNG ou JPEG")
            .clicked()
        {
            choix_de_ligne = false;
            simulation.demander_un_import();
        }
    });
    ui.data_mut(|d| d.insert_temp(id_choix, choix_de_ligne));
}

fn menu_de_ligne(ui: &mut Ui, simulation: &mut Simulation) -> bool {
    let mut choisi = false;
    if ui.button("Ligne de bord").clicked() {
        simulation.ajouter(Objet::Ligne(Ligne::default()));
        choisi = true;
    }
    if ui.button("Axe au milieu").clicked() {
        simulation.ajouter(Objet::Ligne(Ligne {
            type_ligne: TypeLigne::T1,
            largeur_u: LARGEUR_D_AXE_U,
            decalage: 0.0,
            appui: Appui::Milieu,
            ..Ligne::default()
        }));
        choisi = true;
    }
    choisi
}

/// Le nom en clair d'un objet, pour la liste et sa page.
pub fn nom_de_l_objet(simulation: &Simulation, objet: &Objet) -> String {
    match objet {
        Objet::Bande(_) => "Bande cyclable".to_owned(),
        Objet::Ligne(ligne) => match ligne.appui {
            Appui::Milieu => "Axe au milieu".to_owned(),
            Appui::Bord => "Ligne de bord".to_owned(),
        },
        Objet::Marque(marque) => {
            let nom = marque.motif.nom();
            let mut lettres = nom.chars();
            lettres.next().map_or_else(String::new, |premiere| {
                premiere.to_uppercase().chain(lettres).collect()
            })
        }
        Objet::Panneau(panneau) => panneau_signaux::nom_du_panneau(simulation, panneau),
        Objet::Aplat(aplat) => format!("Revêtement {}", aplat.teinte.nom()),
    }
}

fn vignette(objet: &Objet) -> Vignette {
    match objet {
        Objet::Bande(_) => Vignette::Icone(Icone::Bande),
        Objet::Ligne(_) => Vignette::Icone(Icone::LigneAuSol),
        Objet::Marque(_) => Vignette::Icone(Icone::MarqueAuSol),
        Objet::Aplat(_) => Vignette::Icone(Icone::Revetement),
        Objet::Panneau(Panneau { dessins, .. }) => {
            dessins[0].map_or(Vignette::Icone(Icone::Panneau), Vignette::Dessin)
        }
    }
}

/// « à 1,27 m du bord », ou « , côté chaussée » quand le pied y est.
pub fn texte_du_recul(distance: f64) -> String {
    let metres = nombre(distance.abs(), 2);
    if distance < 0.0 {
        format!("à {metres} m du bord, côté chaussée")
    } else {
        format!("à {metres} m du bord")
    }
}

/// La seconde ligne : l'essentiel de l'objet.
fn detail(simulation: &Simulation, rang: usize, objet: &Objet) -> String {
    let cote = simulation.cote_de_la_chaussee();
    let mut texte = match objet {
        Objet::Bande(bande) => {
            let largeur = format!("{} m", nombre(bande.largeur, 2));
            if bande.figurines {
                let intervalle = nombre(bande.intervalle, 0);
                format!("{largeur} · un vélo tous les {intervalle} m")
            } else {
                largeur
            }
        }
        Objet::Ligne(ligne) => {
            let type_ligne = format!(
                "{} · {}u",
                ligne.type_ligne.nom(),
                nombre(ligne.largeur_u, 0)
            );
            match ligne.appui {
                Appui::Milieu => type_ligne,
                Appui::Bord => format!("{type_ligne} · {}", texte_du_recul(cote * ligne.decalage)),
            }
        }
        Objet::Marque(marque) => format!("à {} m devant", nombre(marque.abscisse, 1)),
        Objet::Aplat(aplat) => format!("{} m de large", nombre(aplat.largeur, 2)),
        Objet::Panneau(Panneau {
            carrefour: Some(carrefour),
            ..
        }) => {
            let mut texte = "au carrefour".to_owned();
            if let Some(calcul) = simulation.calcul() {
                let distance = carrefour.distance(calcul.sol.pose().position);
                texte = format!("{texte} · {}", a_tant_de_vous(distance));
            }
            if !simulation.alertes_a_voir(rang).is_empty() {
                texte.push_str(" · à vérifier");
            }
            texte
        }
        Objet::Panneau(panneau) => {
            let recul = texte_du_recul(-cote * panneau.decalage);
            let alertes = simulation.alertes_a_voir(rang);
            let pres = |r| matches!(r, Regle::PanneauTropPres | Regle::SupportTropPres);
            if alertes.iter().any(|a| pres(a.regle)) {
                format!("{recul} · trop près")
            } else if !alertes.is_empty() {
                format!("{recul} · à vérifier")
            } else {
                format!("{recul} · {} m devant", nombre(panneau.abscisse, 1))
            }
        }
    };
    if simulation.hors_de_cette_vue(objet) {
        texte.push_str(" · hors de cette vue");
    }
    texte
}

fn liste(ui: &mut Ui, simulation: &mut Simulation) {
    titre(ui, "Dans le projet");
    if simulation.objets().is_empty() {
        aide(ui, "Rien pour l'instant : ajoutez un objet ci-dessus.");
        return;
    }
    let objets: Vec<_> = simulation.objets().to_vec();
    let mut demande = None;
    for (rang, pose) in objets.iter().enumerate() {
        let ligne = LigneDeListe {
            vignette: vignette(&pose.objet),
            nom: nom_de_l_objet(simulation, &pose.objet),
            detail: detail(simulation, rang, &pose.objet),
            alerte: pose.visible && !simulation.alertes_a_voir(rang).is_empty(),
            visible: pose.visible,
            dupliquer: Some(simulation.copie_de(rang).map(|_| ())),
            choisie: false,
            infobulle: "Régler",
        };
        if let Some(d) = ligne_de_liste(ui, simulation, ligne) {
            demande = Some((rang, d));
        }
    }
    match demande {
        Some((rang, Demande::Choisir)) => simulation.choisir(rang),
        Some((rang, Demande::Basculer)) => simulation.basculer_la_visibilite(rang),
        Some((rang, Demande::Dupliquer)) => simulation.dupliquer(rang),
        Some((rang, Demande::Supprimer)) => simulation.supprimer(rang),
        None => {}
    }
}

/// La largeur de la route, partagée entre voitures et vélos, quand une bande est visible.
fn coupe_de_la_route(ui: &mut Ui, simulation: &mut Simulation) {
    let objets = simulation.objets();
    let bande = objets.iter().find_map(|pose| match pose.objet {
        Objet::Bande(bande) if pose.visible => Some(bande),
        _ => None,
    });
    let Some((bande, calcul)) = bande.zip(simulation.calcul()) else {
        return;
    };
    if calcul.bord_oppose.is_none() && simulation.trace_a_sa_place() {
        largeur_inconnue(ui, simulation);
        return;
    }
    let u_cm = simulation.affichage().u_cm;
    let restante = |chaussee: f64| largeur_restante(chaussee, objets, u_cm);
    titre(ui, "Largeur de la route");
    let avec_bord_oppose = calcul.bord_oppose.is_some();
    let connue = if avec_bord_oppose {
        calcul.traces.largeurs.iter().copied().flatten().next()
    } else {
        Some(Largeur {
            metres: calcul.traces.decalage.abs(),
            incertitude: calcul.traces.largeurs[0].map_or(0.0, |l| l.incertitude),
        })
    };
    if let Some(chaussee) = connue {
        let ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, u_cm);
        let voitures = restante(chaussee.metres);
        barre(ui, chaussee.metres, voitures, bande.largeur, ligne);
        // Avec le bord d'en face, le tableau dit déjà la largeur à chaque distance
        if !avec_bord_oppose {
            let incertitude = if chaussee.incertitude > 0.0 {
                format!(" ± {} m", nombre(chaussee.incertitude, 2))
            } else {
                String::new()
            };
            aide(
                ui,
                &format!(
                    "Voitures {} m{incertitude}, soit 2 × {} m, sur {} m",
                    nombre(voitures, 2),
                    nombre(voitures / 2.0, 2),
                    nombre(chaussee.metres, 2)
                ),
            );
        }
        if voitures < LARGEUR_RESTANTE_MIN && !avec_bord_oppose {
            vigilance(ui, &format!("Largeur restante étroite. {REPERE}"));
        }
    }
    if avec_bord_oppose {
        restantes_aux_distances(ui, calcul.traces.largeurs, restante);
    } else {
        aide(
            ui,
            "Jusqu'au tracé bleu, supposé parallèle : cliquez le bord d'en face si la route change de largeur.",
        );
    }
}

/// Le bord d'en face n'est pas montré : sa tâche plutôt qu'une largeur inventée.
fn largeur_inconnue(ui: &mut Ui, simulation: &mut Simulation) {
    titre(ui, "Largeur de la route");
    aide(
        ui,
        "Montrez le bord d'en face pour connaître la largeur qui reste aux voitures.",
    );
    if ui.button("Cliquer le bord d'en face").clicked() {
        simulation.aller_a(Etape::Caler);
        simulation.choisir_le_pointage(Pointage::BordOppose);
    }
}

/// La barre : les voitures en gris, la ligne en blanc, les vélos en bleu.
fn barre(ui: &mut Ui, chaussee: f64, voitures: f64, velos: f64, ligne: f64) {
    if chaussee <= 0.0 {
        return;
    }
    let largeur = ui.available_width();
    let (zone, _) = ui.allocate_exact_size(vec2(largeur, 36.0), Sense::hover());
    let part = |metres: f64| (metres / chaussee).clamp(0.0, 1.0) as f32 * largeur;
    let couleur = ui.visuals().text_color();
    let police = FontId::new(
        TextStyle::Body.resolve(ui.style()).size,
        theme::famille_grasse(),
    );
    let texte = |position, ancre, contenu: String| {
        ui.painter()
            .text(position, ancre, contenu, police.clone(), couleur);
    };
    texte(
        pos2(zone.left() + part(voitures) / 2.0, zone.top()),
        Align2::CENTER_TOP,
        format!("Voitures {} m", nombre(voitures, 2)),
    );
    texte(
        pos2(zone.right(), zone.top()),
        Align2::RIGHT_TOP,
        format!("Vélos {} m", nombre(velos, 2)),
    );
    let bas = Rect::from_min_max(pos2(zone.left(), zone.bottom() - 12.0), zone.right_bottom());
    let gris = ui.visuals().widgets.inactive.bg_fill;
    ui.painter().rect_filled(bas, 0.0, gris);
    let debut_de_la_ligne = bas.left() + part(voitures);
    let debut_des_velos = debut_de_la_ligne + part(ligne);
    let tranche = |gauche, droite| Rect::from_x_y_ranges(gauche..=droite, bas.y_range());
    ui.painter().rect_filled(
        tranche(debut_de_la_ligne, debut_des_velos),
        0.0,
        Color32::WHITE,
    );
    ui.painter()
        .rect_filled(tranche(debut_des_velos, bas.right()), 0.0, COULEUR_ACCENT);
    let axe = bas.left() + part(voitures) / 2.0;
    ui.painter()
        .vline(axe, bas.y_range(), (1.5, ui.visuals().strong_text_color()));
}

/// La chaussée restante à chacune des distances, la route n'ayant pas partout la même largeur.
fn restantes_aux_distances(
    ui: &mut Ui,
    largeurs: [Option<Largeur>; 4],
    restante: impl Fn(f64) -> f64,
) {
    let restantes = largeurs.map(|l| l.map(|l| (restante(l.metres), l.incertitude)));
    ui.label(gras("Largeur restante"));
    tableau_des_distances(
        ui,
        restantes.map(|r| r.map(|(metres, u)| texte_de_la_restante(metres, u))),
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
fn texte_de_la_restante(restante: f64, incertitude: f64) -> String {
    format!(
        "{} m ± {} m, soit 2 × {} m",
        nombre(restante, 2),
        nombre(incertitude, 2),
        nombre(restante / 2.0, 2)
    )
}
