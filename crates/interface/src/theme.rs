// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-FileCopyrightText: tiborgats (native-theme-egui)
// SPDX-License-Identifier: GPL-2.0-or-later

//! Style de l'interface : police Inter intégrée, couleurs et taille de texte du bureau (KDE Plasma :
//! `kdeglobals` ; Windows : couleur d'accent) lues par la crate `native-theme`. egui ne sait pas utiliser le style natif de Qt.
//! Lecture impossible : rien n'est changé (eframe suit déjà le mode clair ou sombre du système).
//!
//! Adapté de native-theme-egui 0.8.1 (MIT OR Apache-2.0), qui vise egui 0.37 et en reprend la correspondance
//! thème du bureau → `Visuals` et taille de texte, très simplifiée.

use std::sync::Arc;

use eframe::egui::containers::collapsing_header::CollapsingState;
use eframe::egui::style::NumberFormatter;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Label, Layout, Margin, Painter, Pos2, Rect, Response, RichText,
    Role, Sense, Shadow, Shape, Stroke, TextStyle, Theme, Ui, Vec2, Visuals, WidgetInfo, emath,
    pos2, vec2,
};
use native_theme::{Color, ResolvedTheme, Scheme, Theme as ThemeBureau};
use std::f32::consts::FRAC_PI_2;

/// Vert : confort, conditions satisfaisantes.
pub const COULEUR_CONFORT: Color32 = Color32::from_rgb(0x27, 0xae, 0x60);
/// Orange : vigilance, mise en garde.
pub const COULEUR_VIGILANCE: Color32 = Color32::from_rgb(0xf3, 0x9c, 0x12);
/// Rouge : danger, erreur.
pub const COULEUR_DANGER: Color32 = Color32::from_rgb(0xda, 0x44, 0x53);
/// Bleu : ce que l'utilisateur choisit ou déplace, et les icônes d'information.
pub const COULEUR_ACCENT: Color32 = Color32::from_rgb(0x3d, 0xae, 0xe9);

/// Bleu soutenu, lisible sous un texte blanc : actions principales et poignées.
pub const COULEUR_ACTION: Color32 = Color32::from_rgb(0x2f, 0x5b, 0xf0);

/// Espace vertical au-dessus et au-dessous du contenu d'une section.
const ESPACE_SECTION: f32 = 6.0;
/// Côté d'une icône d'alerte.
const COTE_ICONE: f32 = 16.0;
const ESPACEMENT_ELEMENTS: Vec2 = vec2(8.0, 6.0);
const MARGE_BOUTON: Vec2 = vec2(8.0, 4.0);
/// Hauteur d'une ligne de texte, relativement à la taille de la police.
const HAUTEUR_LIGNE_RELATIVE: f32 = 1.25;

/// Applique la police Inter et le style du bureau à l'interface (une seule fois, au démarrage).
pub fn appliquer(contexte: &Context) {
    contexte.set_fonts(definitions_polices());
    appliquer_bureau(contexte);
    appliquer_mesures(contexte);
}

/// Couleurs et taille de texte du bureau, si elles sont lisibles (sinon rien n'est changé). Le bureau donne les
/// couleurs de son thème actuel, clair ou sombre, retenu au départ ; celles de l'autre viennent de son thème standard.
fn appliquer_bureau(contexte: &Context) {
    let Ok(bureau) = ThemeBureau::from_system() else {
        return;
    };
    let actuel = bureau.resolve_current();
    let [clair, sombre] = [Scheme::Light, Scheme::Dark]
        .map(|teinte| bureau.resolve(&actuel.context.clone().with_scheme(teinte)));
    contexte.set_visuals_of(Theme::Light, visuels(&clair, Visuals::light()));
    contexte.set_visuals_of(Theme::Dark, visuels(&sombre, Visuals::dark()));
    contexte.set_theme(if actuel.is_dark() {
        Theme::Dark
    } else {
        Theme::Light
    });
    appliquer_taille_texte(contexte, &actuel);
}

