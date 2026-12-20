// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fenêtre flottante du profil en travers : commandes, graphique et légende.

use std::sync::Arc;

use eframe::egui::containers::menu::{MenuButton, MenuConfig};
use eframe::egui::{
    Align, Button, Context, Frame, Id, Label, Layout, PopupCloseBehavior, ProgressBar, RichText,
    ScrollArea, Sense, Slider, Ui, Vec2, Window, pos2, vec2,
};
use interface::theme;
use services::ClientWeb;

use super::dessin::{self, Interaction};
use super::etat::{Etape, ProfilEnTravers, Survol};
use super::legende;
use super::preferences::{COUPES_VOISINES, Element, PAS_ZONE, ZONES};
use super::recalage::Recalage;
use super::saisie::{Saisie, nouveau_geste};
use super::scene::Sujet;
use crate::mesure_hauteur::Mesures;

/// Taille à la première ouverture (valeur de départ, à ajuster à l'essai) : egui retient ensuite taille et place.
const TAILLE: Vec2 = vec2(780.0, 460.0);
const TAILLE_MIN: Vec2 = vec2(420.0, 260.0);
/// Écart aux bords de l'application, à la première ouverture et agrandie.
const MARGE: f32 = 24.0;
/// Place réservée à la barre de titre.
const HAUTEUR_TITRE: f32 = 40.0;
/// Largeur de la légende : part de la fenêtre, et bornes.
const PART_LEGENDE: f32 = 0.28;
const LARGEUR_LEGENDE: std::ops::RangeInclusive<f32> = 240.0..=380.0;
const ECART: f32 = 8.0;

/// Photo dont la fenêtre montre le profil.
pub struct PhotoDuProfil<'a> {
    pub id: &'a str,
    /// Route, PR et commune, quand ils sont connus.
    pub lieu: Option<&'a str>,
}

/// Dessine la fenêtre, déplaçable par son titre et redimensionnable ; vrai s'il faut la fermer.
pub fn afficher(
    contexte: &Context,
    fenetre_parente: Option<&eframe::Frame>,
    client: &Arc<ClientWeb>,
    profil: &mut ProfilEnTravers,
    photo: Option<PhotoDuProfil>,
    mesures: &mut Mesures,
) -> bool {
    let place = contexte.content_rect().shrink(MARGE);
    let mut ouverte = true;
    let fenetre = Window::new(titre(profil, photo.as_ref()))
        .open(&mut ouverte)
        .collapsible(false);
    // Agrandie, la fenêtre a un autre identifiant : la taille et la place choisies sont retrouvées ensuite.
    let fenetre = if profil.agrandi {
        let cadre = Frame::window(&contexte.global_style()).total_margin().sum();
        let titre = vec2(0.0, HAUTEUR_TITRE);
        fenetre
            .id(Id::unique("profil_agrandi"))
            .fixed_pos(place.min)
            .fixed_size(place.size() - cadre - titre)
    } else {
        let depart = pos2(place.left(), place.bottom() - TAILLE.y - HAUTEUR_TITRE);
        fenetre
            .id(Id::unique("profil"))
            .default_pos(depart.max(place.min))
            .default_size(TAILLE.min(place.size()))
            .min_size(TAILLE_MIN)
            .resizable(true)
    };
    fenetre.show(contexte, |ui| {
        commandes(ui, fenetre_parente, profil, photo.as_ref(), mesures);
        rangee_analyse(ui, client, profil, photo.as_ref());
        contenu(ui, profil, photo.as_ref(), mesures);
    });
    !ouverte
}

/// Réglette, options, retour au calcul, légende, agrandissement et export.
fn commandes(
    ui: &mut Ui,
    fenetre_parente: Option<&eframe::Frame>,
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
    mesures: &mut Mesures,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Jusqu'à");
        ui.add(
            Slider::new(&mut profil.preferences.zone, ZONES)
                .step_by(PAS_ZONE)
                .fixed_decimals(0)
                .suffix(" m"),
        )
        .on_hover_text(
            "Distance examinée de part et d'autre du milieu de la chaussée, sans relire le terrain",
        );
        options(ui, profil, photo);
        bords_automatiques(ui, photo, mesures);
        ui.toggle_value(&mut profil.legende_ouverte, "Légende")
            .on_hover_text("Résultats en clair et lecture du graphique");
        ui.toggle_value(&mut profil.agrandi, "Agrandir")
            .on_hover_text("Donner au graphique presque toute la place");
        ui.separator();
        commandes_export(ui, fenetre_parente, profil, photo);
    });
}

