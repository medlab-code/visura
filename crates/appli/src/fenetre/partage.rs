// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Partage de la fenêtre entre la vue principale et la colonne (petite vue, boîte d'informations), et les jonctions
//! que l'on glisse pour le régler. Les parts sont relatives : elles suivent la taille de la fenêtre.

use eframe::egui::{CursorIcon, Id, Rect, Sense, Ui, Vec2, pos2, vec2};
use interface::requeteur::LARGEUR_MIN_CARTE;
use interface::theme;

use crate::boite::barre_onglets::{HAUTEUR_BAS, HAUTEUR_HAUT};
use crate::boite::fiche::filet;
use crate::photo::commandes_photo::HAUTEUR_MIN_ZONE;
use crate::photo::visionneuse;

/// Clé du partage dans le stockage de l'application (voir [`Partage::texte`]).
pub const CLE_PARTAGE: &str = "partage";

/// Épaisseur du filet entre deux zones.
const JONCTION: f32 = 1.0;
/// Débord du filet, de chaque côté, quand on le survole ou le glisse.
const RELIEF: f32 = 1.0;
/// Débord de la zone sensible, de chaque côté du filet.
const PRISE: f32 = 4.0;
/// Largeur laissée au minimum à la vue principale, jonction comprise : tout ce qui est posé sur la photo s'y affiche.
const LARGEUR_MIN_PRINCIPALE: f32 = visionneuse::LARGEUR_MIN + JONCTION;
const HAUTEUR_MIN_BOITE: f32 = 180.0;
/// Hauteur laissée au minimum à la petite vue, jonction comprise : la photo y garde l'encart de ses dates.
const HAUTEUR_MIN_VUE: f32 = HAUTEUR_MIN_ZONE + JONCTION;

/// Plus petite fenêtre : chaque zone y a sa taille minimale.
pub const FENETRE_MIN: Vec2 = vec2(
    LARGEUR_MIN_PRINCIPALE + LARGEUR_MIN_CARTE,
    HAUTEUR_MIN_VUE + HAUTEUR_MIN_BOITE,
);

/// Parts de la largeur de la fenêtre données à la colonne, et de la hauteur de la colonne données à la boîte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Partage {
    colonne: f32,
    boite: f32,
}

impl Default for Partage {
    fn default() -> Self {
        Self {
            colonne: 0.25,
            boite: 0.37,
        }
    }
}

/// Place de la boîte d'informations dans la colonne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boite {
    /// Sous la petite vue.
    Depliee,
    /// Réduite à ses deux barres d'onglets.
    Repliee,
    /// Sur toute la colonne : la carte est dans sa propre fenêtre.
    Seule,
}

/// Rectangles des zones, séparés par l'épaisseur d'une jonction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zones {
    pub principale: Rect,
    /// Petite vue, en haut de la colonne ; `None` si la boîte y est seule.
    pub vue: Option<Rect>,
    pub boite: Rect,
}

impl Partage {
    /// « colonne boîte » (« 0.250 0.370 »).
    pub fn texte(self) -> String {
        format!("{:.3} {:.3}", self.colonne, self.boite)
    }

    /// `None` pour un texte illisible.
    pub fn lire(texte: &str) -> Option<Self> {
        let (colonne, boite) = texte.split_once(' ')?;
        let part = |texte: &str| texte.parse().ok().filter(|part| (0.0..=1.0).contains(part));
        Some(Self {
            colonne: part(colonne)?,
            boite: part(boite)?,
        })
    }

    /// Zones de `fenetre`, aux coordonnées entières pour que les filets restent nets.
    pub fn zones(self, fenetre: Rect, boite: Boite) -> Zones {
        let largeur = borner(
            self.colonne * fenetre.width(),
            fenetre.width(),
            LARGEUR_MIN_CARTE,
            LARGEUR_MIN_PRINCIPALE,
        );
        let gauche = (fenetre.right() - largeur).round();
        let principale = Rect::from_min_max(fenetre.min, pos2(gauche - JONCTION, fenetre.bottom()));
        let colonne = Rect::from_min_max(pos2(gauche, fenetre.top()), fenetre.max);
        let hauteur = match boite {
            Boite::Seule => {
                return Zones {
                    principale,
                    vue: None,
                    boite: colonne,
                };
            }
            Boite::Repliee => HAUTEUR_HAUT + HAUTEUR_BAS,
            Boite::Depliee => borner(
                self.boite * fenetre.height(),
                fenetre.height(),
                HAUTEUR_MIN_BOITE,
                HAUTEUR_MIN_VUE,
            ),
        };
        let haut = (fenetre.bottom() - hauteur).round();
        let (vue, boite) = colonne.split_top_bottom_at_y(haut);
        Zones {
            principale,
            vue: Some(vue.with_max_y(haut - JONCTION)),
            boite,
        }
    }

