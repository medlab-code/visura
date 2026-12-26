// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fiches de la boîte d'informations, au style de `web-measures` (`.fiche-couche` de `src/style.css`) : cadre fin et
//! arrondi, icône, titre en gras, sous-titre atténué, actions à droite.

use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, CursorIcon, FontId, Frame, Id,
    InnerResponse, Label, Layout, Margin, Response, RichText, Role, Sense, Stroke, StrokeKind,
    TextStyle, Ui, UiBuilder, Vec2, Visuals, Widget, WidgetInfo, lerp, pos2, vec2,
};
use interface::theme;

use crate::icones::Icone;
use crate::mesures::valeur_mesuree::ValeurMesuree;

/// Marge autour du contenu d'un onglet.
pub const MARGE_CONTENU: i8 = 10;
/// Espace vertical entre deux fiches.
pub const ESPACE_FICHES: f32 = 8.0;
const RAYON: u8 = 8;
const MARGES: Margin = Margin::symmetric(10, 8);
const ECART_ICONE: f32 = 10.0;
const RAYON_BOUTON: u8 = 6;
/// Espace vertical entre deux lignes « libellé, valeur ».
const ESPACE_LIGNES: f32 = 5.0;
/// Largeur de fiche à partir de laquelle deux boutons tiennent sur une ligne.
const LARGEUR_POUR_DEUX: f32 = 360.0;
/// Colonne des libellés des réglages.
const LARGEUR_LIBELLE: f32 = 104.0;
const LARGEUR_MIN_CHAMP: f32 = 110.0;
pub const TAILLE_INTERRUPTEUR: Vec2 = vec2(34.0, 18.0);

/// Fond d'une fiche : un peu plus clair que le panneau, dans les deux thèmes.
fn fond(visuels: &Visuals) -> Color32 {
    let part = if visuels.dark_mode { 0.05 } else { 0.8 };
    visuels.panel_fill.lerp_to_gamma(Color32::WHITE, part)
}

/// Filet du cadre d'une fiche et des barres d'onglets.
pub fn filet(visuels: &Visuals) -> Stroke {
    let couleur = visuels.panel_fill.lerp_to_gamma(visuels.text_color(), 0.16);
    Stroke::new(1.0, couleur)
}

/// Fiche sur toute la largeur.
pub fn fiche<R>(ui: &mut Ui, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    let cadre = filet(ui.visuals());
    fiche_cadree(ui, cadre, contenu)
}

/// Fiche au cadre bleu si elle montre ce qui est en cours ou choisi.
pub fn fiche_selon<R>(ui: &mut Ui, choisie: bool, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    if choisie {
        fiche_cadree(ui, Stroke::new(1.5, theme::COULEUR_ACTION), contenu)
    } else {
        fiche(ui, contenu)
    }
}

fn fiche_cadree<R>(ui: &mut Ui, cadre: Stroke, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::NONE
        .fill(fond(ui.visuals()))
        .stroke(cadre)
        .corner_radius(CornerRadius::same(RAYON))
        .inner_margin(MARGES)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contenu(ui)
        })
        .inner
}

/// Fiche réduite à son [`en_tete`].
pub fn fiche_titree<R>(
    ui: &mut Ui,
    icone: Icone,
    titre: &str,
    sous_titre: &str,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    fiche(ui, |ui| en_tete(ui, icone, titre, sous_titre, actions))
}

/// Haut d'une fiche : icône, titre, sous-titre, puis `actions` à droite (la première est la plus à droite). Un texte
/// trop long est coupé ; il se lit en entier au survol. Le sous-titre est discret, sauf s'il a sa propre couleur.
pub fn en_tete<R>(
    ui: &mut Ui,
    icone: Icone,
    titre: &str,
    sous_titre: impl Into<RichText>,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    let hauteur_textes =
        ui.text_style_height(&TextStyle::Body) + ui.text_style_height(&TextStyle::Small);
    let hauteur = hauteur_textes.max(ui.spacing().interact_size.y);
    let taille = vec2(ui.available_width(), hauteur);
    ui.allocate_ui_with_layout(taille, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(hauteur);
        ui.spacing_mut().item_spacing.x = ECART_ICONE;
        icone.afficher(ui, ui.visuals().weak_text_color());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let resultat = actions(ui);
            ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(Label::new(gras(titre)).truncate());
                ui.add(Label::new(sous_titre.into().small().weak()).truncate());
            });
            resultat
        })
        .inner
    })
    .inner
}