fn commandes_export(
    ui: &mut Ui,
    fenetre_parente: Option<&eframe::Frame>,
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
) {
    let pret = photo.filter(|p| matches!(profil.etape(p.id), Etape::Pret(_)));
    let en_cours = profil.export.en_cours();
    let actif = pret.is_some() && !en_cours;
    let raison = if en_cours {
        "Un export du profil est déjà en cours"
    } else {
        "Le profil n'est pas prêt"
    };
    let clic_png = ui
        .add_enabled(actif, Button::new("PNG"))
        .on_hover_text("Enregistrer le graphique, avec son titre et sa légende, en image PNG")
        .on_disabled_hover_text(raison)
        .clicked();
    let clic_pdf = ui
        .add_enabled(actif, Button::new("PDF"))
        .on_hover_text("Enregistrer le graphique et sa légende sur une page A4 paysage vectorielle")
        .on_disabled_hover_text(raison)
        .clicked();

    let a_long = pret.is_some_and(|p| match profil.etape(p.id) {
        Etape::Pret(sujet) => sujet.profil.en_long.is_some(),
        _ => false,
    });
    ui.add_enabled(
        a_long,
        eframe::egui::Checkbox::new(
            &mut profil.preferences.pdf_en_long,
            "Profil en long (2e page)",
        ),
    )
    .on_hover_text("Ajouter au PDF une 2e page avec le profil en long (choix retenu)")
    .on_disabled_hover_text("Ce profil n'a pas de profil en long");

    let Some(photo) = pret.filter(|_| clic_png || clic_pdf) else {
        return;
    };
    let titre_fenetre = titre(profil, Some(photo));
    let lieu = photo
        .lieu
        .or_else(|| profil.nom_de_la_route(photo.id))
        .map(ToOwned::to_owned);
    let sombre = ui.visuals().dark_mode;
    let photo_id = photo.id.to_owned();
    let ctx = ui.ctx().clone();
    let mut export = std::mem::take(&mut profil.export);
    if let Etape::Pret(sujet) = profil.etape(&photo_id) {
        if clic_png {
            export.lancer_png(
                &ctx,
                fenetre_parente,
                &sujet,
                titre_fenetre,
                &photo_id,
                sombre,
            );
        } else if clic_pdf {
            let avec_long = profil.preferences.pdf_en_long && sujet.profil.en_long.is_some();
            export.lancer_pdf(
                &ctx,
                fenetre_parente,
                &sujet,
                lieu.as_deref(),
                &photo_id,
                avec_long,
            );
        }
    }
    profil.export = export;
}

/// Remet bords, accotements et talus à leur valeur calculée.
/// Rangée de l'analyse fine du nuage LiDAR HD : bouton, puis avancement, bilan ou échec.
fn rangee_analyse(
    ui: &mut Ui,
    client: &Arc<ClientWeb>,
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
) {
    let Some(photo) = photo else {
        return;
    };
    let pret = matches!(profil.etape(photo.id), Etape::Pret(_));
    let en_cours = profil.analyse_en_cours(photo.id).is_some();
    let faite = profil.analyse_faite(photo.id).is_some();
    let raison = if en_cours {
        "Lecture du nuage en cours"
    } else if faite {
        "L'analyse a déjà été faite pour cette photo"
    } else if !pret {
        "Le profil n'est pas prêt"
    } else {
        "Lire le nuage LiDAR HD sous ce travers"
    };
    let possible = pret && !en_cours && !faite;
    let bouton = ui
        .add_enabled(possible, Button::new("Analyse fine"))
        .on_hover_text(
            "Lit le nuage LiDAR HD autour du travers : herbe au sol, végétation, lignes blanches, \
             eau et séparateur de chaussée, lus à l'intensité du retour laser",
        )
        .on_disabled_hover_text(raison);
    if possible && bouton.clicked() {
        profil.lancer_analyse(ui.ctx(), client, photo.id);
        ui.ctx().request_repaint();
    }
    if let Some(avancement) = profil.analyse_en_cours(photo.id) {
        // La barre et le texte vivent pendant la lecture : l'interface se redessine d'elle-même.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(150));
        let avancee = avancement.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(super::analyse::Avancement { texte, part }) = avancee else {
            return;
        };
        match part {
            Some(part) => {
                // Fine : le pourcentage est déjà dit par le texte à côté.
                ui.add(ProgressBar::new(part).desired_height(6.0));
            }
            None => {
                ui.spinner();
            }
        }
        theme::note(ui, &texte);
    } else if let Some(erreur) = profil.echec_d_analyse(photo.id) {
        ui.label(
            RichText::new(format!("Analyse fine impossible : {erreur}"))
                .color(theme::texte_colore(ui, theme::COULEUR_VIGILANCE)),
        );
    } else if let Some(bilan) = profil.analyse_faite(photo.id) {
        theme::note(
            ui,
            &format!(
                "Nuage LiDAR HD : {} points du sol, {} requêtes, {:.1} Mo, {} s.",
                profil
                    .points_du_sol(photo.id)
                    .map_or("…".to_owned(), |points| points.to_string()),
                bilan.requetes,
                bilan.octets as f64 / 1e6,
                theme::nombre(bilan.secondes, 0)
            ),
        );
    }
    if let Some((texte, erreur)) = profil.export.message() {
        if erreur {
            ui.label(RichText::new(texte).color(theme::texte_colore(ui, theme::COULEUR_VIGILANCE)));
        } else {
            theme::note(ui, texte);
        }
    }
}

