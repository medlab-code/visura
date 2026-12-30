// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Éléments communs aux pages du panneau : cartes, tuiles, lignes de liste, réglages repliés et glissières.

use std::hash::Hash;
use std::ops::RangeInclusive;

use coeur::simulation::objets::Dessin;
use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Align2, Button, Color32, CornerRadius, DragValue, Event, FontId, Frame, Id, Label,
    Layout, Margin, Pos2, Rect, Response, RichText, Role, Sense, Shape, Slider, SliderClamping,
    Stroke, StrokeKind, TextStyle, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use interface::theme::{self, COULEUR_ACCENT, COULEUR_CONFORT, COULEUR_VIGILANCE, nombre};

use crate::boite::fiche::{bouton_icone, gras};
use crate::boite::onglet_dessus::prendre_la_molette;
use crate::icones::Icone;
use crate::simulation::{Simulation, vignettes};

/// Pas (m) des décalages et des largeurs : un cran de molette.
pub const PAS_AU_CENTIMETRE: f64 = 0.01;
/// Écart (points) sous lequel le pointeur n'a pas bougé : choix de Visura, un tremblement de la main.
const POINTEUR_IMMOBILE: f32 = 4.0;
const RAYON_DE_CARTE: u8 = 8;
const RAYON_DE_PASTILLE: f32 = 10.0;
const HAUTEUR_DE_TUILE: f32 = 72.0;
pub(crate) const HAUTEUR_DE_LIGNE: f32 = 46.0;
const COTE_DE_VIGNETTE: f32 = 32.0;

pub fn vigilance(ui: &mut Ui, texte: &str) {
    let couleur = theme::texte_colore(ui, COULEUR_VIGILANCE);
    theme::alerte(ui, couleur, texte);
}

/// « 0 point », « 1 point », « 4 points ».
pub fn compte(nombre: usize, unite: &str) -> String {
    let pluriel = if nombre > 1 { "s" } else { "" };
    format!("{nombre} {unite}{pluriel}")
}

/// Petit texte atténué, avec retour à la ligne.
pub fn aide(ui: &mut Ui, texte: &str) {
    theme::note(ui, texte);
}

/// Bouton de l'action principale sur toute la largeur.
pub fn bouton_large(ui: &mut Ui, texte: &str, principal: bool) -> Response {
    let taille = vec2(ui.available_width(), ui.spacing().interact_size.y + 8.0);
    let bouton = if principal {
        Button::new(RichText::new(texte).color(Color32::WHITE)).fill(theme::COULEUR_ACTION)
    } else {
        Button::new(texte)
    };
    ui.add_sized(taille, bouton)
}

/// Un bloc encadré ; `active` : la tâche en cours, cerclée de bleu.
pub fn carte<R>(ui: &mut Ui, active: bool, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    let trait_ = if active {
        Stroke::new(1.5, COULEUR_ACCENT)
    } else {
        Stroke::new(1.5, Color32::TRANSPARENT)
    };
    Frame::NONE
        .fill(ui.visuals().faint_bg_color)
        .stroke(trait_)
        .corner_radius(CornerRadius::same(RAYON_DE_CARTE))
        .inner_margin(Margin::same(9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contenu(ui)
        })
        .inner
}

/// Rond numéroté, ou coche verte quand c'est fait.
pub fn pastille(ui: &Ui, centre: Pos2, numero: usize, fait: bool, actif: bool) {
    let fond = if fait {
        COULEUR_CONFORT
    } else if actif {
        COULEUR_ACCENT
    } else {
        ui.visuals().widgets.inactive.bg_fill
    };
    ui.painter().circle_filled(centre, RAYON_DE_PASTILLE, fond);
    let couleur = if fait {
        Color32::WHITE
    } else if actif {
        Color32::BLACK
    } else {
        ui.visuals().text_color()
    };
    if fait {
        let zone = Rect::from_center_size(centre, Vec2::splat(2.0 * RAYON_DE_PASTILLE));
        Icone::Copie.dessiner_a_la_taille(ui, zone, couleur, 14.0);
    } else {
        ui.painter().text(
            centre,
            Align2::CENTER_CENTER,
            numero.to_string(),
            FontId::new(12.0, theme::famille_grasse()),
            couleur,
        );
    }
}

