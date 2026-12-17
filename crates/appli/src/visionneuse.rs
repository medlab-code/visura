// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visionneuse de photo : gestes, flèches vers les photos voisines, touches, bandeau d'informations.

use std::f64::consts::FRAC_PI_2;

use coeur::hauteur::Direction;
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{
    Align2, Button, Color32, CursorIcon, FontId, Id, Key, Modifiers, Pos2, Rect, Sense, Shape,
    Stroke, Ui, vec2,
};
use eframe::egui_wgpu::Callback;
use interface::theme;
use services::panoramax::{Voisine, date_lisible};

use crate::dessin_hauteur::{self, Cadre};
use crate::loupe::Loupe;
use crate::mesure_hauteur::SessionHauteur;
use crate::panneau_hauteur;
use crate::photo::{PhotoOuverte, lacet_vers};
use crate::rendu_photo::{Cible, RappelPhoto};
use crate::telechargement::Telechargeur;

/// Hauteur réservée au bandeau d'informations sous l'image.
const HAUTEUR_BANDEAU: f32 = 56.0;
/// Les flèches vers les photos voisines sont posées un peu sous l'horizon (comme au sol).
const TANGAGE_FLECHES: f64 = -0.17;
/// Demi-côté de la zone cliquable d'une flèche, en points.
const DEMI_COTE_FLECHE: f32 = 24.0;
/// Zoom par point de molette (facteur = exp(point × ce coefficient)).
const ZOOM_PAR_POINT: f32 = 0.0025;
/// Marge hors de l'écran où une flèche reste dessinée (position normalisée).
const MARGE_FLECHE: f64 = 1.05;

/// Ce que l'utilisateur demande à l'application.
pub enum ActionVisionneuse {
    /// Ouvrir la photo d'identifiant donné (UUID entier).
    Aller(String),
}

/// Affiche la photo et ses commandes ; retourne la navigation demandée.
pub fn afficher(
    ui: &mut Ui,
    photo: &mut PhotoOuverte,
    telechargeur: &Telechargeur,
    hauteur: &mut SessionHauteur,
) -> Option<ActionVisionneuse> {
    orienter_a_l_arrivee(photo, hauteur);
    let mut action = barre_navigation(ui, photo, hauteur);
    let a_ouvrir =
        panneau_hauteur::afficher(ui, &mut hauteur.mesures, &mut hauteur.preparations, photo);
    action = action.or(a_ouvrir.map(ActionVisionneuse::Aller));
    let taille = vec2(
        ui.available_width(),
        (ui.available_height() - HAUTEUR_BANDEAU).max(80.0),
    );
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click_and_drag());
    let rapport = f64::from(zone.width() / zone.height());
    photo.avancer(telechargeur, rapport);
    let (cadre, trace) = cadre_et_trace(photo, zone, rapport, hauteur);
    let curseurs = dessin_hauteur::saisir(
        ui,
        trace.as_ref(),
        reponse.contains_pointer(),
        &mut hauteur.mesures,
        hauteur.preparations.calage(),
    );
    gerer_gestes(ui, photo, zone, &reponse, rapport, curseurs);
    viser_au_clic(ui, photo, &reponse, cadre, curseurs, hauteur);
    // Les gestes ont pu changer la vue ou la mesure : le dessin suit dans la même image.
    hauteur.mesures.actualiser(&hauteur.preparations);
    let (cadre, trace) = cadre_et_trace(photo, zone, rapport, hauteur);
    dessiner_photo(ui, photo, zone, rapport);
    if let Some(cadre) = cadre {
        dessiner_mesures(ui, photo, &cadre, trace.as_ref(), hauteur);
    }
    if !hauteur.mesures.active() {
        action = action.or(fleches_voisines(ui, photo, zone, rapport));
    }
    action = action.or(touches(ui, photo, hauteur));
    bandeau(ui, photo);
    action
}