fn bords_automatiques(ui: &mut Ui, photo: Option<&PhotoDuProfil>, mesures: &mut Mesures) {
    let regle = photo.filter(|p| !mesures.recalages().de(p.id).est_automatique());
    let bouton = ui
        .add_enabled(regle.is_some(), Button::new("Bords automatiques"))
        .on_hover_text(
            "Remettre les bords, les accotements, la chute et le talus calculés (Ctrl+Z annule)",
        )
        .on_disabled_hover_text("Rien n'est réglé à la main sur cette photo");
    if let Some(photo) = regle.filter(|_| bouton.clicked()) {
        mesures.recaler_le_profil(photo.id, Recalage::default(), nouveau_geste());
        ui.ctx().request_repaint();
    }
}

fn titre(profil: &ProfilEnTravers, photo: Option<&PhotoDuProfil>) -> String {
    let lieu = photo.and_then(|p| p.lieu.or_else(|| profil.nom_de_la_route(p.id)));
    match lieu {
        Some(lieu) => format!("Profil en travers · {lieu}"),
        None => "Profil en travers".to_owned(),
    }
}

/// Menu des coupes et des éléments ; un élément que ce profil ne contient pas est grisé.
fn options(ui: &mut Ui, profil: &mut ProfilEnTravers, photo: Option<&PhotoDuProfil>) {
    let presents = match photo.map(|p| profil.etape(p.id)) {
        Some(Etape::Pret(sujet)) => Element::TOUS.map(|element| sujet.contient(element)),
        _ => [false; Element::TOUS.len()],
    };
    let au_clic_dehors = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    MenuButton::from_button(Button::new("Options"))
        .config(au_clic_dehors)
        .ui(ui, |ui| {
            theme::note(ui, "Coupes voisines, devant et derrière");
            for (distance, retenue) in COUPES_VOISINES
                .iter()
                .zip(&mut profil.preferences.coupes_voisines)
            {
                ui.checkbox(retenue, format!("À {distance:.0} m"))
                    .on_hover_text(
                        "Décochée, elle ne compte plus dans la chute, le talus ni le dévers",
                    );
            }
            ui.separator();
            theme::note(ui, "Éléments du graphique");
            for (element, present) in Element::TOUS.into_iter().zip(presents) {
                let mut montre = profil.preferences.montre(element);
                let case = ui.add_enabled(
                    present,
                    eframe::egui::Checkbox::new(&mut montre, element.libelle()),
                );
                if case
                    .on_disabled_hover_text("Ce profil n'en contient pas")
                    .changed()
                {
                    profil.preferences.montrer(element, montre);
                }
            }
            ui.separator();
            theme::note(ui, "Photo posée sur un pont");
            let mut ponts = profil.preferences.ponts_autorises;
            if ui
                .checkbox(&mut ponts, "Autoriser le profil sur les ponts")
                .on_hover_text(
                    "La route suit le tablier : le terrain du fond franchi reste dessous, \
                     bords à la largeur type, chutes de bord et dévers non mesurés",
                )
                .changed()
            {
                profil.poser_ponts_autorises(ponts);
            }
        });
}

/// Graphique, ou ce qui l'empêche d'être là.
fn contenu(
    ui: &mut Ui,
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
    mesures: &mut Mesures,
) {
    let Some(photo) = photo else {
        centrer(ui, |ui| {
            theme::statut(ui, "Ouvrez une photo pour voir son profil")
        });
        changer_le_survol(ui, profil, None);
        return;
    };
    // Sortis le temps du dessin, qui lit le reste de l'état.
    let mut scene = std::mem::take(&mut profil.scene);
    let mut saisie = std::mem::take(&mut profil.saisie);
    let (mut interaction, mut reessayer) = (Interaction::default(), false);
    match profil.etape(photo.id) {
        Etape::Pret(sujet) => {
            let legende = profil.legende_ouverte;
            let dessine = (profil.version(), profil.curseurs());
            let precedent = profil.survol;
            interaction = graphique_et_legende(ui, &sujet, (legende, precedent), |ui, place| {
                dessin::afficher(ui, place, &sujet, dessine, (&mut scene, &mut saisie))
            });
        }
        Etape::Lecture => centrer(ui, |ui| {
            saisie = Saisie::default();
            ui.horizontal(|ui| {
                ui.spinner();
                theme::statut(ui, "Lecture de la route et du terrain…");
            });
        }),
        Etape::Echec(echec) => centrer(ui, |ui| {
            theme::alerte(ui, theme::COULEUR_VIGILANCE, &echec.raison);
            reessayer = echec.relancable && ui.button("Réessayer").clicked();
        }),
    }
    (profil.scene, profil.saisie) = (scene, saisie);
    if let Some(geste) = interaction.geste {
        profil.regler(geste, mesures);
        ui.ctx().request_repaint();
    }
    if reessayer {
        profil.reessayer();
    }
    changer_le_survol(ui, profil, interaction.survol);
}