/// Style du texte `Name` du titre d'une section.
fn style_titre_carte() -> TextStyle {
    TextStyle::Name("titre_carte".into())
}

/// Style du texte `Name` d'une grande valeur (vitesse).
fn style_valeur() -> TextStyle {
    TextStyle::Name("valeur".into())
}

/// Style du texte `Name` d'une valeur de taille moyenne (trio de valeurs, verdict du mode Conception).
pub fn style_valeur_moyenne() -> TextStyle {
    TextStyle::Name("valeur_moyenne".into())
}

/// Style du texte `Name` du nom de la route étudiée : taille d'une grande valeur, en gras.
pub fn style_route() -> TextStyle {
    TextStyle::Name("route".into())
}

/// Tailles de texte (relatives à `Body`), espacements et format des nombres ; toujours appliqués,
/// car les styles nommés doivent exister.
fn appliquer_mesures(contexte: &Context) {
    contexte.all_styles_mut(|style| {
        // Sous Windows, caractères calés sur un pixel entier : au quart de pixel, l'usage d'egui, le texte y paraît
        // flou. Sous Linux, l'auteur préfère l'espacement régulier du quart de pixel.
        style.visuals.text_options.subpixel_binning = !cfg!(target_os = "windows");
        let corps = style
            .text_styles
            .get(&TextStyle::Body)
            .map_or(13.0, |f| f.size);
        let proportionnelle = |facteur: f32| FontId::proportional(corps * facteur);
        style
            .text_styles
            .insert(TextStyle::Small, proportionnelle(0.85));
        style
            .text_styles
            .insert(TextStyle::Body, proportionnelle(1.0));
        style
            .text_styles
            .insert(TextStyle::Button, proportionnelle(1.0));
        style.text_styles.insert(
            style_titre_carte(),
            FontId::new(corps * 1.1, famille_grasse()),
        );
        style
            .text_styles
            .insert(TextStyle::Heading, proportionnelle(1.4));
        style
            .text_styles
            .insert(style_valeur(), proportionnelle(2.1));
        style
            .text_styles
            .insert(style_route(), FontId::new(corps * 2.1, famille_grasse()));
        style.text_styles.insert(
            style_valeur_moyenne(),
            FontId::new(corps * 1.5, famille_grasse()),
        );
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(corps));

        style.spacing.item_spacing = ESPACEMENT_ELEMENTS;
        style.spacing.button_padding = MARGE_BOUTON;
        // Hauteur d'un bouton normal : libellés, champs, cases et boutons d'une ligne sont alignés.
        style.spacing.interact_size.y =
            (corps * HAUTEUR_LIGNE_RELATIVE + 2.0 * MARGE_BOUTON.y).ceil();
        style.number_formatter = NumberFormatter::new(|valeur, decimales| {
            en_francais(emath::format_with_decimals_in_range(valeur, decimales))
        });
    });
}

/// Virgule décimale et signe moins « − » (U+2212).
fn en_francais(texte: String) -> String {
    texte.replace('.', ",").replace('-', "−")
}

/// Nombre à `decimales` décimales, à la française : « −4,0 ». Un zéro arrondi n'a pas de signe.
pub fn nombre(valeur: f64, decimales: usize) -> String {
    let texte = format!("{valeur:.decimales$}");
    let est_nul = !texte.chars().any(|c| ('1'..='9').contains(&c));
    en_francais(if est_nul {
        texte.trim_start_matches('-').to_owned()
    } else {
        texte
    })
}

/// Comme [`nombre`], avec « + » devant une valeur positive : « +4,0 ».
pub fn nombre_signe(valeur: f64, decimales: usize) -> String {
    let texte = nombre(valeur, decimales);
    if valeur > 0.0 && texte.chars().any(|c| ('1'..='9').contains(&c)) {
        format!("+{texte}")
    } else {
        texte
    }
}