/// Texte courant en gras.
pub fn gras(texte: &str) -> RichText {
    RichText::new(texte).family(theme::famille_grasse())
}

/// Titre discret au-dessus d'un groupe de fiches.
pub fn intertitre(ui: &mut Ui, texte: &str) {
    ui.add_space(4.0);
    ui.label(gras(texte).small().color(ui.visuals().weak_text_color()));
}

/// Fiche d'une liste vide : grande icône, titre et ce qu'il faut faire, centrés.
pub fn fiche_vide(ui: &mut Ui, icone: Icone, titre: &str, texte: &str) {
    fiche(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(10.0);
            icone.afficher(ui, ui.visuals().weak_text_color());
            ui.add_space(2.0);
            ui.label(gras(titre));
            ui.add(Label::new(RichText::new(texte).weak()).wrap());
            ui.add_space(10.0);
        });
    });
}

/// Bouton sans cadre, réduit à son icône ; le fond apparaît au survol. Son nom est dans l'infobulle.
pub fn bouton_icone(ui: &mut Ui, icone: Icone, infobulle: &str) -> Response {
    let cote = ui.spacing().interact_size.y;
    let (zone, reponse) = ui.allocate_exact_size(Vec2::splat(cote), Sense::click());
    let actif = ui.is_enabled();
    reponse.widget_info(|| WidgetInfo::labeled(Role::Button, actif, infobulle));
    let vif = reponse.hovered() || reponse.has_focus();
    if vif {
        let fond = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(zone, RAYON_BOUTON, fond);
    }
    let couleur = if vif {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    icone.dessiner(ui, zone, couleur);
    reponse.on_hover_text(infobulle)
}

/// [`bouton_icone`], grisé si `raison` dit pourquoi il ne peut pas servir.
pub fn bouton_icone_ou_raison(
    ui: &mut Ui,
    icone: Icone,
    infobulle: &str,
    raison: Option<&str>,
) -> Response {
    let reponse = ui
        .add_enabled_ui(raison.is_none(), |ui| bouton_icone(ui, icone, infobulle))
        .inner;
    match raison {
        Some(raison) => reponse.on_disabled_hover_text(raison),
        None => reponse,
    }
}

/// Bouton de l'action principale : bleu, texte blanc.
pub fn bouton_bleu(texte: &str) -> Button<'_> {
    Button::new(RichText::new(texte).color(Color32::WHITE)).fill(theme::COULEUR_ACTION)
}

/// Largeur commune des boutons d'une fiche : deux par ligne, ou un seul si la fiche est étroite. À poser dans un
/// `horizontal_wrapped`.
pub fn largeur_de_bouton(ui: &Ui) -> f32 {
    let largeur = ui.available_width();
    if largeur < LARGEUR_POUR_DEUX {
        return largeur;
    }
    ((largeur - ui.spacing().item_spacing.x) / 2.0).floor()
}

/// Valeur mise en avant, en grand et en gras, suivie de sa précision.
pub fn grande_valeur(ui: &mut Ui, valeur: &ValeurMesuree) -> Response {
    let corps = TextStyle::Body.resolve(ui.style()).size;
    let grande = FontId::new(corps * 1.9, theme::famille_grasse());
    ui.horizontal(|ui| {
        ui.label(RichText::new(&valeur.valeur).font(grande));
        ui.label(RichText::new(&valeur.precision).weak());
    })
    .response
}

/// Libellé atténué d'un réglage, puis `contenu`, aligné avec celui des autres réglages et qui passe à la ligne si la
/// place manque. La réponse est celle du libellé, pour son infobulle.
pub fn reglage<R>(
    ui: &mut Ui,
    libelle: &str,
    contenu: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let largeur = LARGEUR_LIBELLE.min(ui.available_width() * 0.45);
    reglage_au_libelle_de(ui, largeur, libelle, contenu)
}

/// [`reglage`] dont le libellé prend `largeur` points.
pub fn reglage_au_libelle_de<R>(
    ui: &mut Ui,
    largeur: f32,
    libelle: &str,
    contenu: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    ui.horizontal_top(|ui| {
        let taille = vec2(largeur, ui.spacing().interact_size.y);
        let couleur = ui.visuals().weak_text_color();
        let texte = Label::new(RichText::new(libelle).color(couleur)).truncate();
        let reponse = ui
            .allocate_ui_with_layout(taille, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(taille);
                ui.add(texte)
            })
            .inner;
        InnerResponse::new(ui.horizontal_wrapped(contenu).inner, reponse)
    })
    .inner
}