/// La carte, dessinée avant la fenêtre, montre le point survolé à l'image suivante.
fn changer_le_survol(ui: &Ui, profil: &mut ProfilEnTravers, survol: Option<Survol>) {
    if profil.survol != survol {
        profil.survol = survol;
        ui.ctx().request_repaint();
    }
}

fn centrer(ui: &mut Ui, contenu: impl FnOnce(&mut Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.35);
        contenu(ui);
    });
}

fn graphique_et_legende(
    ui: &mut Ui,
    sujet: &Sujet,
    (legende, survol): (bool, Option<Survol>),
    dessiner: impl FnOnce(&Ui, &eframe::egui::Response) -> Interaction,
) -> Interaction {
    let taille = ui.available_size();
    let largeur_legende = if legende {
        (taille.x * PART_LEGENDE).clamp(*LARGEUR_LEGENDE.start(), *LARGEUR_LEGENDE.end())
    } else {
        0.0
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = ECART;
        let largeur = (taille.x - largeur_legende - ECART).max(0.0);
        // Glissé, le graphique ne déplace pas la fenêtre : c'est le rôle de son titre
        let place = ui.allocate_response(vec2(largeur, taille.y), Sense::drag());
        let interaction = dessiner(ui, &place);
        if legende {
            ui.allocate_ui_with_layout(
                vec2(largeur_legende, taille.y),
                Layout::top_down(Align::Min),
                |ui| legende_en_clair(ui, sujet, survol, interaction.canopee),
            );
        }
        interaction
    })
    .inner
}

fn legende_en_clair(ui: &mut Ui, sujet: &Sujet, survol: Option<Survol>, canopee: bool) {
    ScrollArea::vertical()
        .id_salt("legende_profil")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let en_evidence = survol.and_then(|s| s.resultat).map(|r| r.cote);
            for ligne in legende::resultats(sujet) {
                let mut texte = RichText::new(format!("{} : {}", ligne.titre, ligne.texte));
                if ligne.vigilance {
                    texte = texte.color(theme::texte_colore(ui, theme::COULEUR_VIGILANCE));
                }
                if ligne.cote.is_some() && ligne.cote == en_evidence {
                    texte = texte.background_color(ui.visuals().widgets.hovered.weak_bg_fill);
                }
                ui.add(Label::new(texte).wrap());
            }
            ui.separator();
            for ligne in legende::lecture(sujet, canopee) {
                theme::note(ui, &ligne);
            }
        });
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Pos2, RawInput, Rect};

    use super::*;
    use crate::profil::etat::ProfilEnTravers;
    use crate::profil::preferences::Preferences;

    /// Un contenu plus grand que sa place élargirait la fenêtre à chaque image.
    #[test]
    fn la_fenetre_garde_sa_taille_d_une_image_a_l_autre() {
        let contexte = Context::default();
        theme::appliquer(&contexte);
        for (legende, agrandi) in [(false, false), (true, false), (true, true)] {
            let (mut profil, photo) = ProfilEnTravers::pret(Preferences::default());
            (profil.legende_ouverte, profil.agrandi) = (legende, agrandi);
            let id = Id::unique(if agrandi { "profil_agrandi" } else { "profil" });
            let tailles: Vec<Vec2> = (0..12)
                .map(|image| {
                    let entree = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))),
                        time: Some(f64::from(image)),
                        ..RawInput::default()
                    };
                    let client = Arc::new(ClientWeb::new(
                        services::Application {
                            dossier_cache: "visura",
                            agent: "Visura/essais",
                        },
                        None,
                    ));
                    let mut sortie = contexte.run_ui(entree, |ui| {
                        let photo = PhotoDuProfil {
                            id: &photo,
                            lieu: None,
                        };
                        assert!(!afficher(
                            ui.ctx(),
                            None,
                            &client,
                            &mut profil,
                            Some(photo),
                            &mut Mesures::default()
                        ));
                    });
                    sortie.textures_delta.clear();
                    let rect = contexte.memory(|m| m.area_rect(id)).expect("fenêtre");
                    assert!(contexte.content_rect().contains_rect(rect), "{rect:?}");
                    rect.size()
                })
                .collect();
            assert!((tailles[4] - tailles[11]).length() < 0.5, "{tailles:?}");
        }
    }
}