fn couleur(c: Color) -> Color32 {
    let [r, g, b, a] = c.to_srgb8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Couleur du bureau si elle est renseignée, sinon `defaut`.
fn ou(c: Option<Color>, defaut: Color32) -> Color32 {
    c.map_or(defaut, couleur)
}

/// Visuels de `base` (thème clair ou sombre d'egui) recolorés avec les couleurs du bureau.
fn visuels(bureau: &ResolvedTheme, mut visuels: Visuals) -> Visuals {
    let roles = &bureau.colors;
    let fond = ou(roles.window.background, visuels.panel_fill);
    let texte = ou(roles.window.foreground, visuels.text_color());
    let accent = couleur(roles.accent.fill);

    visuels.panel_fill = fond;
    visuels.window_fill = fond;
    visuels.extreme_bg_color = ou(roles.view.background, visuels.extreme_bg_color);
    // Lignes alternées : le fond de la vue décalé vers le texte (le bureau n'en donne pas de façon générale).
    visuels.faint_bg_color = fond.lerp_to_gamma(texte, 0.06);
    // Champs de saisie : fond distinct de celui du panneau.
    visuels.text_edit_bg_color = Some(fond.lerp_to_gamma(texte, 0.10));
    visuels.hyperlink_color = couleur(roles.link);
    visuels.selection.bg_fill = couleur(roles.selection.background);
    // Texte d'un bouton sélectionné : noir ou blanc, selon ce qui se lit le mieux sur la couleur de sélection.
    let fond_selection = couleur(roles.selection.background);
    visuels.selection.stroke = Stroke::new(1.0, couleur_lisible_sur(fond_selection));
    visuels.widgets.noninteractive.fg_stroke.color = texte;
    visuels.widgets.noninteractive.corner_radius = CornerRadius::same(6);
    visuels.window_corner_radius = CornerRadius::same(8);
    visuels.menu_corner_radius = CornerRadius::same(8);
    visuels.window_shadow = Shadow {
        offset: [2, 3],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(if bureau.is_dark() { 96 } else { 48 }),
    };
    visuels.popup_shadow = visuels.window_shadow;

    // Boutons : fond du bureau un peu relevé vers le texte, plus encore au survol et au clic, contour d'accent.
    let bouton = fond.lerp_to_gamma(texte, 0.18);
    let etats = [
        (&mut visuels.widgets.inactive, 0.0, false),
        (&mut visuels.widgets.hovered, 0.1, true),
        (&mut visuels.widgets.active, 0.2, true),
    ];
    for (etat, relief, contour) in etats {
        let fond_bouton = bouton.lerp_to_gamma(texte, relief);
        etat.weak_bg_fill = fond_bouton;
        etat.bg_fill = fond_bouton;
        etat.fg_stroke.color = texte;
        etat.corner_radius = CornerRadius::same(6);
        if contour {
            etat.bg_stroke = Stroke::new(1.0, accent);
        }
    }
    visuels
}

/// Luminance relative d'une couleur sRGB (WCAG 2.x).
pub fn luminance(c: Color32) -> f32 {
    let lineaire = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lineaire(c.r()) + 0.7152 * lineaire(c.g()) + 0.0722 * lineaire(c.b())
}

/// Noir ou blanc, au meilleur contraste (WCAG 2.x) sur `fond`.
fn couleur_lisible_sur(fond: Color32) -> Color32 {
    let contraste_noir = (luminance(fond) + 0.05) / 0.05;
    let contraste_blanc = 1.05 / (luminance(fond) + 0.05);
    if contraste_noir >= contraste_blanc {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// Bouton carré, de la hauteur d'un bouton normal (par exemple « ✕ »).
pub fn bouton_carre<'a>(ui: &Ui, texte: &'a str) -> Button<'a> {
    Button::new(texte).min_size(Vec2::splat(ui.spacing().interact_size.y))
}

/// Couleur de texte lisible sur le fond actuel : `couleur` telle quelle en thème sombre, assombrie en
/// thème clair (un jaune ou un orange pâle y serait illisible).
pub fn texte_colore(ui: &Ui, couleur: Color32) -> Color32 {
    texte_colore_selon(ui.visuals().dark_mode, couleur)
}

/// Bleu de [`COULEUR_ACTION`] pour un texte : éclairci en thème sombre, où il serait peu lisible.
pub fn bleu_texte(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        COULEUR_ACTION.lerp_to_gamma(Color32::WHITE, 0.4)
    } else {
        COULEUR_ACTION
    }
}