/// Largeur à donner à un champ pour laisser `place` points à ce qui le suit ; à défaut de place, le reste de la ligne ou
/// la ligne suivante entière.
pub fn largeur_de_champ(ui: &Ui, place: f32) -> f32 {
    // Un point de moins : à l'arrondi près, ce qui suit tient sur la ligne.
    let reste = ui.available_width() - 1.0;
    let ligne = ui.max_rect().width() - 1.0;
    [reste - place, reste]
        .into_iter()
        .find(|&largeur| largeur >= LARGEUR_MIN_CHAMP)
        .unwrap_or(ligne)
}

/// Réglage à deux états : le texte à gauche, l'interrupteur à droite. Un clic n'importe où sur la ligne le change.
pub fn interrupteur<'a>(largeur: f32, allume: &'a mut bool, texte: &'a str) -> impl Widget + 'a {
    move |ui: &mut Ui| {
        let taille = vec2(largeur, ui.spacing().interact_size.y);
        let (zone, mut reponse) = ui.allocate_exact_size(taille, Sense::click());
        if reponse.clicked() {
            *allume = !*allume;
            reponse.mark_changed();
        }
        let actif = ui.is_enabled();
        reponse.widget_info(|| WidgetInfo::selected(Role::CheckBox, actif, *allume, texte));
        let police = TextStyle::Body.resolve(ui.style());
        let couleur = ui.visuals().text_color();
        ui.painter().text(
            zone.left_center(),
            Align2::LEFT_CENTER,
            texte,
            police,
            couleur,
        );
        let piste = Align2::RIGHT_CENTER.align_size_within_rect(TAILLE_INTERRUPTEUR, zone);
        let part = ui.ctx().animate_bool_responsive(reponse.id, *allume);
        let eteint = ui.visuals().panel_fill.lerp_to_gamma(couleur, 0.3);
        let rayon = piste.height() / 2.0;
        ui.painter().rect(
            piste,
            rayon,
            eteint.lerp_to_gamma(theme::COULEUR_ACTION, part),
            if reponse.has_focus() {
                ui.visuals().selection.stroke
            } else {
                Stroke::NONE
            },
            StrokeKind::Outside,
        );
        let x = lerp(piste.left() + rayon..=piste.right() - rayon, part);
        ui.painter()
            .circle_filled(pos2(x, piste.center().y), rayon - 2.5, Color32::WHITE);
        reponse
    }
}

/// État de la fiche repliable `titre`, gardé par egui.
fn etat_de_la_fiche(contexte: &Context, titre: &str) -> CollapsingState {
    let id = Id::unique(("fiche_repliable", titre));
    CollapsingState::load_with_default_open(contexte, id, false)
}

#[cfg(test)]
pub fn deplier_pour_essai(contexte: &Context, titre: &str) {
    let mut etat = etat_de_la_fiche(contexte, titre);
    etat.set_open(true);
    etat.store(contexte);
}

/// Fiche repliée par défaut : son titre et, à droite, le `resume` de ce qu'elle règle. Rend `None` tant qu'elle est
/// repliée.
pub fn fiche_repliable<R>(
    ui: &mut Ui,
    titre: &str,
    resume: &str,
    contenu: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    fiche(ui, |ui| repliable(ui, titre, resume, contenu))
}

/// Comme [`fiche_repliable`], sans cadre : à la fin d'une fiche.
pub fn repliable<R>(
    ui: &mut Ui,
    titre: &str,
    resume: &str,
    contenu: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    ui.scope(|ui| {
        let mut etat = etat_de_la_fiche(ui.ctx(), titre);
        let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
        let ligne = UiBuilder::new().id_salt("titre").sense(Sense::click());
        let reponse = ui
            .scope_builder(ligne, |ui| {
                ui.allocate_ui_with_layout(taille, Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_size(taille);
                    let fleche = if etat.is_open() {
                        Icone::Replier
                    } else {
                        Icone::Suivant
                    };
                    fleche.afficher(ui, ui.visuals().weak_text_color());
                    ui.add(Label::new(titre).selectable(false));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let resume = RichText::new(resume).small().weak();
                        ui.add(Label::new(resume).selectable(false).truncate());
                    });
                });
            })
            .response
            .on_hover_cursor(CursorIcon::PointingHand);
        reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, etat.is_open(), titre));
        if reponse.clicked() {
            etat.toggle(ui);
        }
        etat.show_body_unindented(ui, contenu)
            .map(|reponse| reponse.inner)
    })
    .inner
}

