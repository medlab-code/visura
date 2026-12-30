// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barres d'onglets de la boîte d'informations : les onglets de lecture en haut, les outils en bas avec leur icône.
//! L'onglet choisi est en relief : il a le fond du contenu, qu'il prolonge dans la barre plus foncée. Quand les noms ne tiennent pas dans la largeur, il ne reste que les icônes, sauf pour
//! l'onglet choisi si la place le permet. Dessin et clics seulement : l'état est dans `boite_infos`.

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use eframe::egui::{
    Color32, CornerRadius, CursorIcon, FontId, Galley, Id, Pos2, Rect, Role, Sense, Shape, Stroke,
    TextStyle, Ui, Visuals, WidgetInfo, pos2, vec2,
};
use interface::theme;

use crate::boite::boite_infos::Onglet;
use crate::boite::fiche::filet;
use crate::icones::{self, Icone};

pub const HAUTEUR_HAUT: f32 = 40.0;
pub const HAUTEUR_BAS: f32 = 38.0;
/// Marge de la barre à ses deux bouts.
const MARGE_BARRE: f32 = 6.0;
/// Marge de chaque côté du contenu d'un onglet.
const MARGE_ONGLET: f32 = 8.0;
const ECART: f32 = 7.0;
/// Largeur du bouton qui replie la boîte.
const LARGEUR_REPLIER: f32 = 34.0;
/// Espace entre l'onglet choisi et le bord extérieur de la barre.
const JEU_ONGLET: f32 = 5.0;
const RAYON_ONGLET: u8 = 8;
/// Rayon de l'évasement par lequel l'onglet choisi rejoint le contenu ; au plus `MARGE_BARRE`, pour rester dans la barre.
const EVASEMENT: f32 = 6.0;
/// Segments par quart de cercle du contour de l'onglet choisi.
const PAS_PAR_ARC: usize = 8;
const DIAMETRE_VOYANT: f32 = 8.0;
/// Marge du nombre dans sa pastille, de chaque côté.
const MARGE_NOMBRE: f32 = 7.0;

/// Ce que les onglets signalent.
#[derive(Default)]
pub struct Signaux<'a> {
    pub mesures: usize,
    pub favoris: usize,
    pub objets_sig: usize,
    /// Un service ne répond pas.
    pub alerte_services: bool,
    /// Le mode simulation est actif.
    pub simulation_active: bool,
    /// Résumé des filtres actifs, s'il y en a.
    pub filtres: Option<&'a str>,
}

impl Signaux<'_> {
    /// Nombre affiché dans la pastille de l'onglet ; `None` s'il est nul ou sans objet.
    fn nombre(&self, onglet: Onglet) -> Option<usize> {
        let nombre = match onglet {
            Onglet::Mesures => self.mesures,
            Onglet::Favoris => self.favoris,
            Onglet::Sig => self.objets_sig,
            _ => 0,
        };
        (nombre > 0).then_some(nombre)
    }

    /// Couleur du voyant de l'onglet et son explication.
    fn voyant(&self, onglet: Onglet) -> Option<(Color32, &str)> {
        match onglet {
            Onglet::Application if self.alerte_services => {
                Some((theme::COULEUR_DANGER, "Un service ne répond pas"))
            }
            Onglet::Simulation if self.simulation_active => {
                Some((theme::COULEUR_ACCENT, "Mode simulation actif"))
            }
            Onglet::Filtres => self.filtres.map(|resume| (theme::COULEUR_ACCENT, resume)),
            _ => None,
        }
    }
}

/// État de la boîte pour le bouton qui la replie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repli {
    Depliee,
    Repliee,
    /// La boîte est seule dans la colonne : la replier ne laisserait que du vide.
    Impossible,
}

/// Ce que l'utilisateur vient de cliquer dans une barre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clic {
    Onglet(Onglet),
    /// Replier ou déplier la boîte.
    Replier,
}

/// Place de la barre dans la boîte.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Haut,
    Bas,
}

/// Ce qu'un onglet montre, mis en page.
struct Case {
    onglet: Onglet,
    icone: bool,
    nom: Option<Arc<Galley>>,
    nombre: Option<Arc<Galley>>,
    voyant: Option<Color32>,
}

impl Case {
    /// Largeurs des éléments présents, de gauche à droite.
    fn largeurs(&self) -> impl Iterator<Item = f32> {
        [
            self.icone.then_some(icones::COTE),
            self.nom.as_ref().map(|nom| nom.size().x),
            self.nombre.as_ref().map(largeur_pastille),
            self.voyant.map(|_| DIAMETRE_VOYANT),
        ]
        .into_iter()
        .flatten()
    }