/// Comme [`texte_colore`], quand le thème est connu d'avance.
pub fn texte_colore_selon(sombre: bool, couleur: Color32) -> Color32 {
    if sombre {
        couleur
    } else {
        couleur.lerp_to_gamma(Color32::BLACK, 0.4)
    }
}

/// Section sans cadre, séparée de la suivante par un filet fin.
pub fn section<R>(ui: &mut Ui, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(ESPACE_SECTION);
    let resultat = contenu(ui);
    ui.add_space(ESPACE_SECTION);
    filet(ui);
    resultat
}

/// Encadré plus clair que le panneau (plus sombre en thème clair), à toute la largeur : l'information à
/// lire en premier.
pub fn encadre<R>(ui: &mut Ui, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    let visuels = ui.visuals();
    let fond = visuels.panel_fill.lerp_to_gamma(visuels.text_color(), 0.11);
    Frame::NONE
        .fill(fond)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contenu(ui)
        })
        .inner
}

/// Choix du thème, clair (« Jour ») ou sombre (« Nuit »), jusqu'à la fermeture du programme.
pub fn choix_jour_nuit(ui: &mut Ui) {
    let actuel = ui.ctx().theme();
    ui.horizontal(|ui| {
        ui.label("Thème");
        for (theme, libelle) in [(Theme::Light, "Jour"), (Theme::Dark, "Nuit")] {
            if ui.selectable_label(actuel == theme, libelle).clicked() {
                ui.ctx().set_theme(theme);
            }
        }
    });
}

/// Trois barres d'un menu « hamburger », au centre de `rect`.
pub fn icone_menu(ui: &Ui, rect: Rect) {
    let trait_ = Stroke::new(1.8, ui.visuals().text_color());
    for y in [-5.0, 0.0, 5.0] {
        let centre = rect.center();
        ui.painter()
            .hline(centre.x - 7.5..=centre.x + 7.5, centre.y + y, trait_);
    }
}

/// Filet fin sur toute la largeur disponible.
fn filet(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let couleur = ui.visuals().widgets.noninteractive.bg_stroke.color;
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, couleur));
}

/// Choix exclusif entre plusieurs boutons de même largeur ; chaque option porte sa valeur, son libellé
/// et son infobulle.
pub fn selecteur_segmente<T: PartialEq + Copy>(
    ui: &mut Ui,
    valeur: &mut T,
    options: &[(T, &str, &str)],
) {
    Frame::NONE
        .fill(ui.visuals().extreme_bg_color)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.columns(options.len(), |colonnes| {
                for (colonne, (choix, libelle, explication)) in colonnes.iter_mut().zip(options) {
                    let taille = vec2(colonne.available_width(), colonne.spacing().interact_size.y);
                    let bouton = Button::selectable(*valeur == *choix, *libelle);
                    if colonne
                        .add_sized(taille, bouton)
                        .on_hover_text(*explication)
                        .clicked()
                    {
                        *valeur = *choix;
                    }
                }
            });
        });
}

/// Ligne repliable : chevron, titre, et résumé atténué à droite, visible replié comme déplié.
pub fn ligne_repliable(
    ui: &mut Ui,
    id_salt: &str,
    titre: &str,
    resume: &str,
    contenu: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id(id_salt);
    let mut etat = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (rect, reponse) = ui.allocate_exact_size(taille, Sense::click());
    if reponse.clicked() {
        etat.toggle(ui);
    }
    // Nom lu par les lecteurs d'écran : le titre est peint, donc invisible pour eux.
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, etat.is_open(), titre));
    dessiner_entete_repliable(ui, rect, reponse, etat.openness(ui.ctx()), titre, resume);
    etat.show_body_unindented(ui, |ui| {
        Frame::NONE
            .inner_margin(Margin {
                left: 18,
                right: 0,
                top: 2,
                bottom: 6,
            })
            .show(ui, contenu);
    });
    filet(ui);
}

