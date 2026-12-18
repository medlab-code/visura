// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visionneuse de photo : gestes, commandes sur la photo, flèches vers les photos voisines, touches, bandeau
//! d'informations.

use std::f64::consts::{FRAC_PI_2, PI};

use coeur::hauteur::Direction;
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{
    Align2, Button, Color32, CursorIcon, Event, FontId, Id, Key, Modifiers, Pos2, Rect, Sense,
    Shape, Stroke, Ui, vec2,
};
use eframe::egui_wgpu::Callback;
use interface::theme;
use services::panoramax::{Photo, Voisine, date_lisible};

use crate::commandes_photo::{self, Ordre};
use crate::dessin_hauteur::{self, Cadre};
use crate::loupe::Loupe;
use crate::mesure_hauteur::SessionHauteur;
use crate::mouvement::{Dosage, FACTEUR_ZOOM_APPUI, Mouvement};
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
    /// Passer en plein écran ou en sortir.
    PleinEcran,
}

/// Mouvement de la vue, son dosage et l'état de la fenêtre, pour les gestes, les touches et les commandes.
struct Navigation<'a> {
    mouvement: &'a mut Mouvement,
    dosage: Dosage,
    mesure_active: bool,
    plein_ecran: bool,
}

/// Affiche la photo et ses commandes ; retourne la navigation demandée.
pub fn afficher(
    ui: &mut Ui,
    photo: &mut PhotoOuverte,
    telechargeur: &Telechargeur,
    hauteur: &mut SessionHauteur,
    mouvement: &mut Mouvement,
    dosage: Dosage,
    plein_ecran: bool,
) -> Option<ActionVisionneuse> {
    if orienter_a_l_arrivee(photo, hauteur) {
        mouvement.arreter();
    }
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
    let mut navigation = Navigation {
        mouvement,
        dosage,
        mesure_active: hauteur.mesures.active(),
        plein_ecran,
    };
    gerer_gestes(ui, photo, zone, &reponse, curseurs, &mut navigation);
    let sur_commandes = commandes_photo::pointeur_dessus(ui, zone);
    viser_au_clic(
        ui,
        photo,
        &reponse,
        cadre,
        curseurs || sur_commandes,
        hauteur,
    );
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
    action = action.or(commandes(ui, photo, zone, &mut navigation));
    action = action.or(touches(ui, photo, hauteur, &mut navigation));
    if navigation.mouvement.en_cours() {
        ui.ctx().request_repaint();
    }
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

/// À l'arrivée sur une photo pendant une mesure, tourne la vue vers l'objet (le champ est gardé) ; vrai si la vue
/// vient d'être orientée.
fn orienter_a_l_arrivee(photo: &mut PhotoOuverte, hauteur: &mut SessionHauteur) -> bool {
    let (Some(direction), Some(cap)) = (
        hauteur.regard_a_l_arrivee(&photo.fiche),
        photo.fiche.cap_de_mesure(),
    ) else {
        return false;
    };
    photo.vue = Vue {
        lacet: normaliser_angle((direction.cap - cap).to_radians()),
        tangage: direction
            .elevation
            .to_radians()
            .clamp(-FRAC_PI_2, FRAC_PI_2),
        champ_vertical: photo.vue.champ_vertical,
    };
    true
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
        if let Some(verticale) = mesure.calcul.verticale(&photo.fiche.id) {
            let hauteurs = mesure.calcul.hauteurs_acceptees();
            dessin_hauteur::dessiner_fixe(&peintre, cadre, calage, verticale, &hauteurs);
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
                "Photo précédente de la séquence",
            ),
            (
                photo.fiche.suivante.as_ref(),
                "Suivante ▶",
                "Photo suivante de la séquence (barre d'espace)",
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

/// Glisser pour tourner (avec élan au lâcher), molette pour zoomer vers le curseur, puis avance le mouvement en cours
/// (élan, rotation au clavier, rotation animée, zoom des boutons).
fn gerer_gestes(
    ui: &Ui,
    photo: &mut PhotoOuverte,
    zone: Rect,
    reponse: &eframe::egui::Response,
    curseurs: bool,
    navigation: &mut Navigation,
) {
    if !affichable(photo) {
        return;
    }
    if !curseurs {
        glisser_et_molette(ui, photo, zone, reponse, navigation);
    }
    let saisie_de_texte = ui.ctx().egui_wants_keyboard_input();
    let rotation_animee = navigation.mouvement.rotation_animee();
    let (dt, rotation_clavier) = ui.input(|i| {
        let sens = if saisie_de_texte {
            0.0
        } else {
            rotation_au_clavier(i, rotation_animee)
        };
        (f64::from(i.stable_dt), sens)
    });
    photo.vue = navigation.mouvement.avancer(
        photo.vue,
        dt,
        &navigation.dosage,
        rotation_clavier,
        photo.est_a_360(),
    );
}

fn glisser_et_molette(
    ui: &Ui,
    photo: &mut PhotoOuverte,
    zone: Rect,
    reponse: &eframe::egui::Response,
    navigation: &mut Navigation,
) {
    if reponse.hovered() || reponse.dragged() {
        ui.ctx().set_cursor_icon(if reponse.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    let hauteur_zone = f64::from(zone.height());
    if reponse.is_pointer_button_down_on() {
        navigation.mouvement.appuyer();
    }
    if reponse.dragged() {
        // egui ne reconnaît un glisser qu'après quelques points : le chemin déjà fait depuis l'appui est rattrapé,
        // pour que le point saisi reste sous la souris.
        let delta = if reponse.drag_started() {
            reponse.total_drag_delta().unwrap_or_default()
        } else {
            reponse.drag_delta()
        };
        photo.vue = navigation.mouvement.glisser(
            photo.vue,
            (f64::from(delta.x), f64::from(delta.y)),
            hauteur_zone,
            &navigation.dosage,
        );
    }
    if reponse.drag_stopped() && photo.est_a_360() {
        let vitesse = ui.input(|i| i.pointer.velocity());
        navigation.mouvement.lacher(
            photo.vue,
            (f64::from(vitesse.x), f64::from(vitesse.y)),
            hauteur_zone,
            &navigation.dosage,
            navigation.mesure_active,
        );
    }
    if reponse.hovered() {
        let molette = ui.input(|i| i.smooth_scroll_delta.y);
        // Zoom neutre, centré sur l'écran : la direction regardée ne bouge pas, où que soit le pointeur.
        if molette != 0.0 {
            let facteur =
                (f64::from(molette * ZOOM_PAR_POINT) * navigation.dosage.zoom_molette).exp();
            photo.vue = photo.vue.zoomer(facteur);
        }
    }
}

/// La photo est affichée : ni en chargement, ni en erreur.
fn affichable(photo: &PhotoOuverte) -> bool {
    !photo.en_chargement() && photo.erreur.is_none()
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

/// Voisine la plus proche de la direction regardée (`devant`) ou de la direction opposée, à moins de 90° ;
/// `lacet_regarde` est le lacet de la vue dans la photo.
fn voisine_dans_la_direction(fiche: &Photo, lacet_regarde: f64, devant: bool) -> Option<&Voisine> {
    let cible = if devant {
        lacet_regarde
    } else {
        lacet_regarde + PI
    };
    [fiche.precedente.as_ref(), fiche.suivante.as_ref()]
        .into_iter()
        .flatten()
        .map(|voisine| {
            let ecart = normaliser_angle(lacet_vers(fiche, voisine.position) - cible);
            (voisine, ecart.abs())
        })
        .filter(|(_, ecart)| *ecart < FRAC_PI_2)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(voisine, _)| voisine)
}

/// Touche enfoncée à l'instant ; les répétitions d'une touche tenue ne comptent pas.
fn vient_d_etre_enfoncee(entree: &eframe::egui::InputState, touche: Key) -> bool {
    entree.events.iter().any(|evenement| {
        matches!(evenement, Event::Key { key, pressed: true, repeat: false, .. } if *key == touche)
    })
}

/// Sens de rotation des touches ← et → tenues (sans Maj, Ctrl ni Alt) : -1, 0 ou +1. Pendant une rotation animée,
/// seul un nouvel appui compte : relâcher Maj avant la flèche ne doit pas couper un quart de tour.
fn rotation_au_clavier(entree: &eframe::egui::InputState, rotation_animee: bool) -> f64 {
    let m = entree.modifiers;
    let nouvel_appui = [Key::ArrowLeft, Key::ArrowRight]
        .into_iter()
        .any(|touche| vient_d_etre_enfoncee(entree, touche));
    if m.shift || m.command || m.alt || (rotation_animee && !nouvel_appui) {
        return 0.0;
    }
    f64::from(
        i8::from(entree.key_down(Key::ArrowRight)) - i8::from(entree.key_down(Key::ArrowLeft)),
    )
}

/// Ordres des touches enfoncées à l'instant : Maj + flèches (quarts de tour, demi-tour), + et −, F11 et Échap.
fn ordres_du_clavier(entree: &eframe::egui::InputState, plein_ecran: bool) -> Vec<Ordre> {
    let m = entree.modifiers;
    if m.command || m.alt {
        return Vec::new();
    }
    let mut ordres = Vec::new();
    if m.shift {
        for (touche, ordre) in [
            (Key::ArrowLeft, Ordre::QuartGauche),
            (Key::ArrowRight, Ordre::QuartDroite),
            (Key::ArrowDown, Ordre::DemiTour),
        ] {
            if vient_d_etre_enfoncee(entree, touche) {
                ordres.push(ordre);
            }
        }
    }
    if [Key::Plus, Key::Equals]
        .into_iter()
        .any(|touche| vient_d_etre_enfoncee(entree, touche))
    {
        ordres.push(Ordre::ZoomPlus);
    }
    if vient_d_etre_enfoncee(entree, Key::Minus) {
        ordres.push(Ordre::ZoomMoins);
    }
    if vient_d_etre_enfoncee(entree, Key::F11)
        || (plein_ecran && vient_d_etre_enfoncee(entree, Key::Escape))
    {
        ordres.push(Ordre::PleinEcran);
    }
    ordres
}

/// Exécute un ordre venu du clavier ou des commandes ; seul le plein écran est une action pour l'application.
fn executer(
    ordre: Ordre,
    photo: &PhotoOuverte,
    navigation: &mut Navigation,
) -> Option<ActionVisionneuse> {
    let (vue, dosage) = (photo.vue, navigation.dosage);
    let mouvement = &mut *navigation.mouvement;
    match ordre {
        Ordre::PleinEcran => return Some(ActionVisionneuse::PleinEcran),
        _ if !affichable(photo) => {}
        Ordre::ZoomPlus => mouvement.zoomer_de(FACTEUR_ZOOM_APPUI),
        Ordre::ZoomMoins => mouvement.zoomer_de(1.0 / FACTEUR_ZOOM_APPUI),
        _ if !photo.est_a_360() => {}
        Ordre::QuartGauche => mouvement.tourner_de(vue, -FRAC_PI_2, &dosage),
        Ordre::QuartDroite => mouvement.tourner_de(vue, FRAC_PI_2, &dosage),
        Ordre::DemiTour => mouvement.tourner_de(vue, PI, &dosage),
        Ordre::Nord if photo.fiche.cap.is_some() => {
            mouvement.regarder_au_nord(vue, photo.cap_photo(), &dosage);
        }
        Ordre::Nord => {}
    }
    None
}

/// Commandes posées sur la photo ; retourne l'action demandée.
fn commandes(
    ui: &Ui,
    photo: &PhotoOuverte,
    zone: Rect,
    navigation: &mut Navigation,
) -> Option<ActionVisionneuse> {
    let etat = commandes_photo::Etat {
        affichable: affichable(photo),
        a_360: photo.est_a_360(),
        a_cap: photo.fiche.cap.is_some(),
        champ_vertical: photo.vue.champ_vertical,
        cap_regarde: photo.cap_regarde(),
        plein_ecran: navigation.plein_ecran,
    };
    commandes_photo::afficher(ui, zone, &etat).and_then(|ordre| executer(ordre, photo, navigation))
}

/// Touches (sauf pendant une saisie de texte) : Ctrl+Z défait un geste de la mesure ; ← et → tournent (voir
/// `gerer_gestes`), Maj + flèches, + et − et F11 donnent des ordres ; ↑ et ↓ avancent ou reculent dans la direction
/// regardée ; la barre d'espace passe à la photo suivante.
fn touches(
    ui: &Ui,
    photo: &PhotoOuverte,
    hauteur: &mut SessionHauteur,
    navigation: &mut Navigation,
) -> Option<ActionVisionneuse> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    if hauteur.mesures.visible() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
        hauteur.mesures.annuler();
    }
    let mut action = None;
    for ordre in ui.input(|i| ordres_du_clavier(i, navigation.plein_ecran)) {
        action = action.or(executer(ordre, photo, navigation));
    }
    action.or_else(|| voisine_au_clavier(ui, photo))
}

/// ↑ : voisine devant, ↓ : voisine derrière, espace : photo suivante.
fn voisine_au_clavier(ui: &Ui, photo: &PhotoOuverte) -> Option<ActionVisionneuse> {
    let (avancer, reculer, suivante) = ui.input(|i| {
        let m = i.modifiers;
        let libre = !m.shift && !m.command && !m.alt;
        (
            libre && i.key_pressed(Key::ArrowUp),
            libre && i.key_pressed(Key::ArrowDown),
            !m.command && !m.alt && i.key_pressed(Key::Space),
        )
    });
    let voisine = if avancer || reculer {
        voisine_dans_la_direction(&photo.fiche, photo.vue.lacet, avancer)
    } else if suivante {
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
                action = afficher(
                    ui,
                    photo,
                    &telechargeur,
                    &mut SessionHauteur::default(),
                    &mut Mouvement::default(),
                    Dosage::default(),
                    false,
                );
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

    fn touche_avec_maj(key: Key) -> Vec<eframe::egui::Event> {
        vec![eframe::egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        }]
    }

    #[test]
    fn la_visionneuse_se_dessine_en_chargement_et_en_erreur() {
        let mut photo = photo_pour_essai(Some(10.0));
        assert!(photo.en_chargement());
        assert!(une_image(&mut photo, RawInput::default()).is_none());
        photo.erreur = Some("Cette photo ne peut pas être chargée : essai.".to_owned());
        assert!(une_image(&mut photo, RawInput::default()).is_none());
    }

    fn photo_avec_deux_voisines() -> PhotoOuverte {
        let mut photo = photo_pour_essai(Some(10.0));
        // La précédente est au nord (devant la photo, cap 10°), la suivante au sud (derrière).
        photo.fiche.precedente = Some(voisine_vers(&photo, 0.0, 0.0001));
        photo.fiche.precedente.as_mut().unwrap().id = "avant".to_owned();
        photo.fiche.suivante = Some(voisine_vers(&photo, 0.0, -0.0001));
        photo.fiche.suivante.as_mut().unwrap().id = "apres".to_owned();
        photo
    }

    fn identifiant(action: Option<ActionVisionneuse>) -> Option<String> {
        match action {
            Some(ActionVisionneuse::Aller(id)) => Some(id),
            _ => None,
        }
    }

    #[test]
    fn haut_bas_et_espace_vont_aux_photos_voisines() {
        let mut photo = photo_avec_deux_voisines();
        let haut = identifiant(une_image(&mut photo, touche(Key::ArrowUp)));
        assert_eq!(haut.as_deref(), Some("avant"), "↑ : la voisine devant");
        let bas = identifiant(une_image(&mut photo, touche(Key::ArrowDown)));
        assert_eq!(bas.as_deref(), Some("apres"), "↓ : la voisine derrière");
        let espace = identifiant(une_image(&mut photo, touche(Key::Space)));
        assert_eq!(espace.as_deref(), Some("apres"));
        // Sans voisine dans la direction : rien.
        photo.fiche.suivante = None;
        assert!(une_image(&mut photo, touche(Key::ArrowDown)).is_none());
    }

    #[test]
    fn gauche_et_droite_ne_changent_plus_de_photo() {
        let mut photo = photo_avec_deux_voisines();
        for fleche in [Key::ArrowLeft, Key::ArrowRight] {
            assert!(
                une_image(&mut photo, touche(fleche)).is_none(),
                "{fleche:?}"
            );
        }
    }

    #[test]
    fn la_voisine_est_choisie_selon_la_direction_regardee() {
        let photo = photo_avec_deux_voisines();
        let lacet_vers_avant = lacet_vers(
            &photo.fiche,
            photo.fiche.precedente.as_ref().unwrap().position,
        );
        let choisie = |lacet: f64, devant: bool| {
            voisine_dans_la_direction(&photo.fiche, lacet, devant).map(|v| v.id.as_str())
        };
        // Regard vers l'avant : ↑ prend la précédente (au nord), ↓ la suivante (au sud).
        assert_eq!(choisie(lacet_vers_avant, true), Some("avant"));
        assert_eq!(choisie(lacet_vers_avant, false), Some("apres"));
        // Regard vers l'arrière : les rôles s'échangent.
        assert_eq!(choisie(lacet_vers_avant + PI, true), Some("apres"));
        assert_eq!(choisie(lacet_vers_avant + PI, false), Some("avant"));
    }

    #[test]
    fn une_voisine_a_plus_de_90_degres_n_est_pas_choisie() {
        let mut photo = photo_avec_deux_voisines();
        photo.fiche.suivante = None;
        let axe = lacet_vers(
            &photo.fiche,
            photo.fiche.precedente.as_ref().unwrap().position,
        );
        let choisie =
            |lacet: f64, devant: bool| voisine_dans_la_direction(&photo.fiche, lacet, devant);
        assert!(choisie(axe + FRAC_PI_2 - 0.01, true).is_some());
        assert!(
            choisie(axe + FRAC_PI_2 + 0.01, true).is_none(),
            "regard sur le côté"
        );
        assert!(choisie(axe, false).is_none(), "rien derrière");
    }

    #[test]
    fn la_voisine_la_plus_proche_de_la_direction_l_emporte() {
        let mut photo = photo_avec_deux_voisines();
        // Deux voisines devant : celle qui est le plus dans l'axe est choisie.
        photo.fiche.suivante = Some(voisine_vers(&photo, 0.0001, 0.0001));
        photo.fiche.suivante.as_mut().unwrap().id = "oblique".to_owned();
        let axe = lacet_vers(
            &photo.fiche,
            photo.fiche.precedente.as_ref().unwrap().position,
        );
        let choisie = voisine_dans_la_direction(&photo.fiche, axe, true).map(|v| v.id.as_str());
        assert_eq!(choisie, Some("avant"));
    }

    /// Images successives sur un même contexte, avec une photo qui a son image.
    struct Banc {
        contexte: Context,
        photo: PhotoOuverte,
        hauteur: SessionHauteur,
        mouvement: Mouvement,
        temps: f64,
        /// Zone de la photo à la dernière image.
        zone: Rect,
    }

    impl Banc {
        fn nouveau() -> Self {
            let mut hauteur = SessionHauteur::default();
            hauteur.mesures.definir_active(true);
            Self {
                contexte: Context::default(),
                photo: crate::photo::essais::photo_prete_pour_essai(Some(10.0)),
                hauteur,
                mouvement: Mouvement::default(),
                temps: 0.0,
                zone: Rect::NOTHING,
            }
        }

        fn image(&mut self, evenements: Vec<eframe::egui::Event>) -> Option<ActionVisionneuse> {
            self.image_avec(evenements, Modifiers::NONE)
        }

        fn image_avec(
            &mut self,
            evenements: Vec<eframe::egui::Event>,
            modifiers: Modifiers,
        ) -> Option<ActionVisionneuse> {
            self.temps += 0.05;
            let telechargeur = telechargeur(&self.contexte);
            let mut evenements = evenements;
            evenements.insert(0, eframe::egui::Event::ModifiersChanged(modifiers));
            let entree = RawInput {
                events: evenements,
                time: Some(self.temps),
                screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0))),
                ..RawInput::default()
            };
            let (photo, hauteur, mouvement) =
                (&mut self.photo, &mut self.hauteur, &mut self.mouvement);
            let mut action = None;
            let mut zone = Rect::NOTHING;
            let mut sortie = self.contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    // La photo occupe le bas du panneau, moins le bandeau d'informations.
                    let place = ui.max_rect();
                    zone = Rect::from_min_max(
                        place.min,
                        pos2(place.right(), place.bottom() - HAUTEUR_BANDEAU),
                    );
                    action = afficher(
                        ui,
                        photo,
                        &telechargeur,
                        hauteur,
                        mouvement,
                        Dosage::default(),
                        false,
                    );
                });
            });
            self.zone = zone;
            sortie.textures_delta.clear();
            action
        }

        /// Centre à l'écran du bouton d'une commande (la zone exacte de la photo est celle de la dernière image).
        fn centre_commande(&self, ordre: Ordre) -> Pos2 {
            commandes_photo::centre_du_bouton(self.zone, ordre).expect("commandes visibles")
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
    fn le_glisser_compte_tout_le_chemin_depuis_l_appui() {
        // Les premiers petits pas sont sous le seuil à partir duquel egui reconnaît un glisser.
        let lacet_apres = |positions: &[f32]| {
            let mut banc = Banc::nouveau();
            banc.image(Vec::new());
            banc.image(pointeur(pos2(400.0, 300.0), Some(true)));
            for x in positions {
                banc.image(pointeur(pos2(*x, 300.0), None));
            }
            banc.photo.vue.lacet
        };
        let petits_pas = lacet_apres(&[396.0, 392.0, 388.0]);
        let d_un_coup = lacet_apres(&[388.0]);
        assert!(d_un_coup > 0.01, "la vue a tourné");
        assert!(
            (petits_pas - d_un_coup).abs() < 1e-5,
            "{petits_pas} au lieu de {d_un_coup}"
        );
    }

    #[test]
    fn un_glisser_vif_continue_sur_son_elan_sauf_pendant_une_mesure() {
        for mesure in [false, true] {
            let mut banc = Banc::nouveau();
            banc.hauteur.mesures.definir_active(mesure);
            banc.image(Vec::new());
            banc.image(pointeur(pos2(500.0, 300.0), Some(true)));
            for x in [460.0, 420.0, 380.0] {
                banc.image(pointeur(pos2(x, 300.0), None));
            }
            banc.image(pointeur(pos2(340.0, 300.0), Some(false)));
            let au_lacher = banc.photo.vue.lacet;
            for _ in 0..5 {
                banc.image(Vec::new());
            }
            let suite = banc.photo.vue.lacet - au_lacher;
            assert_eq!(suite > 0.01, !mesure, "mesure : {mesure}, suite : {suite}");
        }
    }

    #[test]
    fn la_molette_zoome_sans_tourner_la_vue_ou_que_soit_le_pointeur() {
        for (avant_arriere, pointeur) in [(120.0, pos2(700.0, 150.0)), (-120.0, pos2(60.0, 420.0))]
        {
            let mut banc = Banc::nouveau();
            banc.hauteur.mesures.definir_active(false);
            banc.image(Vec::new());
            let depart = banc.photo.vue;
            let mut evenements = pointeur_seul(pointeur);
            evenements.push(eframe::egui::Event::MouseWheel {
                unit: eframe::egui::MouseWheelUnit::Point,
                delta: vec2(0.0, avant_arriere),
                phase: eframe::egui::TouchPhase::Move,
                source: eframe::egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            });
            banc.image(evenements);
            for _ in 0..20 {
                banc.image(pointeur_seul(pointeur));
            }
            let vue = banc.photo.vue;
            assert_ne!(
                vue.champ_vertical, depart.champ_vertical,
                "le champ a changé"
            );
            assert_eq!((vue.lacet, vue.tangage), (depart.lacet, depart.tangage));
        }
    }

    fn pointeur_seul(p: Pos2) -> Vec<eframe::egui::Event> {
        pointeur(p, None)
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

    fn touche_relachee(key: Key) -> Vec<eframe::egui::Event> {
        vec![eframe::egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    }

    #[test]
    fn la_fleche_gauche_tenue_tourne_la_vue_sans_changer_de_photo() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let avant = banc.photo.vue.lacet;
        assert!(banc.image(touche(Key::ArrowLeft).events).is_none());
        for _ in 0..10 {
            assert!(banc.image(Vec::new()).is_none());
        }
        assert!(
            banc.photo.vue.lacet < avant - 0.1,
            "la vue tourne vers la gauche"
        );
        banc.image(touche_relachee(Key::ArrowLeft));
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        assert!(!banc.mouvement.en_cours(), "la rotation s'éteint");
    }

    #[test]
    fn maj_fleche_gauche_fait_un_quart_de_tour_et_maj_bas_un_demi_tour() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        banc.image_avec(touche_avec_maj(Key::ArrowLeft), Modifiers::SHIFT);
        assert!(banc.mouvement.en_cours());
        banc.image(touche_relachee(Key::ArrowLeft));
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart + FRAC_PI_2).abs() < 1e-6, "{ecart}");
        banc.image_avec(touche_avec_maj(Key::ArrowDown), Modifiers::SHIFT);
        banc.image(touche_relachee(Key::ArrowDown));
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart.abs() - FRAC_PI_2).abs() < 1e-6, "{ecart}");
    }

    /// Maj + ← tenues pendant `images` images : le clavier répète la touche à chacune.
    fn tenir_maj_gauche(banc: &mut Banc, images: usize) {
        for _ in 0..images {
            // egui marque lui-même comme répétition un appui sans relâchement.
            banc.image_avec(touche_avec_maj(Key::ArrowLeft), Modifiers::SHIFT);
        }
    }

    #[test]
    fn maj_fleche_tenue_ne_fait_qu_un_quart_de_tour() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        tenir_maj_gauche(&mut banc, 30);
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart + FRAC_PI_2).abs() < 1e-6, "{ecart}");
    }

    #[test]
    fn relacher_maj_avant_la_fleche_ne_coupe_pas_le_quart_de_tour() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        tenir_maj_gauche(&mut banc, 2);
        banc.image(Vec::new());
        banc.image(Vec::new());
        assert!(banc.mouvement.rotation_animee(), "toujours en route");
        banc.image(touche_relachee(Key::ArrowLeft));
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart + FRAC_PI_2).abs() < 1e-6, "{ecart}");
    }

    #[test]
    fn une_saisie_de_texte_garde_les_fleches_pour_elle() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        banc.contexte
            .memory_mut(|m| m.request_focus(Id::unique("champ_de_texte")));
        banc.image(touche(Key::ArrowRight).events);
        assert_eq!(banc.photo.vue.lacet, depart);
        assert!(!banc.mouvement.en_cours());
    }

    #[test]
    fn plus_et_moins_zooment_et_f11_demande_le_plein_ecran() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let champ = banc.photo.vue.champ_vertical;
        banc.image(touche(Key::Plus).events);
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        assert!((banc.photo.vue.champ_vertical * 1.5 / champ - 1.0).abs() < 1e-3);
        banc.image(touche(Key::Minus).events);
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        assert!((banc.photo.vue.champ_vertical / champ - 1.0).abs() < 1e-3);
        let action = banc.image(touche(Key::F11).events);
        assert!(matches!(action, Some(ActionVisionneuse::PleinEcran)));
    }

    #[test]
    fn un_clic_sur_une_commande_ne_pose_pas_de_visee_et_agit() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_commande(Ordre::ZoomPlus);
        let champ = banc.photo.vue.champ_vertical;
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre, Some(false)));
        assert!(banc.hauteur.mesures.courante().is_none(), "aucune visée");
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        assert!(banc.photo.vue.champ_vertical < champ, "le zoom a agi");
    }

    #[test]
    fn un_clic_sur_le_plein_ecran_le_demande_sans_viser() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_commande(Ordre::PleinEcran);
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        let action = banc.image(pointeur(centre, Some(false)));
        assert!(matches!(action, Some(ActionVisionneuse::PleinEcran)));
        assert!(banc.hauteur.mesures.courante().is_none());
    }

    #[test]
    fn un_glisser_parti_d_une_commande_ne_tourne_pas_la_photo() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_commande(Ordre::ZoomMoins);
        let lacet = banc.photo.vue.lacet;
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre - vec2(40.0, 0.0), None));
        banc.image(pointeur(centre - vec2(80.0, 0.0), None));
        banc.image(pointeur(centre - vec2(80.0, 0.0), Some(false)));
        assert_eq!(banc.photo.vue.lacet, lacet);
        assert!(banc.hauteur.mesures.courante().is_none());
    }

    #[test]
    fn un_clic_sur_une_commande_grisee_ne_vise_pas_non_plus() {
        let mut banc = Banc::nouveau();
        banc.photo.fiche.cap = None;
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_commande(Ordre::Nord);
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre, Some(false)));
        assert!(banc.hauteur.mesures.courante().is_none());
        assert!(!banc.mouvement.en_cours());
    }
}