    fn largeur_du_contenu(&self) -> f32 {
        let (somme, nombre) = self
            .largeurs()
            .fold((0.0, 0), |(somme, nombre), l| (somme + l, nombre + 1));
        somme + ECART * (nombre - 1) as f32
    }

    fn largeur(&self) -> f32 {
        self.largeur_du_contenu() + 2.0 * MARGE_ONGLET
    }
}

fn largeur_pastille(nombre: &Arc<Galley>) -> f32 {
    nombre.size().x + 2.0 * MARGE_NOMBRE
}

/// Barre du haut : onglets de lecture et bouton qui replie ou déplie la boîte.
pub fn barre_du_haut(
    ui: &mut Ui,
    choisi: Option<Onglet>,
    signaux: &Signaux,
    repli: Repli,
) -> Option<Clic> {
    let (barre, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HAUTEUR_HAUT), Sense::hover());
    dessiner_le_fond(ui, barre);
    dessiner_le_filet(ui, barre, Place::Haut);
    let interieur = barre.shrink2(vec2(MARGE_BARRE, 0.0));
    let (onglets, replier) = interieur.split_left_right_at_x(interieur.right() - LARGEUR_REPLIER);
    let clic = onglets_dans(ui, onglets, Place::Haut, choisi, signaux);
    bouton_replier(ui, replier, repli)
        .then_some(Clic::Replier)
        .or(clic.map(Clic::Onglet))
}

/// Barre du bas : outils, avec leur icône. `largeur` est celle de la boîte : un contenu qui déborde élargit `ui`.
pub fn barre_du_bas(
    ui: &mut Ui,
    largeur: f32,
    choisi: Option<Onglet>,
    signaux: &Signaux,
) -> Option<Clic> {
    let (barre, _) = ui.allocate_exact_size(vec2(largeur, HAUTEUR_BAS), Sense::hover());
    dessiner_le_fond(ui, barre);
    // Boîte repliée : le filet de la barre du haut, juste au-dessus, suffit.
    if choisi.is_some() {
        dessiner_le_filet(ui, barre, Place::Bas);
    }
    let interieur = barre.shrink2(vec2(MARGE_BARRE, 0.0));
    onglets_dans(ui, interieur, Place::Bas, choisi, signaux).map(Clic::Onglet)
}