fn dessiner_entete_repliable(
    ui: &Ui,
    rect: Rect,
    reponse: Response,
    ouverture: f32,
    titre: &str,
    resume: &str,
) {
    let couleur = ui.style().interact(&reponse).fg_stroke.color;
    let police = TextStyle::Body.resolve(ui.style());
    let peintre = ui.painter();
    dessiner_chevron(
        peintre,
        pos2(rect.left() + 6.0, rect.center().y),
        ouverture,
        couleur,
    );
    let rect_titre = peintre.text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        titre,
        police.clone(),
        couleur,
    );
    let largeur_resume = (rect.right() - rect_titre.right() - 12.0).max(0.0);
    let mut texte = LayoutJob::simple(
        resume.to_owned(),
        police,
        ui.visuals().weak_text_color(),
        largeur_resume,
    );
    texte.wrap.max_rows = 1;
    texte.wrap.break_anywhere = true;
    let galley = peintre.layout_job(texte);
    let coin = pos2(
        rect.right() - galley.size().x,
        rect.center().y - galley.size().y / 2.0,
    );
    let tronque = galley.elided;
    peintre.galley(coin, galley, couleur);
    let reponse = reponse.on_hover_cursor(CursorIcon::PointingHand);
    if tronque {
        reponse.on_hover_text(resume);
    }
}

/// Chevron « > » tourné d'un quart de tour vers le bas quand `ouverture` vaut 1.
fn dessiner_chevron(peintre: &Painter, centre: Pos2, ouverture: f32, couleur: Color32) {
    let (sin, cos) = (ouverture * FRAC_PI_2).sin_cos();
    let points = [(-2.5, -4.0), (2.5, 0.0), (-2.5, 4.0)]
        .map(|(x, y): (f32, f32)| centre + vec2(x * cos - y * sin, x * sin + y * cos));
    peintre.add(Shape::line(points.to_vec(), Stroke::new(1.6, couleur)));
}

/// Gravité d'une remarque de la liste « À vérifier » ; les plus graves se classent en premier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gravite {
    Grave,
    Attention,
    Information,
}

/// Ligne d'alerte : icône dessinée selon la gravité, phrase courte, texte complet au survol.
pub fn ligne_alerte(ui: &mut Ui, gravite: Gravite, texte: &str, detail: &str) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(COTE_ICONE), Sense::hover());
        dessiner_icone_alerte(ui.painter(), rect, gravite, ui.visuals().panel_fill);
        let reponse = ui.add(Label::new(texte).wrap());
        if !detail.is_empty() {
            reponse.on_hover_text(detail);
        }
    });
}

/// Grand triangle orange « ! », de côté `cote`.
pub fn icone_attention(ui: &mut Ui, cote: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(cote), Sense::hover());
    let fond = ui.visuals().window_fill;
    dessiner_icone_alerte(ui.painter(), rect, Gravite::Attention, fond);
}

/// Triangle orange (attention), triangle rouge (grave) ou rond bleu (information) ; `fond` est la
/// couleur du point d'exclamation ou du « i » tracé dedans.
fn dessiner_icone_alerte(peintre: &Painter, rect: Rect, gravite: Gravite, fond: Color32) {
    let centre = rect.center();
    // Cotes données pour une icône de `COTE_ICONE`.
    let echelle = rect.width() / COTE_ICONE;
    // Barre puis point, à hauteurs relatives au centre : « ! » dans un triangle, « i » dans un rond.
    let ((haut_barre, bas_barre), (haut_point, bas_point)) = match gravite {
        Gravite::Information => {
            peintre.circle_filled(centre, (COTE_ICONE / 2.0 - 0.5) * echelle, COULEUR_ACCENT);
            ((-1.0, 4.2), (-4.2, -2.4))
        }
        Gravite::Attention | Gravite::Grave => {
            let couleur = if gravite == Gravite::Grave {
                COULEUR_DANGER
            } else {
                COULEUR_VIGILANCE
            };
            let triangle = vec![
                pos2(centre.x, rect.top() + echelle),
                pos2(rect.right() - 0.5 * echelle, rect.bottom() - 1.5 * echelle),
                pos2(rect.left() + 0.5 * echelle, rect.bottom() - 1.5 * echelle),
            ];
            peintre.add(Shape::convex_polygon(triangle, couleur, Stroke::NONE));
            ((-2.5, 2.0), (3.4, 5.0))
        }
    };
    for (haut, bas) in [(haut_barre, bas_barre), (haut_point, bas_point)] {
        let trait_ = Rect::from_min_max(
            pos2(centre.x - 0.8 * echelle, centre.y + haut * echelle),
            pos2(centre.x + 0.8 * echelle, centre.y + bas * echelle),
        );
        peintre.rect_filled(trait_, 0.0, fond);
    }
}