/// Passage entre la photo et l'écran pour la vue actuelle, et trace de la mesure courante sur la photo.
fn cadre_et_trace(
    photo: &PhotoOuverte,
    zone: Rect,
    rapport: f64,
    hauteur: &SessionHauteur,
) -> (Option<Cadre>, Option<dessin_hauteur::Trace>) {
    let cadre = Cadre::de_la_photo(photo, zone, rapport);
    let trace = cadre.and_then(|cadre| {
        dessin_hauteur::trace_de_la_mesure_courante(
            &cadre,
            &hauteur.mesures,
            &hauteur.preparations,
            &photo.fiche.id,
            dessin_hauteur::largeur_hd(photo.fiche.dimensions.map(|d| d.0)),
        )
    });
    (cadre, trace)
}

/// La mesure de hauteur demande une photo à 360° qui a son cap.
fn peut_mesurer(photo: &PhotoOuverte) -> bool {
    photo.est_a_360() && photo.fiche.cap_de_mesure().is_some()
}

/// À l'arrivée sur une photo pendant une mesure, tourne la vue vers l'objet (le champ est gardé).
fn orienter_a_l_arrivee(photo: &mut PhotoOuverte, hauteur: &mut SessionHauteur) {
    let (Some(direction), Some(cap)) = (
        hauteur.regard_a_l_arrivee(&photo.fiche),
        photo.fiche.cap_de_mesure(),
    ) else {
        return;
    };
    photo.vue = Vue {
        lacet: normaliser_angle((direction.cap - cap).to_radians()),
        tangage: direction
            .elevation
            .to_radians()
            .clamp(-FRAC_PI_2, FRAC_PI_2),
        champ_vertical: photo.vue.champ_vertical,
    };
}

/// Un clic simple pendant la mesure vise le pied à l'endroit cliqué.
fn viser_au_clic(
    ui: &Ui,
    photo: &PhotoOuverte,
    reponse: &eframe::egui::Response,
    cadre: Option<Cadre>,
    curseurs: bool,
    hauteur: &mut SessionHauteur,
) {
    if !hauteur.mesures.active() || curseurs || !reponse.clicked() {
        return;
    }
    if let (Some(cadre), Some(point)) = (cadre, reponse.interact_pointer_pos()) {
        let direction: Direction = cadre.depuis_ecran(point);
        hauteur.mesures.poser_visee(&photo.fiche, direction);
        ui.ctx().request_repaint();
    }
}

/// Dessins de la mesure sur la photo : droite et curseurs, pointillés et croix de la mesure courante, mesures faites.
fn dessiner_mesures(
    ui: &Ui,
    photo: &PhotoOuverte,
    cadre: &Cadre,
    trace: Option<&dessin_hauteur::Trace>,
    hauteur: &SessionHauteur,
) {
    let peintre = ui.painter_at(cadre.zone);
    let calage = hauteur.preparations.calage();
    let courante = hauteur
        .mesures
        .indice_courante()
        .filter(|_| hauteur.mesures.active());
    for (indice, mesure) in hauteur.mesures.liste().iter().enumerate() {
        if Some(indice) == courante {
            continue;
        }
        if let (Some(verticale), Some(Ok(h))) = (
            mesure.calcul.verticale(&photo.fiche.id),
            &mesure.calcul.hauteur,
        ) {
            dessin_hauteur::dessiner_fixe(&peintre, cadre, calage, verticale, h.valeur);
        }
    }
    if !hauteur.mesures.active() {
        return;
    }
    let traces = hauteur
        .mesures
        .traces_dans(&hauteur.preparations, &photo.fiche);
    dessin_hauteur::dessiner_traces(&peintre, cadre, &traces);
    if let Some(visee) = hauteur
        .mesures
        .courante()
        .and_then(|m| m.visee(&photo.fiche.id))
    {
        dessin_hauteur::dessiner_croix(&peintre, cadre, visee.direction);
    }
    if let Some(trace) = trace {
        let loupe = Loupe::nouvelle(ui.ctx(), cadre, trace);
        dessin_hauteur::dessiner_droite(&peintre, ui.ctx(), trace, loupe.as_ref().map(Loupe::zone));
        if let Some(loupe) = loupe {
            loupe.dessiner(ui, photo, cadre, trace, &hauteur.mesures, calage);
        }
    }
}

