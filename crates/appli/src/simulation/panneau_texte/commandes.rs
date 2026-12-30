// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Commandes peintes d'un panneau à texte : onglets fléchés, couleurs, direction.

use coeur::simulation::direction::{Fleche, Fond, PanneauCompose};
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Color32, CornerRadius, Painter, Pos2, Response, Role, Sense, Stroke, StrokeKind, TextStyle, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};
use interface::theme::{self, COULEUR_ACCENT, selecteur_segmente};

use super::formulaire::{Ajout, Formulaire};
use super::parties;

/// Couleurs d'un panneau : le nom, l'emploi (IISR 5e partie, art. 81-1 § B), la teinte du bouton et celle du texte.
const FONDS: [(Fond, &str, &str, Color32, Color32); 4] = [
    (
        Fond::Bleu,
        "Bleu",
        "Rabattement vers une autoroute",
        Color32::from_rgb(0x1f, 0x5f, 0xad),
        Color32::WHITE,
    ),
    (
        Fond::Vert,
        "Vert",
        "Pôle vert, au bout d'une liaison verte",
        Color32::from_rgb(0x0b, 0x7a, 0x3f),
        Color32::WHITE,
    ),
    (
        Fond::Blanc,
        "Blanc",
        "Pôle d'une liaison blanche, d'intérêt local ou point de passage",
        Color32::from_rgb(0xf0, 0xf0, 0xee),
        Color32::BLACK,
    ),
    (
        Fond::Jaune,
        "Jaune",
        "Itinéraire « S » ou « Bis »",
        Color32::from_rgb(0xf5, 0xc5, 0x00),
        Color32::BLACK,
    ),
];
const EXPLICATION: &str =
    "Vert : grande liaison. Bleu : autoroute. Blanc : autres. Jaune : itinéraire bis.";
const FLECHES: [(Fleche, &str); 5] = [
    (Fleche::Gauche, "À gauche"),
    (Fleche::ObliqueGauche, "Oblique à gauche"),
    (Fleche::ToutDroit, "Tout droit"),
    (Fleche::ObliqueDroite, "Oblique à droite"),
    (Fleche::Droite, "À droite"),
];
const RAYON: u8 = 6;
const COTE_DE_FLECHE: f32 = 11.0;
/// Largeur (points) la plus grande du nom d'un onglet.
const LARGEUR_DU_NOM: f32 = 90.0;

/// Une flèche de `cote` points centrée en `centre`, à `angle` degrés de la verticale.
fn fleche(peintre: &Painter, centre: Pos2, angle: f64, cote: f32, couleur: Color32) {
    let (sinus, cosinus) = (angle as f32).to_radians().sin_cos();
    let axe = vec2(sinus, -cosinus);
    let travers = vec2(cosinus, sinus);
    let pointe = centre + axe * (cote / 2.0);
    let trait_ = Stroke::new(1.6, couleur);
    peintre.line_segment([centre - axe * (cote / 2.0), pointe], trait_);
    for sens in [-1.0, 1.0] {
        let aile = pointe - axe * (cote * 0.45) + travers * (sens * cote * 0.38);
        peintre.line_segment([aile, pointe], trait_);
    }
}

/// Fond d'un bouton peint ; `choisi` : cerclé de bleu.
fn fond_de_bouton(
    ui: &Ui,
    reponse: &Response,
    zone: eframe::egui::Rect,
    choisi: bool,
    fond: Option<Color32>,
) {
    let visuels = ui.visuals();
    let fond = fond.unwrap_or(if reponse.hovered() {
        visuels.widgets.hovered.weak_bg_fill
    } else {
        visuels.widgets.inactive.weak_bg_fill
    });
    let trait_ = if choisi {
        Stroke::new(2.0, COULEUR_ACCENT)
    } else {
        Stroke::NONE
    };
    ui.painter().rect(
        zone,
        CornerRadius::same(RAYON),
        fond,
        trait_,
        StrokeKind::Inside,
    );
}