/// Une valeur du trio : petit libellé atténué, grande valeur, unité atténuée.
pub struct Valeur<'a> {
    pub libelle: &'a str,
    pub valeur: String,
    pub unite: &'a str,
    /// Couleur de la valeur ; la couleur du texte si `None`.
    pub couleur: Option<Color32>,
}

/// Valeurs côte à côte, en colonnes de même largeur.
pub fn trio_valeurs(ui: &mut Ui, valeurs: &[Valeur]) {
    ui.columns(valeurs.len(), |colonnes| {
        for (colonne, v) in colonnes.iter_mut().zip(valeurs) {
            colonne.add(Label::new(RichText::new(v.libelle).small().weak()).wrap());
            colonne.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let mut valeur = RichText::new(&v.valeur).text_style(style_valeur_moyenne());
                if let Some(couleur) = v.couleur {
                    valeur = valeur.color(texte_colore(ui, couleur));
                }
                ui.label(valeur);
                if !v.unite.is_empty() {
                    ui.label(RichText::new(v.unite).small().weak());
                }
            });
        }
    });
}

/// Bouton bleu sur toute la largeur : l'action qui ferme une fenêtre bloquante.
pub fn bouton_principal(ui: &mut Ui, texte: &str) -> Response {
    let bouton = Button::new(titre_carte(texte).color(Color32::WHITE))
        .fill(COULEUR_ACTION)
        .corner_radius(CornerRadius::same(8));
    ui.add_sized(vec2(ui.available_width(), 38.0), bouton)
}

/// Titre d'une section.
pub fn titre_carte(texte: &str) -> RichText {
    RichText::new(texte)
        .text_style(style_titre_carte())
        .strong()
}

/// Libellé atténué à gauche, valeur alignée à droite ; la valeur passe à la ligne si elle ne tient pas.
pub fn ligne_info(ui: &mut Ui, libelle: &str, valeur: &str) {
    let police = TextStyle::Body.resolve(ui.style());
    let largeur_de = |texte: &str| {
        ui.painter()
            .layout_no_wrap(texte.to_owned(), police.clone(), Color32::PLACEHOLDER)
            .size()
            .x
    };
    let tient = largeur_de(libelle) + largeur_de(valeur) + ui.spacing().item_spacing.x
        <= ui.available_width();
    if tient {
        ui.scope(|ui| {
            // Ligne de texte seul : pas besoin de la hauteur d'un bouton.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(libelle).weak());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(valeur);
                });
            });
        });
    } else {
        ui.label(RichText::new(libelle).weak());
        ui.with_layout(Layout::top_down(Align::RIGHT), |ui| {
            ui.add(Label::new(valeur).wrap());
        });
    }
}

/// Texte d'état atténué d'une barre d'outils, jamais coupé.
pub fn statut(ui: &mut Ui, texte: &str) {
    ui.add(Label::new(RichText::new(texte).weak()).extend());
}

/// Remarque discrète (petit texte atténué, avec retour à la ligne).
pub fn note(ui: &mut Ui, texte: &str) {
    ui.add(Label::new(RichText::new(texte).small().weak()).wrap());
}