/// Boutons « Précédente » et « Suivante », grisés sans voisine.
fn barre_navigation(
    ui: &mut Ui,
    photo: &PhotoOuverte,
    hauteur: &mut SessionHauteur,
) -> Option<ActionVisionneuse> {
    let mut action = None;
    ui.horizontal(|ui| {
        for (voisine, texte, aide) in [
            (
                photo.fiche.precedente.as_ref(),
                "◀ Précédente",
                "Photo précédente de la séquence (flèche gauche)",
            ),
            (
                photo.fiche.suivante.as_ref(),
                "Suivante ▶",
                "Photo suivante de la séquence (flèche droite ou barre d'espace)",
            ),
        ] {
            let bouton = ui
                .add_enabled(voisine.is_some(), eframe::egui::Button::new(texte))
                .on_hover_text(aide)
                .on_disabled_hover_text("Pas de photo voisine dans cette direction");
            if bouton.clicked()
                && let Some(voisine) = voisine
            {
                action = Some(ActionVisionneuse::Aller(voisine.id.clone()));
            }
        }
        bouton_hauteur(ui, peut_mesurer(photo), hauteur);
        if photo.hd_en_cours() {
            theme::statut(ui, "Haute définition en cours…");
        }
    });
    action
}

/// Bouton « Hauteur » : active ou arrête la mesure ; grisé sans photo à 360° munie de son cap.
pub fn bouton_hauteur(ui: &mut Ui, possible: bool, hauteur: &mut SessionHauteur) {
    let active = hauteur.mesures.active();
    let bouton = Button::selectable(active && possible, "↕ Hauteur");
    let reponse = ui
        .add_enabled(possible, bouton)
        .on_hover_text(if active {
            "Arrêter la mesure de hauteur (les mesures faites restent affichées)"
        } else {
            "Mesurer la hauteur d'un objet : cliquez à son pied depuis deux photos"
        })
        .on_disabled_hover_text(
            "La mesure de hauteur demande une photo à 360° qui a son cap : ouvrez-en une",
        );
    if reponse.clicked() {
        hauteur.mesures.definir_active(!active);
    }
}