/// Grand bouton à icône ; `choisie` : l'outil en cours.
pub fn tuile(ui: &mut Ui, icone: Icone, libelle: &str, largeur: f32, choisie: bool) -> Response {
    let (zone, reponse) = ui.allocate_exact_size(vec2(largeur, HAUTEUR_DE_TUILE), Sense::click());
    let actif = ui.is_enabled();
    reponse.widget_info(|| WidgetInfo::labeled(Role::Button, actif, libelle));
    let visuels = ui.visuals();
    let fond = if actif && reponse.hovered() {
        visuels.widgets.hovered.weak_bg_fill
    } else {
        visuels.widgets.inactive.weak_bg_fill
    };
    let trait_ = if choisie {
        Stroke::new(1.5, COULEUR_ACCENT)
    } else {
        Stroke::NONE
    };
    let couleur = visuels.text_color();
    ui.painter().rect(
        zone,
        CornerRadius::same(RAYON_DE_CARTE),
        fond,
        trait_,
        StrokeKind::Inside,
    );
    let haut = Rect::from_min_size(zone.min + vec2(0.0, 8.0), vec2(largeur, 24.0));
    icone.dessiner_a_la_taille(ui, haut, couleur, 24.0);
    let mut police = TextStyle::Body.resolve(ui.style());
    police.size -= 1.0;
    let mut texte = LayoutJob::simple(libelle.to_owned(), police, couleur, largeur - 6.0);
    texte.halign = Align::Center;
    let galley = ui.painter().layout_job(texte);
    let haut_du_texte = pos2(zone.center().x, zone.top() + 36.0);
    ui.painter().galley(haut_du_texte, galley, couleur);
    reponse
}

/// Largeur de chaque tuile d'une rangée de trois.
pub fn largeur_de_tuile(ui: &Ui) -> f32 {
    ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).floor()
}

/// Ce que demande une ligne d'une liste.
pub enum Demande {
    Choisir,
    Basculer,
    Dupliquer,
    Supprimer,
}

pub enum Vignette {
    Icone(Icone),
    Dessin(Dessin),
}

pub struct LigneDeListe<'a> {
    pub vignette: Vignette,
    pub nom: String,
    pub detail: String,
    pub alerte: bool,
    pub visible: bool,
    pub dupliquer: Option<Result<(), &'static str>>,
    pub choisie: bool,
    pub infobulle: &'a str,
}

/// Vignette, nom et essentiel, œil et corbeille ; la ligne entière choisit l'élément.
pub fn ligne_de_liste(
    ui: &mut Ui,
    simulation: &mut Simulation,
    ligne: LigneDeListe<'_>,
) -> Option<Demande> {
    let taille = vec2(ui.available_width(), HAUTEUR_DE_LIGNE);
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
    let nom = ligne.nom.clone();
    reponse.widget_info(move || WidgetInfo::labeled(Role::Button, true, &nom));
    let fond = if reponse.hovered() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        ui.visuals().faint_bg_color
    };
    let trait_ = if ligne.choisie {
        Stroke::new(1.5, COULEUR_ACCENT)
    } else {
        Stroke::NONE
    };
    ui.painter().rect(
        zone,
        CornerRadius::same(RAYON_DE_CARTE),
        fond,
        trait_,
        StrokeKind::Inside,
    );
    let mut demande = reponse
        .on_hover_text(ligne.infobulle)
        .clicked()
        .then_some(Demande::Choisir);
    let cote = Vec2::splat(COTE_DE_VIGNETTE);
    let image = Rect::from_min_size(zone.left_center() + vec2(8.0, -cote.y / 2.0), cote);
    match ligne.vignette {
        Vignette::Dessin(dessin) if vignettes::peindre(ui, simulation, dessin, image) => {}
        Vignette::Dessin(_) => {
            Icone::Panneau.dessiner_a_la_taille(ui, image, ui.visuals().text_color(), 22.0);
        }
        Vignette::Icone(icone) => {
            icone.dessiner_a_la_taille(ui, image, ui.visuals().text_color(), 22.0);
        }
    }
    let interieur = Rect::from_min_max(
        pos2(image.right() + 8.0, zone.top() + 5.0),
        pos2(zone.right() - 4.0, zone.bottom() - 4.0),
    );
    let mut contenu = ui.new_child(
        UiBuilder::new()
            .max_rect(interieur)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let ui = &mut contenu;
    ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
    if bouton_icone(ui, Icone::Supprimer, "Supprimer").clicked() {
        demande = Some(Demande::Supprimer);
    }
    if let Some(possible) = ligne.dupliquer {
        let clic = ui
            .add_enabled_ui(possible.is_ok(), |ui| {
                bouton_icone(ui, Icone::Copier, "Dupliquer")
            })
            .inner;
        match possible {
            Ok(()) if clic.clicked() => demande = Some(Demande::Dupliquer),
            Ok(()) => {}
            Err(raison) => {
                clic.on_disabled_hover_text(raison);
            }
        }
    }
    let (oeil, infobulle) = if ligne.visible {
        (Icone::Oeil, "Masquer")
    } else {
        (Icone::OeilFerme, "Voir")
    };
    if bouton_icone(ui, oeil, infobulle).clicked() {
        demande = Some(Demande::Basculer);
    }
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.horizontal(|ui| {
            if ligne.alerte {
                theme::icone_attention(ui, 14.0);
            }
            ui.add(Label::new(ligne.nom).selectable(false).truncate());
        });
        let detail = RichText::new(ligne.detail).small().weak();
        ui.add(Label::new(detail).selectable(false).truncate());
    });
    demande
}

