// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fenêtre flottante du profil en travers : commandes, graphique et légende.

use std::sync::Arc;

use eframe::egui::{
    Align, Button, Context, Frame, Id, Label, Layout, Popup, PopupCloseBehavior, ProgressBar,
    RichText, ScrollArea, Sense, Slider, Ui, Vec2, Window, pos2, vec2,
};
use geo::geodesie::LonLat;
use interface::theme;
use services::ClientWeb;

use super::dessin::{self, Interaction};
use super::etat::{Etape, ProfilEnTravers, Survol};
use super::legende;
use super::preferences::{COUPES_VOISINES, Element, PAS_ZONE, ZONES};
use super::recalage::Recalage;
use super::saisie::{Saisie, nouveau_geste};
use super::scene::Sujet;
use crate::boite::fiche::{interrupteur, intertitre};
use crate::carte::barre_outils_carte::{self, bouton_de_barre};
use crate::icones::Icone;
use crate::mesures::mesure_hauteur::Mesures;
use crate::photo::rendu_photo::CopieVignette;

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
/// Réglette courte : les commandes tiennent sur une rangée à la taille de départ.
const LARGEUR_REGLETTE: f32 = 84.0;
/// Le plus long libellé tient à côté de son interrupteur.
const LARGEUR_OPTIONS: f32 = 400.0;
const HAUTEUR_OPTION: f32 = 24.0;
/// Hauteur du menu des options, en part de la fenêtre de l'application ; au-delà, il défile.
const PART_OPTIONS: f32 = 0.6;

/// Photo dont la fenêtre montre le profil.
pub struct PhotoDuProfil<'a> {
    pub id: &'a str,
    /// Route, PR et commune, quand ils sont connus.
    pub lieu: Option<&'a str>,
    /// Numéro de route (« D974 »), s'il est connu.
    pub voie: Option<&'a str>,
    /// Coordonnées WGS84 de la photo.
    pub position: Option<LonLat>,
    /// Cap de prise de vue (degrés depuis le nord).
    pub cap: Option<f64>,
    /// Date de prise de vue (ISO 8601).
    pub date: Option<&'a str>,
    /// URL de l'image SD utilisée pour la vignette PDF.
    pub url_image: Option<&'a str>,
    /// Vrai si la photo est un panorama équirectangulaire 360°.
    pub equirectangulaire: bool,
}

/// Dessine la fenêtre, déplaçable par son titre et redimensionnable ; vrai s'il faut la fermer.
pub fn afficher(
    contexte: &Context,
    fenetre_parente: Option<&eframe::Frame>,
    client: &Arc<ClientWeb>,
    profil: &mut ProfilEnTravers,
    photo: Option<PhotoDuProfil>,
    mesures: &mut Mesures,
    rendre_vignette: &mut dyn FnMut() -> Option<CopieVignette>,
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
        commandes(
            ui,
            (fenetre_parente, client),
            profil,
            photo.as_ref(),
            mesures,
            rendre_vignette,
        );
        analyse_et_export(ui, profil, photo.as_ref());
        contenu(ui, profil, photo.as_ref(), mesures);
    });
    !ouverte
}

/// Réglette, options, retour au calcul, légende, agrandissement, analyse fine et export.
fn commandes(
    ui: &mut Ui,
    (fenetre_parente, client): (Option<&eframe::Frame>, &Arc<ClientWeb>),
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
    mesures: &mut Mesures,
    rendre_vignette: &mut dyn FnMut() -> Option<CopieVignette>,
) {
    ui.scope(|ui| {
        // Texte, réglette et boutons à la même hauteur, donc sur la même ligne de base.
        ui.spacing_mut().interact_size.y = barre_outils_carte::HAUTEUR;
        rangee_de_commandes(
            ui,
            (fenetre_parente, client),
            profil,
            photo,
            mesures,
            rendre_vignette,
        );
    });
}

fn rangee_de_commandes(
    ui: &mut Ui,
    (fenetre_parente, client): (Option<&eframe::Frame>, &Arc<ClientWeb>),
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
    mesures: &mut Mesures,
    rendre_vignette: &mut dyn FnMut() -> Option<CopieVignette>,
) {
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.spacing_mut().slider_width = LARGEUR_REGLETTE;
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
        let aide = "Résultats en clair et lecture du graphique";
        let legende = profil.legende_ouverte;
        if bouton_de_barre(ui, Icone::Informations, Some("Légende"), legende, aide).clicked() {
            profil.legende_ouverte = !legende;
        }
        let (icone, aide) = if profil.agrandi {
            (Icone::QuitterPleinEcran, "Rendre à la fenêtre sa taille")
        } else {
            (
                Icone::PleinEcran,
                "Donner au graphique presque toute la place",
            )
        };
        if bouton_de_barre(ui, icone, None, profil.agrandi, aide).clicked() {
            profil.agrandi = !profil.agrandi;
        }
        ui.separator();
        bouton_d_analyse(ui, client, profil, photo);
        commandes_export(ui, fenetre_parente, client, profil, photo, rendre_vignette);
    });
}