    /// Dessine les jonctions et suit leur glissement ; un double clic rend sa place d'origine à la zone. À appeler
    /// après le contenu des zones, pour passer au-dessus.
    pub fn regler(&mut self, ui: &Ui, fenetre: Rect, zones: &Zones, boite: Boite) {
        let verticale = Rect::from_min_max(
            zones.principale.right_top(),
            pos2(zones.boite.left(), fenetre.bottom()),
        );
        match jonction(ui, "colonne", verticale, CursorIcon::ResizeHorizontal, true) {
            Some(Geste::Glisser(vers)) => {
                self.colonne = part(fenetre.right() - vers.x, fenetre.width());
            }
            Some(Geste::Retablir) => self.colonne = Self::default().colonne,
            None => {}
        }
        let Some(vue) = zones.vue else { return };
        let horizontale = Rect::from_min_max(vue.left_bottom(), zones.boite.right_top());
        let reglable = boite == Boite::Depliee;
        match jonction(
            ui,
            "boite",
            horizontale,
            CursorIcon::ResizeVertical,
            reglable,
        ) {
            Some(Geste::Glisser(vers)) => {
                self.boite = part(fenetre.bottom() - vers.y, fenetre.height());
            }
            Some(Geste::Retablir) => self.boite = Self::default().boite,
            None => {}
        }
    }
}

/// `taille` bornée pour laisser `minimum` à la zone et `reste` à sa voisine, ou la moitié à chacune si c'est impossible.
fn borner(taille: f32, total: f32, minimum: f32, reste: f32) -> f32 {
    let maximum = if total >= minimum + reste {
        total - reste
    } else {
        total / 2.0
    };
    taille.clamp(minimum.min(maximum), maximum)
}

fn part(taille: f32, total: f32) -> f32 {
    (taille / total.max(1.0)).clamp(0.0, 1.0)
}

enum Geste {
    /// Vers cette position du pointeur.
    Glisser(Vec2),
    Retablir,
}