/// Glisser pour tourner, molette pour zoomer vers le curseur.
fn gerer_gestes(
    ui: &Ui,
    photo: &mut PhotoOuverte,
    zone: Rect,
    reponse: &eframe::egui::Response,
    rapport: f64,
    curseurs: bool,
) {
    if photo.en_chargement() || photo.erreur.is_some() || curseurs {
        return;
    }
    if reponse.hovered() || reponse.dragged() {
        ui.ctx().set_cursor_icon(if reponse.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    if reponse.dragged() {
        // La photo suit la souris : tirer vers la droite fait tourner la vue vers la gauche.
        let par_point = f64::from(1.0 / zone.height()) * photo.vue.champ_vertical;
        let delta = reponse.drag_delta();
        photo.vue = photo.vue.tourner(
            -f64::from(delta.x) * par_point,
            f64::from(delta.y) * par_point,
        );
    }
    if reponse.hovered() {
        let molette = ui.input(|i| i.smooth_scroll_delta.y);
        if let (true, Some(pointeur)) = (molette != 0.0, reponse.hover_pos()) {
            let x = f64::from(2.0 * (pointeur.x - zone.left()) / zone.width() - 1.0);
            let y = f64::from(1.0 - 2.0 * (pointeur.y - zone.top()) / zone.height());
            let facteur = f64::from((molette * ZOOM_PAR_POINT).exp());
            photo.vue = photo.vue.zoomer_vers(facteur, x, y, rapport);
        }
    }
}

fn dessiner_photo(ui: &Ui, photo: &PhotoOuverte, zone: Rect, rapport: f64) {
    let peintre = ui.painter_at(zone);
    peintre.rect_filled(zone, 0.0, Color32::from_gray(24));
    if let Some(erreur) = &photo.erreur {
        peintre.text(
            zone.center(),
            Align2::CENTER_CENTER,
            erreur,
            FontId::proportional(15.0),
            Color32::from_rgb(0xf3, 0xa0, 0xa0),
        );
        return;
    }
    if photo.en_chargement() {
        peintre.text(
            zone.center(),
            Align2::CENTER_CENTER,
            "Chargement de la photo…",
            FontId::proportional(15.0),
            Color32::LIGHT_GRAY,
        );
        return;
    }
    let pixels = ui.ctx().pixels_per_point();
    let rappel = RappelPhoto {
        cible: Cible::Principale,
        parametres: photo.parametres(rapport, [zone.width() * pixels, zone.height() * pixels]),
        table: photo.table(),
        envois: photo.envois(),
    };
    peintre.add(Callback::new_paint_callback(zone, rappel));
}

/// Position à l'écran, en points, d'une position normalisée de la vue.
fn vers_ecran(zone: Rect, (x, y): (f64, f64)) -> Pos2 {
    Pos2::new(
        zone.left() + (x as f32 + 1.0) / 2.0 * zone.width(),
        zone.top() + (1.0 - y as f32) / 2.0 * zone.height(),
    )
}

/// Position à l'écran de la flèche vers `voisine` (dans sa direction réelle, un peu sous l'horizon) ; `None` si cette
/// direction est hors de la vue ou derrière.
fn position_fleche(
    photo: &PhotoOuverte,
    voisine: &Voisine,
    zone: Rect,
    rapport: f64,
) -> Option<Pos2> {
    let lacet = lacet_vers(&photo.fiche, voisine.position);
    let position = photo.vue.position(lacet, TANGAGE_FLECHES, rapport)?;
    (position.0.abs() <= MARGE_FLECHE && position.1.abs() <= MARGE_FLECHE)
        .then(|| vers_ecran(zone, position))
}

/// Flèches posées dans la direction réelle des photos voisines, cliquables.
fn fleches_voisines(
    ui: &mut Ui,
    photo: &PhotoOuverte,
    zone: Rect,
    rapport: f64,
) -> Option<ActionVisionneuse> {
    if photo.en_chargement() || photo.erreur.is_some() {
        return None;
    }
    let mut action = None;
    for (indice, voisine, nom) in [
        (0, photo.fiche.precedente.as_ref(), "Photo précédente"),
        (1, photo.fiche.suivante.as_ref(), "Photo suivante"),
    ] {
        let Some(voisine) = voisine else { continue };
        let Some(centre) = position_fleche(photo, voisine, zone, rapport) else {
            continue;
        };
        let rect =
            Rect::from_center_size(centre, vec2(2.0 * DEMI_COTE_FLECHE, 2.0 * DEMI_COTE_FLECHE));
        let reponse = ui
            .interact(
                rect.intersect(zone),
                Id::unique("fleche_voisine").with(indice),
                Sense::click(),
            )
            .on_hover_text(nom);
        if reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        dessiner_fleche(ui, centre, reponse.hovered());
        if reponse.clicked() {
            action = Some(ActionVisionneuse::Aller(voisine.id.clone()));
        }
    }
    action
}

/// Chevron blanc bordé de sombre, pointé vers le haut de l'écran.
fn dessiner_fleche(ui: &Ui, centre: Pos2, survolee: bool) {
    let echelle = if survolee { 1.2 } else { 1.0 };
    let points = [
        vec2(0.0, -14.0),
        vec2(16.0, 6.0),
        vec2(0.0, -1.0),
        vec2(-16.0, 6.0),
    ]
    .map(|p| centre + p * echelle);
    let remplissage = Color32::from_white_alpha(if survolee { 255 } else { 215 });
    ui.painter().add(Shape::convex_polygon(
        points.to_vec(),
        remplissage,
        Stroke::new(1.5, Color32::from_black_alpha(190)),
    ));
}

/// Flèches gauche et droite du clavier, barre d'espace (photo suivante) et Ctrl+Z pour défaire un geste de la mesure,
/// sauf pendant une saisie de texte.
fn touches(
    ui: &Ui,
    photo: &PhotoOuverte,
    hauteur: &mut SessionHauteur,
) -> Option<ActionVisionneuse> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    if hauteur.mesures.visible() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
        hauteur.mesures.annuler();
    }
    let voisine = if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
        photo.fiche.precedente.as_ref()
    } else if ui.input(|i| i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::Space)) {
        photo.fiche.suivante.as_ref()
    } else {
        None
    };
    voisine.map(|v| ActionVisionneuse::Aller(v.id.clone()))
}