fn commandes_export(
    ui: &mut Ui,
    fenetre_parente: Option<&eframe::Frame>,
    client: &Arc<ClientWeb>,
    profil: &mut ProfilEnTravers,
    photo: Option<&PhotoDuProfil>,
    rendre_vignette: &mut dyn FnMut() -> Option<CopieVignette>,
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
        .on_hover_text("Enregistrer le profil en travers et sa synthèse sur une page A4 paysage")
        .on_disabled_hover_text(raison)
        .clicked();

    let Some(photo) = pret.filter(|_| clic_png || clic_pdf) else {
        return;
    };
    let lieu = lieu(profil, photo).map(ToOwned::to_owned);
    let sombre = ui.visuals().dark_mode;
    let photo_id = photo.id.to_owned();
    let ctx = ui.ctx().clone();
    let mut export = std::mem::take(&mut profil.export);
    if let Etape::Pret(sujet) = profil.etape(&photo_id) {
        if clic_png {
            export.lancer_png(&ctx, fenetre_parente, &sujet, lieu.as_deref(), sombre);
        } else if clic_pdf {
            let copie_vignette = rendre_vignette();
            export.lancer_pdf(
                &ctx,
                fenetre_parente,
                client,
                super::export::DemandePdf {
                    sujet: &sujet,
                    photo,
                    lieu: lieu.as_deref(),
                    copie_vignette,
                },
            );
        }
    }
    profil.export = export;
}

/// Bouton de l'analyse fine du nuage LiDAR HD.
fn bouton_d_analyse(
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
    let occupee = profil.analyse_occupee();
    let raison = if en_cours {
        "Lecture du nuage en cours"
    } else if faite {
        "L'analyse a déjà été faite pour cette photo"
    } else if occupee {
        "Lecture du nuage en cours pour une autre photo"
    } else if !pret {
        "Le profil n'est pas prêt"
    } else {
        "Lire le nuage LiDAR HD sous ce travers"
    };
    let possible = pret && !occupee && !faite;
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
}

/// Avancement, bilan ou échec de l'analyse fine, puis message du dernier export.
fn analyse_et_export(ui: &mut Ui, profil: &ProfilEnTravers, photo: Option<&PhotoDuProfil>) {
    if let Some(photo) = photo {
        suite_de_l_analyse(ui, profil, photo);
    }
    if let Some((texte, erreur)) = profil.export.message() {
        if erreur {
            ui.label(RichText::new(texte).color(theme::texte_colore(ui, theme::COULEUR_VIGILANCE)));
        } else {
            theme::note(ui, texte);
            if let Some(dossier) = profil.export.dossier() {
                crate::enregistrer_sous::lien_ouvrir_dossier(ui, dossier);
            }
        }
    }
}

fn suite_de_l_analyse(ui: &mut Ui, profil: &ProfilEnTravers, photo: &PhotoDuProfil) {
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
                "Nuage LiDAR HD : {} points du sol, {} requêtes, {} Mo, {} s.",
                profil
                    .points_du_sol(photo.id)
                    .map_or("…".to_owned(), |points| points.to_string()),
                bilan.requetes,
                theme::nombre(bilan.octets as f64 / 1e6, 1),
                theme::nombre(bilan.secondes, 0)
            ),
        );
    }
}

/// Remet bords, accotements et talus à leur valeur calculée.
fn bords_automatiques(ui: &mut Ui, photo: Option<&PhotoDuProfil>, mesures: &mut Mesures) {
    let regle = photo.filter(|p| !mesures.recalages().de(p.id).est_automatique());
    let bouton = ui
        .add_enabled_ui(regle.is_some(), |ui| {
            let aide = "Remettre les bords, les accotements, la chute et le talus calculés (Ctrl+Z annule)";
            bouton_de_barre(ui, Icone::Remettre, Some("Bords"), false, aide)
        })
        .inner
        .on_disabled_hover_text("Rien n'est réglé à la main sur cette photo");
    if let Some(photo) = regle.filter(|_| bouton.clicked()) {
        mesures.recaler_le_profil(photo.id, Recalage::default(), nouveau_geste());
        ui.ctx().request_repaint();
    }
}

fn titre(profil: &ProfilEnTravers, photo: Option<&PhotoDuProfil>) -> String {
    titre_du_lieu(photo.and_then(|photo| lieu(profil, photo)))
}

/// Lieu de la photo, à défaut le nom de sa route.
fn lieu<'a>(profil: &'a ProfilEnTravers, photo: &PhotoDuProfil<'a>) -> Option<&'a str> {
    photo.lieu.or_else(|| profil.nom_de_la_route(photo.id))
}

/// Titre de la fenêtre et de l'image exportée ; les fichiers enregistrés en prennent le nom.
pub(super) fn titre_du_lieu(lieu: Option<&str>) -> String {
    match lieu {
        Some(lieu) => format!("Profil en travers · {lieu}"),
        None => "Profil en travers".to_owned(),
    }
}