/// « Réglages fins » : repliés, avec en dessous le résumé des valeurs.
pub fn reglages_fins(ui: &mut Ui, cle: &str, resume: &str, contenu: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(cle);
    let mut etat = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    ui.separator();
    let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click());
    if reponse.clicked() {
        etat.toggle(ui);
    }
    let ouvert = etat.is_open();
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, ouvert, "Réglages fins"));
    let couleur = ui.style().interact(&reponse).fg_stroke.color;
    chevron(ui, zone.left_center() + vec2(6.0, 0.0), ouvert, couleur);
    ui.painter().text(
        zone.left_center() + vec2(20.0, 0.0),
        Align2::LEFT_CENTER,
        "Réglages fins",
        FontId::new(
            TextStyle::Body.resolve(ui.style()).size,
            theme::famille_grasse(),
        ),
        couleur,
    );
    if !ouvert && !resume.is_empty() {
        ui.indent(("résumé", cle), |ui| aide(ui, resume));
    }
    etat.show_body_unindented(ui, contenu);
}

fn chevron(ui: &Ui, centre: Pos2, ouvert: bool, couleur: Color32) {
    let points = if ouvert {
        [(-4.0, -2.5), (0.0, 2.5), (4.0, -2.5)]
    } else {
        [(-2.5, -4.0), (2.5, 0.0), (-2.5, 4.0)]
    };
    let points = points
        .map(|(x, y): (f32, f32)| centre + vec2(x, y))
        .to_vec();
    ui.painter()
        .add(Shape::line(points, Stroke::new(1.6, couleur)));
}

/// Libellé à gauche, valeur à droite, glissière dessous. `cle` nomme la glissière : le libellé peut changer pendant
/// qu'on la tient. Rend la réponse de la glissière et vrai si la valeur change.
fn glissiere_titree(
    ui: &mut Ui,
    cle: impl Hash + std::fmt::Debug + Copy,
    libelle: &str,
    valeur: &mut f64,
    etendue: RangeInclusive<f64>,
    (pas, decimales, unite): (f64, usize, &str),
) -> (Response, bool) {
    ui.push_id(cle, |ui| {
        let lire = |texte: &str| {
            let texte = texte.replace(unite.trim(), "");
            texte
                .trim()
                .replace(',', ".")
                .replace('−', "-")
                .parse()
                .ok()
        };
        let mut change = false;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let champ = DragValue::new(valeur)
                    .range(etendue.clone())
                    // Montrer une valeur hors des bornes, d'une autre vue, ne la change pas
                    .clamp_existing_to_range(false)
                    .speed(pas)
                    .suffix(unite)
                    .custom_formatter(move |v, _| nombre(v, decimales))
                    .custom_parser(lire);
                change |= ui.add(champ).changed();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(libelle).wrap());
                });
            });
        });
        ui.spacing_mut().slider_width = ui.available_width();
        let glissiere = Slider::new(valeur, etendue)
            .step_by(pas)
            .clamping(SliderClamping::Edits)
            .show_value(false);
        let reponse = ui.add(glissiere);
        change |= reponse.changed();
        (reponse, change)
    })
    .inner
}