/// Mise en garde ou erreur (petit texte coloré, avec retour à la ligne).
pub fn alerte(ui: &mut Ui, couleur: Color32, texte: &str) {
    ui.add(Label::new(RichText::new(texte).small().color(couleur)).wrap());
}

/// Pilule colorée pour afficher un statut ou une classe de virage.
pub fn badge(ui: &mut Ui, texte: &str, couleur: Color32) {
    let fond = Color32::from_rgba_unmultiplied(couleur.r(), couleur.g(), couleur.b(), 35);
    let bordure = Color32::from_rgba_unmultiplied(couleur.r(), couleur.g(), couleur.b(), 140);
    Frame::NONE
        .fill(fond)
        .stroke(Stroke::new(1.0, bordure))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.colored_label(
                texte_colore(ui, couleur),
                RichText::new(texte).small().strong(),
            );
        });
}

/// Famille de la police Inter en gras (egui ne sait pas graisser une police).
pub fn famille_grasse() -> FontFamily {
    FontFamily::Name("gras".into())
}

/// Famille de la police Inter en italique.
pub fn famille_italique() -> FontFamily {
    FontFamily::Name("italique".into())
}

/// Famille de la police Inter la plus grasse (« Black »), pour le cartouche de la route.
pub fn famille_tres_grasse() -> FontFamily {
    FontFamily::Name("tres_gras".into())
}

/// Famille des petits numéros de route de la carte : Inter en gras, chaque caractère calé sur un pixel entier. Les
/// caractères placés au quart de pixel, l'usage d'egui, sont flous à cette taille.
pub fn famille_cartouche() -> FontFamily {
    FontFamily::Name("cartouche".into())
}

/// Police Inter normale, intégrée au programme (interface, PNG et PDF).
pub const INTER_NORMAL: &[u8] = include_bytes!("../../../assets/polices/Inter-Regular.ttf");
/// Police Inter grasse, intégrée au programme (interface, PNG et PDF).
pub const INTER_GRAS: &[u8] = include_bytes!("../../../assets/polices/Inter-Bold.ttf");
/// Police Inter italique, intégrée au programme.
pub const INTER_ITALIQUE: &[u8] = include_bytes!("../../../assets/polices/Inter-Italic.ttf");

/// Police Inter, intégrée au programme pour être identique sous Linux et Windows. Les polices
/// d'egui restent derrière, pour les glyphes manquants.
fn definitions_polices() -> FontDefinitions {
    let mut polices = FontDefinitions::default();
    let secours = polices
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let inter: [(&str, &[u8], FontFamily); 5] = [
        ("Inter", INTER_NORMAL, FontFamily::Proportional),
        ("Inter gras", INTER_GRAS, famille_grasse()),
        ("Inter italique", INTER_ITALIQUE, famille_italique()),
        ("Inter cartouche", INTER_GRAS, famille_cartouche()),
        (
            "Inter très gras",
            include_bytes!("../../../assets/polices/Inter-Black.ttf"),
            famille_tres_grasse(),
        ),
    ];
    for (nom, octets, famille) in inter {
        let mut police = FontData::from_static(octets);
        if famille == famille_cartouche() {
            police.tweak.subpixel_binning = Some(false);
        }
        polices.font_data.insert(nom.to_owned(), Arc::new(police));
        let mut ordre = vec![nom.to_owned()];
        ordre.extend(secours.iter().cloned());
        // Police à chasse fixe d'egui : la seule livrée avec « ⇄ ».
        ordre.push("Hack".to_owned());
        polices.families.insert(famille, ordre);
    }
    polices
}