/// Menu des coupes et des éléments ; un élément que ce profil ne contient pas est grisé.
fn options(ui: &mut Ui, profil: &mut ProfilEnTravers, photo: Option<&PhotoDuProfil>) {
    let (presents, a_long) = match photo.map(|p| profil.etape(p.id)) {
        Some(Etape::Pret(sujet)) => (
            Element::TOUS.map(|element| sujet.contient(element)),
            sujet.profil.en_long.is_some(),
        ),
        _ => ([false; Element::TOUS.len()], false),
    };
    let bouton = bouton_de_barre(
        ui,
        Icone::Filtres,
        Some("Options"),
        false,
        "Coupes voisines, éléments du graphique, ponts et contenu du PDF",
    );
    Popup::menu(&bouton)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(LARGEUR_OPTIONS);
            // Lignes serrées : la rangée des commandes, dont le menu hérite, est plus haute.
            ui.spacing_mut().interact_size.y = HAUTEUR_OPTION;
            ui.spacing_mut().item_spacing.y = 1.0;
            ScrollArea::vertical()
                .max_height(ui.ctx().content_rect().height() * PART_OPTIONS)
                .show(ui, |ui| contenu_des_options(ui, profil, presents, a_long));
        });
}

/// Les réglages du menu ; les éléments du graphique, les plus nombreux, en dernier.
fn contenu_des_options(
    ui: &mut Ui,
    profil: &mut ProfilEnTravers,
    presents: [bool; Element::TOUS.len()],
    a_long: bool,
) {
    intertitre(ui, "Coupes voisines, devant et derrière");
    for (distance, retenue) in COUPES_VOISINES
        .iter()
        .zip(&mut profil.preferences.coupes_voisines)
    {
        ui.add(interrupteur(
            LARGEUR_OPTIONS,
            retenue,
            &format!("À {distance:.0} m"),
        ))
        .on_hover_text("Éteinte, elle ne compte plus dans la chute, le talus ni le dévers");
    }
    intertitre(ui, "Photo posée sur un pont");
    let mut ponts = profil.preferences.ponts_autorises;
    if ui
        .add(interrupteur(
            LARGEUR_OPTIONS,
            &mut ponts,
            "Autoriser le profil sur les ponts",
        ))
        .on_hover_text(
            "La route suit le tablier, le terrain du fond franchi reste dessous. Bords et dévers sont lus dans le nuage \
             LiDAR HD quand il donne le tablier ; chutes de bord non mesurées",
        )
        .changed()
    {
        profil.poser_ponts_autorises(ponts);
    }
    intertitre(ui, "Export en PDF");
    ui.add_enabled(
        a_long,
        interrupteur(
            LARGEUR_OPTIONS,
            &mut profil.preferences.pdf_en_long,
            "Profil en long (2e page)",
        ),
    )
    .on_hover_text("Ajouter au PDF une 2e page avec le profil en long (choix retenu)")
    .on_disabled_hover_text("Ce profil n'a pas de profil en long");
    intertitre(ui, "Éléments du graphique");
    for (element, present) in Element::TOUS.into_iter().zip(presents) {
        let mut montre = profil.preferences.montre(element);
        let case = ui.add_enabled(
            present,
            interrupteur(LARGEUR_OPTIONS, &mut montre, element.libelle()),
        );
        if case
            .on_disabled_hover_text("Ce profil n'en contient pas")
            .changed()
        {
            profil.preferences.montrer(element, montre);
        }
    }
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
            let couleur = theme::texte_colore(ui, theme::COULEUR_VIGILANCE);
            theme::alerte(ui, couleur, &echec.raison);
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
    use eframe::egui::{Pos2, RawInput, Rect, TextStyle};

    use super::*;
    use crate::boite::fiche::TAILLE_INTERRUPTEUR;
    use crate::profil::etat::ProfilEnTravers;
    use crate::profil::preferences::Preferences;

    #[test]
    fn les_options_tiennent_a_cote_de_leur_interrupteur() {
        let contexte = Context::default();
        theme::appliquer(&contexte);
        let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
            for element in Element::TOUS {
                let police = TextStyle::Body.resolve(ui.style());
                let texte = ui.painter().layout_no_wrap(
                    element.libelle().to_owned(),
                    police,
                    ui.visuals().text_color(),
                );
                let place = LARGEUR_OPTIONS - TAILLE_INTERRUPTEUR.x;
                assert!(texte.size().x < place, "{}", element.libelle());
            }
        });
        sortie.textures_delta.clear();
    }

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
                            voie: None,
                            position: None,
                            cap: None,
                            date: None,
                            url_image: None,
                            equirectangulaire: false,
                        };
                        assert!(!afficher(
                            ui.ctx(),
                            None,
                            &client,
                            &mut profil,
                            Some(photo),
                            &mut Mesures::default(),
                            &mut || None,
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