/// Glissière d'une valeur sans molette.
pub fn glissiere(
    ui: &mut Ui,
    cle: &str,
    libelle: &str,
    valeur: &mut f64,
    etendue: RangeInclusive<f64>,
    format: (f64, usize, &str),
) -> bool {
    glissiere_titree(ui, cle, libelle, valeur, etendue, format).1
}

/// Glissière d'une valeur en mètres, réglée aussi à la molette, `pas` m par cran. Vrai si la valeur change.
pub fn glissiere_en_metres(
    ui: &mut Ui,
    cle: &str,
    libelle: &str,
    valeur: &mut f64,
    etendue: RangeInclusive<f64>,
    pas: f64,
    aide: &str,
) -> bool {
    glissiere_a_la_molette(ui, cle, libelle, valeur, etendue, (pas, 2, " m"), aide)
}

/// Glissière réglée aussi à la molette, un pas de `format` par cran. Vrai si la valeur change.
pub fn glissiere_a_la_molette(
    ui: &mut Ui,
    cle: &str,
    libelle: &str,
    valeur: &mut f64,
    etendue: RangeInclusive<f64>,
    format: (f64, usize, &str),
    aide: &str,
) -> bool {
    let pas = format.0;
    let (reponse, change) = glissiere_titree(ui, cle, libelle, valeur, etendue.clone(), format);
    let reponse = reponse.on_hover_text(aide);
    // Une glissière grisée se dit survolée aussi.
    let survolee = reponse.enabled() && reponse.hovered();
    let crans = if survolee && !amenee_par_le_defilement(ui) {
        prendre_la_molette(ui)
    } else {
        0
    };
    if crans != 0 {
        *valeur = apres_crans(*valeur, crans, pas).clamp(*etendue.start(), *etendue.end());
    }
    change || crans != 0
}

/// Glissière de 0 à 100 % d'une part de 0 à 1.
pub fn pourcentage(ui: &mut Ui, libelle: &str, part: &mut f32) {
    let mut cent = f64::from(*part * 100.0).round();
    if glissiere(ui, libelle, libelle, &mut cent, 0.0..=100.0, (1.0, 0, " %")) {
        *part = (cent / 100.0) as f32;
    }
}

/// Place du pointeur au dernier cran de molette qu'aucune glissière n'a pris.
pub fn id_du_defilement() -> Id {
    Id::unique("simulation : défilement du panneau")
}

/// À la fin du contenu du panneau : les crans qui restent le font défiler.
pub fn noter_le_defilement(ui: &Ui) {
    let place = ui.input(|i| {
        let defile = |e: &Event| matches!(e, Event::MouseWheel { .. });
        i.pointer
            .latest_pos()
            .filter(|_| i.events.iter().any(defile))
    });
    if let Some(place) = place {
        ui.data_mut(|d| d.insert_temp(id_du_defilement(), place));
    }
}

/// Le pointeur n'a pas bougé depuis que le panneau défile : c'est la glissière qui est venue sous lui, et elle ne doit pas
/// changer de valeur à l'insu de l'utilisateur.
fn amenee_par_le_defilement(ui: &Ui) -> bool {
    let place = ui.data(|d| d.get_temp::<Pos2>(id_du_defilement()));
    let pointeur = ui.input(|i| i.pointer.latest_pos());
    place
        .zip(pointeur)
        .is_some_and(|(place, pointeur)| place.distance(pointeur) < POINTEUR_IMMOBILE)
}

/// Valeur (m) après `crans` de molette, ramenée sur la grille des pas : vers le haut, elle croît.
pub fn apres_crans(valeur: f64, crans: i32, pas: f64) -> f64 {
    ((valeur / pas).round() + f64::from(crans)) * pas
}

/// Un intertitre du panneau.
pub fn titre(ui: &mut Ui, texte: &str) {
    ui.add_space(4.0);
    ui.label(gras(texte));
}