fn bouton_replier(ui: &Ui, zone: Rect, repli: Repli) -> bool {
    let (icone, infobulle) = match repli {
        Repli::Repliee => (Icone::Deplier, "Déplier la boîte"),
        Repli::Depliee => (Icone::Replier, "Replier la boîte"),
        Repli::Impossible => {
            let raison = "Seule dans la colonne, la boîte reste ouverte";
            ui.interact(zone, Id::unique("replier_boite"), Sense::hover())
                .on_hover_text(raison);
            let couleur = couleur_du_texte(ui, false).gamma_multiply(0.4);
            Icone::Replier.dessiner(ui, zone, couleur);
            return false;
        }
    };
    let reponse = ui
        .interact(zone, Id::unique("replier_boite"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    reponse.widget_info(|| WidgetInfo::labeled(Role::Button, true, infobulle));
    icone.dessiner(ui, zone, couleur_du_texte(ui, reponse.hovered()));
    reponse.on_hover_text(infobulle).clicked()
}

/// Dessine les onglets de la barre, répartis sur toute la largeur de `zone` ; rend celui qui vient d'être cliqué.
fn onglets_dans(
    ui: &Ui,
    zone: Rect,
    place: Place,
    choisi: Option<Onglet>,
    signaux: &Signaux,
) -> Option<Onglet> {
    let cases = cases_qui_tiennent(ui, zone.width(), place, choisi, signaux);
    let reste = zone.width() - cases.iter().map(Case::largeur).sum::<f32>();
    let supplement = reste.max(0.0) / cases.len() as f32;
    let mut gauche = zone.left();
    let rects: Vec<Rect> = cases
        .iter()
        .map(|case| {
            let largeur = case.largeur() + supplement;
            let coin = pos2(gauche, zone.top());
            gauche += largeur;
            Rect::from_min_size(coin, vec2(largeur, zone.height()))
        })
        .collect();
    // Le relief d'abord : son évasement empiète sur les onglets voisins.
    for (case, &rect) in cases.iter().zip(&rects) {
        if choisi == Some(case.onglet) {
            dessiner_le_relief(ui, rect, place);
        }
    }
    let mut clique = None;
    for (case, &rect) in cases.iter().zip(&rects) {
        if onglet(ui, rect, case, choisi == Some(case.onglet), signaux) {
            clique = Some(case.onglet);
        }
    }
    clique
}

/// Onglets avec leur nom s'ils tiennent tous dans `largeur` ; sinon le nom du seul onglet choisi ; sinon les icônes.
fn cases_qui_tiennent(
    ui: &Ui,
    largeur: f32,
    place: Place,
    choisi: Option<Onglet>,
    signaux: &Signaux,
) -> Vec<Case> {
    let onglets: &[Onglet] = match place {
        Place::Haut => &Onglet::HAUT,
        Place::Bas => &Onglet::BAS,
    };
    let style = match place {
        Place::Haut => TextStyle::Body,
        Place::Bas => TextStyle::Small,
    };
    let police = style.resolve(ui.style());
    let composer = |nomme: &dyn Fn(Onglet) -> bool, icones: bool| -> Vec<Case> {
        onglets
            .iter()
            .map(|&onglet| case(ui, onglet, nomme(onglet), icones, &police, signaux))
            .collect()
    };
    let tient = |cases: &Vec<Case>| cases.iter().map(Case::largeur).sum::<f32>() <= largeur;
    let avec_noms = composer(&|_| true, place == Place::Bas);
    if tient(&avec_noms) {
        return avec_noms;
    }
    let nom_du_choisi = composer(&|onglet| choisi == Some(onglet), true);
    if tient(&nom_du_choisi) {
        return nom_du_choisi;
    }
    composer(&|_| false, true)
}

fn case(
    ui: &Ui,
    onglet: Onglet,
    nomme: bool,
    icone: bool,
    police: &FontId,
    signaux: &Signaux,
) -> Case {
    let mettre_en_page = |texte: String, police: FontId| {
        ui.painter()
            .layout_no_wrap(texte, police, Color32::PLACEHOLDER)
    };
    Case {
        onglet,
        icone,
        nom: nomme.then(|| mettre_en_page(onglet.nom().to_owned(), police.clone())),
        nombre: signaux
            .nombre(onglet)
            .map(|n| mettre_en_page(n.to_string(), TextStyle::Small.resolve(ui.style()))),
        voyant: signaux.voyant(onglet).map(|(couleur, _)| couleur),
    }
}

/// Un onglet, dessiné et sensible dans `rect` ; vrai s'il vient d'être cliqué.
fn onglet(ui: &Ui, rect: Rect, case: &Case, choisi: bool, signaux: &Signaux) -> bool {
    let nom = case.onglet.nom();
    let reponse = ui
        .interact(rect, Id::unique(("onglet", nom)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    reponse.widget_info(|| WidgetInfo::selected(Role::Tab, true, choisi, nom));
    let vif = choisi || reponse.hovered() || reponse.has_focus();
    dessiner_le_contenu(ui, rect, case, choisi, vif);
    let clique = reponse.clicked();
    let explication = signaux.voyant(case.onglet).map(|(_, texte)| texte);
    if case.nom.is_none() || explication.is_some() || case.onglet == Onglet::Dessus {
        reponse.on_hover_ui(|ui| {
            ui.label(case.onglet.nom_complet());
            if let Some(explication) = explication {
                ui.label(explication);
            }
        });
    }
    clique
}

/// Texte normal si l'élément est choisi ou survolé, atténué sinon.
fn couleur_du_texte(ui: &Ui, vif: bool) -> Color32 {
    if vif {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    }
}

/// Icône, nom, nombre et voyant, centrés ensemble dans `rect`.
fn dessiner_le_contenu(ui: &Ui, rect: Rect, case: &Case, choisi: bool, vif: bool) {
    let couleur = couleur_du_texte(ui, vif);
    let mut x = rect.center().x - case.largeur_du_contenu() / 2.0;
    let mut placer = |taille: eframe::egui::Vec2| {
        let zone = Rect::from_min_size(pos2(x, rect.center().y - taille.y / 2.0), taille);
        x += taille.x + ECART;
        zone
    };
    if case.icone {
        let teinte = if choisi {
            theme::bleu_texte(ui)
        } else {
            couleur
        };
        let zone = placer(vec2(icones::COTE, icones::COTE));
        case.onglet.icone().dessiner(ui, zone, teinte);
    }
    if let Some(nom) = &case.nom {
        let coin = placer(nom.size()).min;
        ui.painter().galley(coin, nom.clone(), couleur);
    }
    if let Some(nombre) = &case.nombre {
        let zone = placer(vec2(largeur_pastille(nombre), nombre.size().y + 2.0));
        dessiner_la_pastille(ui, zone, nombre, choisi);
    }
    if let Some(voyant) = case.voyant {
        let zone = placer(vec2(DIAMETRE_VOYANT, DIAMETRE_VOYANT));
        ui.painter()
            .circle_filled(zone.center(), DIAMETRE_VOYANT / 2.0, voyant);
    }
}

/// Nombre dans une pastille, bleue pour l'onglet choisi.
fn dessiner_la_pastille(ui: &Ui, zone: Rect, nombre: &Arc<Galley>, choisi: bool) {
    let visuels = ui.visuals();
    let (fond, texte) = if choisi {
        (theme::COULEUR_ACTION, Color32::WHITE)
    } else {
        let fond = fond_de_barre(visuels).lerp_to_gamma(visuels.text_color(), 0.12);
        (fond, visuels.text_color())
    };
    ui.painter().rect_filled(zone, zone.height() / 2.0, fond);
    let coin: Pos2 = zone.min + vec2(MARGE_NOMBRE, 1.0);
    ui.painter().galley(coin, nombre.clone(), texte);
}

/// Fond des barres : celui du contenu, assombri.
fn fond_de_barre(visuels: &Visuals) -> Color32 {
    let part_de_noir = if visuels.dark_mode { 0.38 } else { 0.075 };
    visuels
        .panel_fill
        .lerp_to_gamma(Color32::BLACK, part_de_noir)
}

/// Ordonnée du filet qui sépare la barre du contenu.
fn bord_du_contenu(barre: Rect, place: Place) -> f32 {
    match place {
        Place::Haut => barre.bottom() - 0.5,
        Place::Bas => barre.top() + 0.5,
    }
}

fn dessiner_le_fond(ui: &Ui, barre: Rect) {
    ui.painter()
        .rect_filled(barre, 0.0, fond_de_barre(ui.visuals()));
}

fn dessiner_le_filet(ui: &Ui, barre: Rect, place: Place) {
    let bord = bord_du_contenu(barre, place);
    ui.painter()
        .hline(barre.x_range(), bord, filet(ui.visuals()));
}

/// Onglet choisi : le fond du contenu se prolonge dans `rect`, la case de l'onglet sur toute la hauteur de la barre.
fn dessiner_le_relief(ui: &Ui, rect: Rect, place: Place) {
    let visuels = ui.visuals();
    let peintre = ui.painter();
    let (mut corps, mut pied) = (rect, rect.expand2(vec2(EVASEMENT, 0.0)));
    let bord = bord_du_contenu(rect, place);
    let (coins, centre_evasement) = match place {
        Place::Haut => {
            corps.min.y += JEU_ONGLET;
            pied.min.y = bord - EVASEMENT;
            let coins = CornerRadius {
                nw: RAYON_ONGLET,
                ne: RAYON_ONGLET,
                ..CornerRadius::ZERO
            };
            (coins, bord - EVASEMENT)
        }
        Place::Bas => {
            corps.max.y -= JEU_ONGLET;
            pied.max.y = bord + EVASEMENT;
            let coins = CornerRadius {
                sw: RAYON_ONGLET,
                se: RAYON_ONGLET,
                ..CornerRadius::ZERO
            };
            (coins, bord + EVASEMENT)
        }
    };
    // Évasement : un pied plus large que l'onglet, creusé de chaque côté par un quart de disque de la couleur de la barre.
    peintre.rect_filled(pied, 0.0, visuels.panel_fill);
    let contour = contour_du_relief(rect, place);
    let arc_gauche = &contour[..=PAS_PAR_ARC];
    let arc_droit = &contour[contour.len() - 1 - PAS_PAR_ARC..];
    for (x, arc) in [(pied.left(), arc_gauche), (pied.right(), arc_droit)] {
        let mut quart = arc.to_vec();
        quart.push(pos2(x, centre_evasement));
        let fond = fond_de_barre(visuels);
        peintre.add(Shape::convex_polygon(quart, fond, Stroke::NONE));
    }
    peintre.rect_filled(corps, coins, visuels.panel_fill);
    peintre.add(Shape::line(contour, filet(visuels)));
}

/// Contour de l'onglet choisi, de gauche à droite, d'un bord du contenu à l'autre.
fn contour_du_relief(rect: Rect, place: Place) -> Vec<Pos2> {
    let bord = bord_du_contenu(rect, place);
    let sens = if place == Place::Haut { -1.0 } else { 1.0 };
    let rayon = f32::from(RAYON_ONGLET);
    let sommet = rect.height() - JEU_ONGLET - 0.5;
    // Moitié gauche : abscisse depuis le bord de l'onglet, distance au contenu.
    let quart = |i: usize| (FRAC_PI_2 * i as f32 / PAS_PAR_ARC as f32).sin_cos();
    let evasement = (0..=PAS_PAR_ARC).map(|i| {
        let (sin, cos) = quart(i);
        (EVASEMENT * (sin - 1.0), EVASEMENT * (1.0 - cos))
    });
    let coin = (0..=PAS_PAR_ARC).map(|i| {
        let (sin, cos) = quart(i);
        (rayon * (1.0 - cos), sommet - rayon * (1.0 - sin))
    });
    let moitie: Vec<(f32, f32)> = evasement.chain(coin).collect();
    let gauche = moitie
        .iter()
        .map(|&(x, h)| pos2(rect.left() + x, bord + sens * h));
    let droite = moitie
        .iter()
        .rev()
        .map(|&(x, h)| pos2(rect.right() - x, bord + sens * h));
    gauche.chain(droite).collect()
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Context, RawInput};

    use super::*;

    /// Noms affichés par la barre du bas dans une largeur donnée, onglet « Filtres » choisi.
    fn noms_affiches(largeur: f32) -> Vec<Onglet> {
        let contexte = Context::default();
        let mut noms = Vec::new();
        let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
            CentralPanel::default().show(ui, |ui| {
                noms = cases_qui_tiennent(
                    ui,
                    largeur,
                    Place::Bas,
                    Some(Onglet::Filtres),
                    &Signaux::default(),
                )
                .into_iter()
                .filter(|case| case.nom.is_some())
                .map(|case| case.onglet)
                .collect();
            });
        });
        sortie.textures_delta.clear();
        noms
    }

    #[test]
    fn les_noms_s_effacent_quand_la_barre_est_etroite() {
        assert_eq!(noms_affiches(480.0), Onglet::BAS);
        assert_eq!(noms_affiches(200.0), [Onglet::Filtres]);
        assert!(noms_affiches(100.0).is_empty());
    }

    #[test]
    fn le_relief_part_du_contenu_et_reste_dans_la_barre() {
        let rect = Rect::from_min_size(pos2(MARGE_BARRE, 100.0), vec2(90.0, HAUTEUR_HAUT));
        for (place, bord, sommet) in [
            (Place::Haut, rect.bottom() - 0.5, rect.top() + JEU_ONGLET),
            (Place::Bas, rect.top() + 0.5, rect.bottom() - JEU_ONGLET),
        ] {
            let contour = contour_du_relief(rect, place);
            let proche = |a: f32, b: f32| (a - b).abs() < 1e-3;
            for extremite in [contour[0], contour[contour.len() - 1]] {
                assert!(proche(extremite.y, bord));
            }
            assert!(contour.iter().any(|point| proche(point.y, sommet)));
            assert!(contour.iter().all(|point| point.x >= -1e-3));
        }
    }

    #[test]
    fn les_onglets_signalent_leur_nombre_et_leur_voyant() {
        let signaux = Signaux {
            mesures: 3,
            favoris: 0,
            objets_sig: 214,
            alerte_services: true,
            simulation_active: true,
            filtres: Some("360°"),
        };
        assert_eq!(signaux.nombre(Onglet::Mesures), Some(3));
        assert_eq!(signaux.nombre(Onglet::Favoris), None);
        assert_eq!(signaux.nombre(Onglet::Sig), Some(214));
        assert_eq!(signaux.nombre(Onglet::Photo), None);
        assert_eq!(
            signaux.voyant(Onglet::Filtres).map(|(_, texte)| texte),
            Some("360°")
        );
        assert!(signaux.voyant(Onglet::Simulation).is_some());
        assert!(Signaux::default().voyant(Onglet::Simulation).is_none());
        assert!(signaux.voyant(Onglet::Application).is_some());
        assert!(Signaux::default().voyant(Onglet::Application).is_none());
    }
}