/// Taille de `Body` réglée sur celle du bureau.
fn appliquer_taille_texte(contexte: &Context, bureau: &ResolvedTheme) {
    // `size_px` est déjà en pixels logiques (points × 96/72) ; `appliquer_mesures` en déduit les autres tailles.
    let taille = bureau.typography.body.size_px;
    if taille.is_finite() && taille > 0.0 {
        contexte.all_styles_mut(|style| {
            if let Some(police) = style.text_styles.get_mut(&TextStyle::Body) {
                police.size = taille;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convertit_une_couleur_du_bureau() {
        assert_eq!(
            couleur(Color::from_srgb8(49, 91, 239, 255)),
            Color32::from_rgb(49, 91, 239)
        );
        assert_eq!(ou(None, Color32::RED), Color32::RED);
    }

    #[test]
    fn la_ligne_repliable_a_un_nom_pour_les_lecteurs_d_ecran() {
        let contexte = Context::default();
        contexte.enable_accesskit();
        let mut sortie = contexte.run_ui(eframe::egui::RawInput::default(), |ui| {
            ligne_repliable(ui, "essai", "Titre", "12", |_| {});
        });
        sortie.textures_delta.clear();
        let arbre = sortie.platform_output.accesskit_update.take();
        let nommee = arbre.is_some_and(|arbre| {
            let mut noeuds = arbre.nodes.iter();
            noeuds.any(|(_, noeud)| noeud.label() == Some("Titre"))
        });
        assert!(nommee);
    }

    #[test]
    fn recolore_les_visuels_avec_le_theme() {
        let bureau = ThemeBureau::preset(native_theme::Preset::KdeBreeze)
            .resolve(&native_theme::ThemeContext::dark());
        let v = visuels(&bureau, Visuals::dark());
        assert_eq!(
            v.panel_fill,
            ou(bureau.colors.window.background, Color32::PLACEHOLDER)
        );
        assert_eq!(
            v.selection.bg_fill,
            couleur(bureau.colors.selection.background)
        );
        assert_eq!(v.hyperlink_color, couleur(bureau.colors.link));
        assert_ne!(v.panel_fill, Visuals::dark().panel_fill);
    }

    #[test]
    fn themes_jour_et_nuit_distincts() {
        let contexte = Context::default();
        appliquer(&contexte);
        let clair = contexte.style_of(Theme::Light).visuals.clone();
        let sombre = contexte.style_of(Theme::Dark).visuals.clone();
        assert!(!clair.dark_mode && sombre.dark_mode);
        assert!(luminance(clair.panel_fill) > luminance(clair.text_color()));
        assert!(luminance(sombre.panel_fill) < luminance(sombre.text_color()));
    }

    #[test]
    fn texte_noir_ou_blanc_selon_le_fond() {
        assert_eq!(
            couleur_lisible_sur(Color32::from_rgb(0x3d, 0xae, 0xe9)),
            Color32::BLACK
        );
        assert_eq!(
            couleur_lisible_sur(Color32::from_rgb(0x31, 0x5b, 0xef)),
            Color32::WHITE
        );
        assert_eq!(couleur_lisible_sur(Color32::WHITE), Color32::BLACK);
        assert_eq!(couleur_lisible_sur(Color32::BLACK), Color32::WHITE);
    }

    #[test]
    fn nombres_a_la_francaise() {
        assert_eq!(nombre(19.04, 1), "19,0");
        assert_eq!(nombre(-4.0, 1), "−4,0");
        assert_eq!(nombre(3.84, 2), "3,84");
        assert_eq!(nombre(1234.6, 0), "1235");
    }

    #[test]
    fn zero_arrondi_sans_signe() {
        assert_eq!(nombre(-0.04, 1), "0,0");
        assert_eq!(nombre(-0.0, 1), "0,0");
        assert_eq!(nombre_signe(-0.04, 1), "0,0");
        assert_eq!(nombre_signe(0.04, 1), "0,0");
    }

    #[test]
    fn nombres_signes() {
        assert_eq!(nombre_signe(4.0, 1), "+4,0");
        assert_eq!(nombre_signe(-4.0, 1), "−4,0");
    }

    #[test]
    fn inter_passe_avant_les_polices_d_egui() {
        let polices = definitions_polices();
        for (famille, attendue) in [
            (FontFamily::Proportional, "Inter"),
            (famille_grasse(), "Inter gras"),
            (famille_tres_grasse(), "Inter très gras"),
        ] {
            let ordre = &polices.families[&famille];
            assert_eq!(ordre[0], attendue);
            assert!(ordre.len() > 1, "polices de secours conservées");
        }
    }
}