/// Filet entre deux zones, bleu et plus épais quand on peut le glisser.
fn jonction(
    ui: &Ui,
    nom: &str,
    trait_: Rect,
    curseur: CursorIcon,
    reglable: bool,
) -> Option<Geste> {
    let peintre = ui.painter();
    peintre.rect_filled(trait_, 0.0, filet(ui.visuals()).color);
    if !reglable {
        return None;
    }
    let travers = if curseur == CursorIcon::ResizeHorizontal {
        vec2(1.0, 0.0)
    } else {
        vec2(0.0, 1.0)
    };
    let reponse = ui
        .interact(
            trait_.expand2(travers * PRISE),
            Id::unique(("jonction", nom)),
            Sense::click_and_drag(),
        )
        .on_hover_and_drag_cursor(curseur);
    if reponse.hovered() || reponse.dragged() {
        peintre.rect_filled(trait_.expand2(travers * RELIEF), 0.0, theme::COULEUR_ACTION);
    }
    if reponse.double_clicked() {
        return Some(Geste::Retablir);
    }
    reponse
        .interact_pointer_pos()
        .filter(|_| reponse.dragged())
        .map(|p| Geste::Glisser(p.to_vec2()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

    fn fenetre(largeur: f32, hauteur: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(largeur, hauteur))
    }

    #[test]
    fn les_zones_se_touchent_a_une_jonction_pres_et_remplissent_la_fenetre() {
        for taille in [(1920.0, 1080.0), (1366.0, 768.0), (1000.7, 650.3)] {
            let fenetre = fenetre(taille.0, taille.1);
            for boite in [Boite::Depliee, Boite::Repliee] {
                let zones = Partage::default().zones(fenetre, boite);
                let vue = zones.vue.expect("petite vue");
                assert_eq!(zones.principale.min, fenetre.min);
                assert_eq!(zones.boite.max, fenetre.max);
                assert_eq!(zones.principale.right() + JONCTION, vue.left());
                assert_eq!(vue.x_range(), zones.boite.x_range());
                assert_eq!(vue.bottom() + JONCTION, zones.boite.top());
            }
        }
    }

    #[test]
    fn la_colonne_suit_la_fenetre_et_garde_la_place_de_la_recherche() {
        let largeur = |total: f32| {
            Partage::default()
                .zones(fenetre(total, 900.0), Boite::Depliee)
                .boite
                .width()
        };
        assert_eq!(largeur(1920.0), 480.0);
        assert_eq!(largeur(2560.0), 640.0);
        assert_eq!(largeur(1000.0), LARGEUR_MIN_CARTE);
    }

    #[test]
    fn un_partage_extreme_laisse_de_la_place_a_chaque_zone() {
        for part in [0.0, 1.0] {
            let partage = Partage {
                colonne: part,
                boite: part,
            };
            let zones = partage.zones(fenetre(1400.0, 800.0), Boite::Depliee);
            assert!(zones.principale.width() >= LARGEUR_MIN_PRINCIPALE - JONCTION);
            assert!(zones.vue.expect("vue").height() >= HAUTEUR_MIN_VUE - JONCTION);
            assert!(zones.boite.height() >= HAUTEUR_MIN_BOITE);
        }
        // Fenêtre minuscule : aucune zone n'est vide.
        let zones = Partage::default().zones(fenetre(300.0, 200.0), Boite::Depliee);
        assert!(zones.principale.is_positive() && zones.boite.is_positive());
        assert!(zones.vue.is_some_and(|vue| vue.is_positive()));
    }

    #[test]
    fn dans_la_plus_petite_fenetre_chaque_zone_garde_sa_taille_minimale() {
        for part in [0.0, 0.3, 1.0] {
            let partage = Partage {
                colonne: part,
                boite: part,
            };
            // Tailles non entières : un écran agrandi en donne.
            for en_plus in [0.0, 0.4, 0.7] {
                let taille = FENETRE_MIN + Vec2::splat(en_plus);
                let zones = partage.zones(fenetre(taille.x, taille.y), Boite::Depliee);
                assert!(zones.principale.width() >= visionneuse::LARGEUR_MIN);
                assert!(zones.vue.expect("vue").height() >= HAUTEUR_MIN_ZONE);
                assert!(zones.boite.width() >= LARGEUR_MIN_CARTE - 0.5);
                assert!(zones.boite.height() >= HAUTEUR_MIN_BOITE - 0.5);
            }
        }
    }

    #[test]
    fn seule_la_boite_prend_toute_la_colonne() {
        let zones = Partage::default().zones(fenetre(1920.0, 1080.0), Boite::Seule);
        assert_eq!(zones.vue, None);
        assert_eq!(zones.boite.height(), 1080.0);
    }

    #[test]
    fn le_partage_est_relu_et_un_texte_illisible_refuse() {
        let partage = Partage {
            colonne: 0.4,
            boite: 0.55,
        };
        assert_eq!(Partage::lire(&partage.texte()), Some(partage));
        for texte in ["", "0.3", "0.3 2", "NaN 0.3", "a b", "0.3 0.3 0.3"] {
            assert_eq!(Partage::lire(texte), None, "« {texte} »");
        }
    }

    /// Une image des jonctions, à l'instant `temps`.
    fn image(contexte: &Context, partage: &mut Partage, temps: f64, evenements: Vec<Event>) {
        let fenetre = fenetre(1920.0, 1080.0);
        let entree = RawInput {
            screen_rect: Some(fenetre),
            time: Some(temps),
            events: evenements,
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            let zones = partage.zones(fenetre, Boite::Depliee);
            partage.regler(ui, fenetre, &zones, Boite::Depliee);
        });
        sortie.textures_delta.clear();
    }

    fn bouton(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn glisser_une_jonction_deplace_la_zone_et_un_double_clic_la_retablit() {
        let contexte = Context::default();
        let mut partage = Partage::default();
        let (depart, arrivee) = (pos2(1439.5, 300.0), pos2(1200.0, 300.0));
        image(
            &contexte,
            &mut partage,
            0.0,
            vec![Event::PointerMoved(depart)],
        );
        image(&contexte, &mut partage, 0.1, vec![bouton(depart, true)]);
        image(
            &contexte,
            &mut partage,
            0.2,
            vec![Event::PointerMoved(arrivee)],
        );
        image(&contexte, &mut partage, 0.3, vec![bouton(arrivee, false)]);
        assert!((partage.colonne - 0.375).abs() < 1e-3, "{partage:?}");
        assert_eq!(partage.boite, Partage::default().boite);

        for temps in [2.0, 2.1] {
            let clic = vec![
                Event::PointerMoved(arrivee),
                bouton(arrivee, true),
                bouton(arrivee, false),
            ];
            image(&contexte, &mut partage, temps, clic);
        }
        assert_eq!(partage, Partage::default());
    }
}