/// « ← Auxonne » : vrai au clic.
fn onglet(ui: &mut Ui, angle: f64, nom: &str, choisi: bool) -> bool {
    let police = TextStyle::Body.resolve(ui.style());
    let couleur = ui.visuals().text_color();
    let mut texte = LayoutJob::simple_singleline(nom.to_owned(), police, couleur);
    texte.wrap.max_width = LARGEUR_DU_NOM;
    texte.wrap.max_rows = 1;
    texte.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(texte);
    let taille = vec2(
        galley.size().x + COTE_DE_FLECHE + 22.0,
        ui.spacing().interact_size.y + 6.0,
    );
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
    let dit = nom.to_owned();
    reponse.widget_info(move || WidgetInfo::selected(Role::Button, true, choisi, &dit));
    fond_de_bouton(ui, &reponse, zone, choisi, None);
    let ici = pos2(zone.left() + 8.0 + COTE_DE_FLECHE / 2.0, zone.center().y);
    fleche(ui.painter(), ici, angle, COTE_DE_FLECHE, couleur);
    let place = pos2(
        zone.left() + COTE_DE_FLECHE + 14.0,
        zone.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(place, galley, couleur);
    reponse.clicked()
}

/// La rangée d'onglets, à la ligne au besoin, et « + » ; rend le rang de la partie cliquée.
pub(super) fn onglets(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    saisie: &PanneauCompose,
    choisie: usize,
) -> Option<usize> {
    let mut clique = None;
    ui.horizontal_wrapped(|ui| {
        for rang in parties::ordre(saisie) {
            let (angle, nom) = parties::onglet(saisie, rang);
            if onglet(ui, angle, nom, rang == choisie) {
                clique = Some(rang);
            }
        }
        formulaire.bouton_d_ajout(ui, " + ", Ajout::Partie, parties::plein(saisie));
    });
    clique
}

/// Les quatre couleurs, peintes, et ce qu'elles disent ; `interdits` : couleurs déjà prises sur cette branche ;
/// `oter` : une corbeille en bout de rangée, vrai au clic.
pub(super) fn couleurs(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    fond: &mut Fond,
    interdits: &[Fond],
    expliquer: bool,
    oter: bool,
) -> bool {
    let mut otee = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let corbeille = if oter { 30.0 } else { 0.0 };
        let largeur = ((ui.available_width() - corbeille - 15.0) / 4.0).floor();
        for (choix, nom, emploi, teinte, encre) in FONDS {
            let interdit = interdits.contains(&choix);
            let taille = vec2(largeur, ui.spacing().interact_size.y + 8.0);
            let sens = if interdit {
                Sense::hover()
            } else {
                Sense::click()
            };
            let (zone, reponse) = ui.allocate_exact_size(taille, sens);
            let choisi = *fond == choix;
            reponse.widget_info(move || WidgetInfo::selected(Role::Button, !interdit, choisi, nom));
            let (fond_peint, encre_peinte) = if interdit {
                (teinte.gamma_multiply(0.35), encre.gamma_multiply(0.5))
            } else {
                (teinte, encre)
            };
            ui.painter()
                .rect_filled(zone, CornerRadius::same(RAYON), fond_peint);
            if choisi {
                // Un liseré sombre détache le cadre bleu d'un bouton bleu
                let rayon = CornerRadius::same(RAYON);
                let sombre = Stroke::new(2.0, ui.visuals().extreme_bg_color);
                ui.painter()
                    .rect_stroke(zone.shrink(2.5), rayon, sombre, StrokeKind::Inside);
                let bleu = Stroke::new(2.5, COULEUR_ACCENT);
                ui.painter()
                    .rect_stroke(zone, rayon, bleu, StrokeKind::Inside);
            }
            ui.painter().text(
                zone.center(),
                eframe::egui::Align2::CENTER_CENTER,
                nom,
                eframe::egui::FontId::new(13.0, theme::famille_grasse()),
                encre_peinte,
            );
            let infobulle = if interdit {
                "Déjà présente sur cette branche"
            } else {
                emploi
            };
            if reponse.on_hover_text(infobulle).clicked() && !interdit && !choisi {
                *fond = choix;
                formulaire.a_valider = true;
            }
        }
        if oter {
            let icone = crate::icones::Icone::Supprimer;
            otee = crate::boite::fiche::bouton_icone(ui, icone, "Ôter la couleur").clicked();
        }
    });
    if expliquer {
        theme::note(ui, EXPLICATION);
    }
    otee
}

/// Les cinq flèches d'un registre.
pub(super) fn fleches(ui: &mut Ui, formulaire: &mut Formulaire, valeur: &mut Fleche) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let largeur = ((ui.available_width() - 20.0) / 5.0).floor();
        for (choix, nom) in FLECHES {
            let taille = Vec2::new(largeur, ui.spacing().interact_size.y + 8.0);
            let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
            let choisi = *valeur == choix;
            reponse.widget_info(move || WidgetInfo::selected(Role::Button, true, choisi, nom));
            fond_de_bouton(ui, &reponse, zone, choisi, None);
            let angle = parties::angle_de_la_fleche(choix);
            let couleur = ui.visuals().text_color();
            fleche(ui.painter(), zone.center(), angle, 15.0, couleur);
            if reponse.on_hover_text(nom).clicked() && !choisi {
                *valeur = choix;
                formulaire.a_valider = true;
            }
        }
    });
}

/// Un choix à deux positions, pris en compte tout de suite.
pub(super) fn bascule<T: PartialEq + Copy>(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    valeur: &mut T,
    options: [(T, &str); 2],
) {
    let avant = *valeur;
    let options = options.map(|(choix, nom)| (choix, nom, nom));
    selecteur_segmente(ui, valeur, &options);
    formulaire.a_valider |= *valeur != avant;
}
