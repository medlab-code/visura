// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Carte détachée : sa fenêtre, à placer sur un second écran, et les touches qu'elle partage avec la fenêtre principale.
//! La carte reste unique, dessinée ailleurs : rien n'est copié, donc rien n'est à synchroniser. Les deux fenêtres se
//! dessinent dans la même image.

use eframe::egui::{CentralPanel, Context, Frame, Vec2, ViewportBuilder, ViewportId, vec2};

use crate::Visura;
use crate::carte::espace_carte::CarteAffichee;
use crate::fenetre::disposition::Disposition;
use crate::photo::mouvement::Dosage;
use crate::photo::visionneuse::{self, ClavierDeLaCarte};

/// Clé du format de la fenêtre dans le stockage de l'application (voir [`Format::texte`]).
pub const CLE_FORMAT: &str = "fenetre_carte";

const TAILLE_MIN: Vec2 = vec2(480.0, 360.0);

/// Taille de la fenêtre de la carte, retenue d'une séance à l'autre. Pas sa position : sous Wayland, une application ne
/// peut ni la lire ni la choisir.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format {
    /// Taille en points, quand la fenêtre n'est pas agrandie.
    taille: Vec2,
    agrandie: bool,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            taille: vec2(1000.0, 750.0),
            agrandie: false,
        }
    }
}

impl Format {
    /// « largeur hauteur agrandie » (« 1000 750 0 »).
    pub fn texte(self) -> String {
        let agrandie = u8::from(self.agrandie);
        format!("{:.0} {:.0} {agrandie}", self.taille.x, self.taille.y)
    }

    /// `None` pour un texte illisible.
    pub fn lire(texte: &str) -> Option<Self> {
        let nombres: Vec<f32> = texte
            .split(' ')
            .map(|nombre| nombre.parse().ok().filter(|n: &f32| n.is_finite()))
            .collect::<Option<_>>()?;
        let [largeur, hauteur, agrandie] = nombres[..] else {
            return None;
        };
        Some(Self {
            taille: vec2(largeur, hauteur).max(TAILLE_MIN),
            agrandie: agrandie != 0.0,
        })
    }
}

/// Fenêtre de la carte, ouverte ou non.
pub struct FenetreCarte {
    pub format: Format,
    /// Demande faite à l'ouverture, gardée telle quelle : egui redimensionnerait la fenêtre à chaque changement.
    ouverte: Option<ViewportBuilder>,
}

impl FenetreCarte {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            ouverte: None,
        }
    }

    pub fn fermer(&mut self) {
        self.ouverte = None;
    }

    fn demande(&mut self) -> ViewportBuilder {
        let format = self.format;
        self.ouverte
            .get_or_insert_with(|| {
                ViewportBuilder::default()
                    .with_title("Visura – Carte")
                    .with_app_id("visura")
                    .with_icon(crate::icone())
                    .with_inner_size(format.taille)
                    .with_min_inner_size(TAILLE_MIN)
                    .with_maximized(format.agrandie)
            })
            .clone()
    }

    /// Retient la taille de la fenêtre en cours de dessin.
    fn suivre_le_format(&mut self, contexte: &Context) {
        let (agrandie, reduite) = contexte.input(|i| {
            let fenetre = i.viewport();
            (
                fenetre.maximized == Some(true) || fenetre.fullscreen == Some(true),
                fenetre.minimized == Some(true),
            )
        });
        if reduite {
            return;
        }
        self.format.agrandie = agrandie;
        if !agrandie {
            self.format.taille = contexte.content_rect().size().max(TAILLE_MIN);
        }
    }
}

impl Visura {
    /// Dessine la carte dans sa fenêtre et y lit les touches de la photo. La fermer remet la carte au-dessus du panneau.
    pub fn afficher_la_fenetre_de_la_carte(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
    ) -> (CarteAffichee, ClavierDeLaCarte) {
        let demande = self.affichage.fenetre_carte.demande();
        let id = ViewportId::from_hash_of("fenetre_carte");
        contexte.show_viewport_immediate(id, demande, |ui, _| {
            let contexte = ui.ctx().clone();
            self.affichage.fenetre_carte.suivre_le_format(&contexte);
            // Avant la carte et ses touches, comme dans la fenêtre principale.
            self.traiter_les_raccourcis_globaux(&contexte, cadre);
            self.fermer_la_vue_partagee_si_echap(&contexte);
            self.abandonner_la_mesure_de_la_carte_si_echap(&contexte);
            let carte = CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| self.afficher_la_carte(ui))
                .inner;
            let interrupteurs = self.interrupteurs(&contexte);
            self.supprimer_l_objet_au_clavier(ui.ctx());
            let clavier = self
                .photo
                .as_ref()
                .map_or(ClavierDeLaCarte::default(), |photo| {
                    visionneuse::clavier_de_la_carte(
                        ui,
                        photo,
                        (&mut self.hauteur, &mut self.sig),
                        &mut self.mouvement,
                        Dosage::default(),
                        interrupteurs,
                    )
                });
            if contexte.input(|i| i.viewport().close_requested()) {
                self.affichage.disposition = Disposition::Normale;
                contexte.request_repaint();
            }
            (carte, clavier)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_format_de_la_fenetre_est_relu() {
        let format = Format {
            taille: vec2(1280.0, 900.0),
            agrandie: true,
        };
        assert_eq!(Format::lire(&format.texte()), Some(format));
    }

    #[test]
    fn un_format_illisible_est_refuse_et_une_taille_trop_petite_relevee() {
        for texte in ["", "1000", "1000 750", "a b c", "NaN 750 0", "1 2 3 4"] {
            assert_eq!(Format::lire(texte), None, "« {texte} »");
        }
        assert_eq!(Format::lire("10 20 0").map(|f| f.taille), Some(TAILLE_MIN));
    }
}