/// Fond de la ligne choisie d'une liste.
pub fn fond_choisi() -> Color32 {
    theme::COULEUR_ACTION.gamma_multiply(0.25)
}

/// Bouton à droite d'un champ de saisie : `place` est la largeur que [`largeur_de_champ`] lui a laissée, espace compris.
pub fn bouton_de_champ<'a>(ui: &Ui, texte: &'a str, place: f32) -> Button<'a> {
    Button::new(texte).min_size(vec2(place - ui.spacing().item_spacing.x, 0.0))
}

/// Voyant rond de couleur, centré sur la première ligne du texte qui suit.
pub fn voyant(ui: &mut Ui, couleur: Color32) {
    let hauteur = ui.text_style_height(&TextStyle::Body);
    let (zone, _) = ui.allocate_exact_size(vec2(10.0, hauteur), Sense::hover());
    ui.painter().circle_filled(zone.center(), 4.0, couleur);
}

/// Une ligne de [`lignes`] : voyant éventuel, libellé atténué, valeur.
pub struct Ligne<'a> {
    pub voyant: Option<Color32>,
    pub libelle: &'a str,
    pub valeur: String,
    /// Infobulle de la valeur.
    pub aide: Option<&'a str>,
}

impl<'a> Ligne<'a> {
    pub fn new(libelle: &'a str, valeur: impl Into<String>) -> Self {
        Self {
            voyant: None,
            libelle,
            valeur: valeur.into(),
            aide: None,
        }
    }

    pub fn avec_voyant(self, couleur: Color32) -> Self {
        Self {
            voyant: Some(couleur),
            ..self
        }
    }

    pub fn avec_aide(self, aide: &'a str) -> Self {
        Self {
            aide: Some(aide),
            ..self
        }
    }
}

/// Lignes « libellé, valeur » aux valeurs alignées. Une valeur longue passe à la ligne sous elle-même ; elle peut être
/// sélectionnée pour être copiée.
pub fn lignes(ui: &mut Ui, lignes: &[Ligne]) {
    let police = TextStyle::Body.resolve(ui.style());
    let largeur_des_libelles = lignes
        .iter()
        .map(|ligne| {
            ui.painter()
                .layout_no_wrap(
                    ligne.libelle.to_owned(),
                    police.clone(),
                    Color32::PLACEHOLDER,
                )
                .size()
                .x
        })
        .fold(0.0, f32::max);
    ui.spacing_mut().item_spacing.y = ESPACE_LIGNES;
    for ligne in lignes {
        ui.horizontal_top(|ui| {
            if let Some(couleur) = ligne.voyant {
                voyant(ui, couleur);
            }
            let hauteur = ui.text_style_height(&TextStyle::Body);
            let (zone, _) =
                ui.allocate_exact_size(vec2(largeur_des_libelles, hauteur), Sense::hover());
            ui.painter().text(
                zone.left_top(),
                Align2::LEFT_TOP,
                ligne.libelle,
                police.clone(),
                ui.visuals().weak_text_color(),
            );
            let valeur = ui.add(Label::new(&ligne.valeur).wrap().selectable(true));
            if let Some(aide) = ligne.aide {
                valeur.on_hover_text(aide);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Event, Pos2, RawInput};

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

    /// Une image d'une fiche repliable, avec le centre de son titre ; vrai si son contenu est affiché.
    fn image(contexte: &Context, evenements: Vec<Event>) -> (bool, Pos2) {
        let mut deplie = false;
        let entree = RawInput {
            events: evenements,
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            CentralPanel::default().show(ui, |ui| {
                let contenu = fiche_repliable(ui, "Filtre", "aucun", |ui| ui.label("contenu"));
                deplie = contenu.is_some();
            });
        });
        sortie.textures_delta.clear();
        (deplie, centre_du_texte(&sortie.shapes, "Filtre"))
    }

    #[test]
    fn une_fiche_repliable_s_ouvre_d_un_clic_sur_son_titre() {
        let contexte = Context::default();
        let (deplie, titre) = image(&contexte, Vec::new());
        assert!(!deplie);
        image(&contexte, vec![Event::PointerMoved(titre)]);
        image(&contexte, vec![clic(titre, true)]);
        image(&contexte, vec![clic(titre, false)]);
        assert!(image(&contexte, Vec::new()).0);
    }
}