/// Bandeau sous la photo : date, producteur, appareil, précision, licence, identifiant et attribution.
fn bandeau(ui: &mut Ui, photo: &PhotoOuverte) {
    let fiche = &photo.fiche;
    ui.horizontal_wrapped(|ui| {
        if let Some(date) = &fiche.date {
            ui.label(date_lisible(date));
        }
        if let Some(producteur) = &fiche.producteur {
            ui.label(format!("Producteur : {producteur}"));
        }
        if let Some(appareil) = &fiche.appareil {
            ui.label(format!("Appareil : {appareil}"));
        }
        if let Some(precision) = fiche.precision_horizontale {
            ui.label(format!(
                "Précision GPS : ± {} m",
                theme::nombre(precision, 1)
            ));
        }
        if let Some(licence) = &fiche.licence {
            ui.label(format!("Licence : {licence}"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(eframe::egui::RichText::new(&fiche.id).monospace().small());
        if ui
            .small_button("Copier")
            .on_hover_text("Copier l'identifiant de la photo")
            .clicked()
        {
            ui.ctx().copy_text(fiche.id.clone());
        }
        ui.label("Photo : contributeurs ");
        ui.hyperlink_to("Panoramax", "https://panoramax.fr");
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Context, Key, RawInput, pos2};
    use geo::geodesie::LonLat;

    use super::*;
    use crate::photo::essais::photo_pour_essai;

    const ZONE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(600.0, 300.0));
    const RAPPORT: f64 = 2.0;

    fn voisine_vers(photo: &PhotoOuverte, d_lon: f64, d_lat: f64) -> Voisine {
        Voisine {
            id: "voisine".to_owned(),
            position: LonLat {
                lon: photo.fiche.position.lon + d_lon,
                lat: photo.fiche.position.lat + d_lat,
            },
        }
    }

    #[test]
    fn la_fleche_suit_la_direction_reelle_de_la_voisine() {
        // Photo orientée plein nord (cap 0), vue vers l'avant.
        let mut photo = photo_pour_essai(Some(0.0));
        photo.vue.lacet = 0.0;
        // Voisine plein nord : au milieu de l'écran, sous l'horizon.
        let devant = position_fleche(&photo, &voisine_vers(&photo, 0.0, 0.0001), ZONE, RAPPORT)
            .expect("visible");
        assert!((devant.x - 300.0).abs() < 1.0, "{devant:?}");
        assert!(devant.y > 150.0, "sous l'horizon : {devant:?}");
        // Voisine à l'est : à droite de l'écran. À l'ouest : à gauche.
        let est = position_fleche(&photo, &voisine_vers(&photo, 0.0001, 0.0001), ZONE, RAPPORT)
            .expect("visible");
        let ouest = position_fleche(
            &photo,
            &voisine_vers(&photo, -0.0001, 0.0001),
            ZONE,
            RAPPORT,
        )
        .expect("visible");
        assert!(est.x > 300.0 && ouest.x < 300.0);
        assert!((est.x - 300.0 - (300.0 - ouest.x)).abs() < 1.0);
        // Voisine derrière la photo : hors de la vue.
        assert!(
            position_fleche(&photo, &voisine_vers(&photo, 0.0, -0.0001), ZONE, RAPPORT).is_none()
        );
    }

    #[test]
    fn la_fleche_tient_compte_du_cap_de_la_photo_et_de_la_vue() {
        // Photo orientée à l'est : une voisine à l'est est devant, une voisine au nord-est est à gauche.
        let mut photo = photo_pour_essai(Some(90.0));
        let est = position_fleche(&photo, &voisine_vers(&photo, 0.0001, 0.0), ZONE, RAPPORT)
            .expect("visible");
        assert!((est.x - 300.0).abs() < 1.0);
        let nord_est = position_fleche(
            &photo,
            &voisine_vers(&photo, 0.00015, 0.0001),
            ZONE,
            RAPPORT,
        )
        .expect("visible");
        assert!(
            nord_est.x < 300.0,
            "au nord-est, donc à gauche d'une photo tournée vers l'est"
        );
        // Vue tournée de 36° vers la gauche : la voisine à l'est est alors à droite.
        photo.vue.lacet = -std::f64::consts::FRAC_PI_2 * 0.4;
        let tournee = position_fleche(&photo, &voisine_vers(&photo, 0.0001, 0.0), ZONE, RAPPORT)
            .expect("visible");
        assert!(tournee.x > 300.0);
    }

    fn telechargeur(contexte: &Context) -> Telechargeur {
        let client = std::sync::Arc::new(services::ClientWeb::new(
            services::Application {
                dossier_cache: "essai",
                agent: "essai",
            },
            None,
        ));
        Telechargeur::new(client, contexte.clone())
    }

    /// Dessine une image de la visionneuse avec `entree` ; retourne l'action demandée.
    fn une_image(photo: &mut PhotoOuverte, entree: RawInput) -> Option<ActionVisionneuse> {
        let contexte = Context::default();
        let telechargeur = telechargeur(&contexte);
        let mut action = None;
        let mut sortie = contexte.run_ui(entree, |ui| {
            CentralPanel::default().show(ui, |ui| {
                action = afficher(ui, photo, &telechargeur, &mut SessionHauteur::default());
            });
        });
        sortie.textures_delta.clear();
        action
    }

    fn touche(key: Key) -> RawInput {
        RawInput {
            events: vec![eframe::egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: eframe::egui::Modifiers::NONE,
            }],
            ..RawInput::default()
        }
    }

    #[test]
    fn la_visionneuse_se_dessine_en_chargement_et_en_erreur() {
        let mut photo = photo_pour_essai(Some(10.0));
        assert!(photo.en_chargement());
        assert!(une_image(&mut photo, RawInput::default()).is_none());
        photo.erreur = Some("Cette photo ne peut pas être chargée : essai.".to_owned());
        assert!(une_image(&mut photo, RawInput::default()).is_none());
    }

    #[test]
    fn les_fleches_du_clavier_vont_aux_photos_voisines() {
        let mut photo = photo_pour_essai(Some(10.0));
        photo.fiche.precedente = Some(voisine_vers(&photo, 0.0, 0.0001));
        photo.fiche.precedente.as_mut().unwrap().id = "avant".to_owned();
        photo.fiche.suivante = Some(voisine_vers(&photo, 0.0, -0.0001));
        photo.fiche.suivante.as_mut().unwrap().id = "apres".to_owned();
        let Some(ActionVisionneuse::Aller(id)) = une_image(&mut photo, touche(Key::ArrowLeft))
        else {
            panic!("flèche gauche : photo précédente attendue");
        };
        assert_eq!(id, "avant");
        for suivante in [Key::ArrowRight, Key::Space] {
            let Some(ActionVisionneuse::Aller(id)) = une_image(&mut photo, touche(suivante)) else {
                panic!("{suivante:?} : photo suivante attendue");
            };
            assert_eq!(id, "apres");
        }
        // Sans voisine dans la direction demandée : rien.
        photo.fiche.suivante = None;
        assert!(une_image(&mut photo, touche(Key::ArrowRight)).is_none());
    }

    /// Images successives sur un même contexte, avec une photo qui a son image.
    struct Banc {
        contexte: Context,
        photo: PhotoOuverte,
        hauteur: SessionHauteur,
        temps: f64,
    }

    impl Banc {
        fn nouveau() -> Self {
            let mut hauteur = SessionHauteur::default();
            hauteur.mesures.definir_active(true);
            Self {
                contexte: Context::default(),
                photo: crate::photo::essais::photo_prete_pour_essai(Some(10.0)),
                hauteur,
                temps: 0.0,
            }
        }

        fn image(&mut self, evenements: Vec<eframe::egui::Event>) {
            self.temps += 0.05;
            let telechargeur = telechargeur(&self.contexte);
            let entree = RawInput {
                events: evenements,
                time: Some(self.temps),
                screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0))),
                ..RawInput::default()
            };
            let (photo, hauteur) = (&mut self.photo, &mut self.hauteur);
            let mut sortie = self.contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    afficher(ui, photo, &telechargeur, hauteur);
                });
            });
            sortie.textures_delta.clear();
        }
    }

    fn pointeur(p: Pos2, bouton: Option<bool>) -> Vec<eframe::egui::Event> {
        use eframe::egui::{Event, Modifiers, PointerButton};
        let mut evenements = vec![Event::PointerMoved(p)];
        if let Some(appuye) = bouton {
            evenements.push(Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed: appuye,
                modifiers: Modifiers::NONE,
            });
        }
        evenements
    }

    #[test]
    fn un_clic_simple_pose_une_visee() {
        let mut banc = Banc::nouveau();
        let centre = pos2(400.0, 300.0);
        banc.image(Vec::new());
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre, Some(false)));
        let courante = banc.hauteur.mesures.courante().expect("une mesure");
        assert_eq!(courante.saisie.visees.len(), 1);
    }

    #[test]
    fn un_glisser_tourne_la_vue_sans_poser_de_visee() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let avant = banc.photo.vue.lacet;
        banc.image(pointeur(pos2(400.0, 300.0), Some(true)));
        banc.image(pointeur(pos2(340.0, 300.0), None));
        banc.image(pointeur(pos2(300.0, 300.0), None));
        banc.image(pointeur(pos2(300.0, 300.0), Some(false)));
        assert_ne!(banc.photo.vue.lacet, avant, "la vue a tourné");
        assert!(banc.hauteur.mesures.courante().is_none(), "aucune visée");
    }

    #[test]
    fn sans_mesure_active_un_clic_ne_vise_pas() {
        let mut banc = Banc::nouveau();
        banc.hauteur.mesures.definir_active(false);
        banc.image(Vec::new());
        banc.image(pointeur(pos2(400.0, 300.0), Some(true)));
        banc.image(pointeur(pos2(400.0, 300.0), Some(false)));
        assert!(banc.hauteur.mesures.courante().is_none());
    }

    #[test]
    fn les_fleches_dans_l_image_sont_masquees_pendant_la_mesure() {
        // Pendant la mesure, un clic sur l'emplacement d'une flèche vise au lieu de changer de photo.
        let mut banc = Banc::nouveau();
        banc.photo.fiche.suivante = Some(Voisine {
            id: "apres".to_owned(),
            position: LonLat {
                lon: banc.photo.fiche.position.lon,
                lat: banc.photo.fiche.position.lat + 0.0001,
            },
        });
        banc.image(Vec::new());
        let zone_y = 300.0;
        banc.image(pointeur(pos2(400.0, zone_y), Some(true)));
        banc.image(pointeur(pos2(400.0, zone_y), Some(false)));
        assert_eq!(
            banc.hauteur.mesures.courante().unwrap().saisie.visees.len(),
            1
        );
    }
}
