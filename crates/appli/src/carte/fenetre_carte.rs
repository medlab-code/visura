// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Carte détachée : sa fenêtre, à placer sur un second écran, et les touches qu'elle partage avec la fenêtre principale.
//! La carte reste unique, dessinée ailleurs : rien n'est copié, donc rien n'est à synchroniser. Les deux fenêtres se
//! dessinent dans la même image.

use eframe::egui::{
    CentralPanel, Context, Frame, Id, Key, Modal, Modifiers, Ui, Vec2, ViewportBuilder, ViewportId,
    vec2,
};

use crate::Visura;
use crate::carte::espace_carte::CarteAffichee;
use crate::fenetre::disposition::Disposition;
use crate::fenetre::raccourcis;
use crate::fenetre::saisie_de_texte::SaisieDeTexte;
use crate::photo::mouvement::Dosage;
use crate::photo::visionneuse::{self, ClavierDeLaCarte};

/// Clé du format de la fenêtre dans le stockage de l'application (voir [`Format::texte`]).
pub const CLE_FORMAT: &str = "fenetre_carte";

const TAILLE_MIN: Vec2 = vec2(480.0, 360.0);

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("fenetre_carte")
}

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
    /// L'aide-mémoire des raccourcis a été demandé depuis cette fenêtre : il s'y ouvre.
    pub raccourcis_ici: bool,
    saisie_de_texte: SaisieDeTexte,
}

impl FenetreCarte {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            ouverte: None,
            raccourcis_ici: false,
            saisie_de_texte: SaisieDeTexte::default(),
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

/// Voile la carte tant qu'elle attend, avec la raison : ni clic ni molette ne l'atteignent.
fn voile(contexte: &Context, raison: &str) {
    Modal::new(Id::unique("carte_en_attente")).show(contexte, |ui| {
        ui.label(raison);
    });
}

impl Visura {
    /// Pourquoi la carte détachée ne répond pas ; `None` si elle répond. Dans la fenêtre principale, l'export retient
    /// lui-même les gestes et une fenêtre de message couvre tout.
    fn attente_de_la_carte(&self) -> Option<&'static str> {
        if self.hauteur.simulation.export.en_file() {
            Some("Enregistrement des images en cours ; Échap l'annule.")
        } else if self.reponse_attendue() || (self.raccourcis && !self.raccourcis_dans_la_carte()) {
            Some("La fenêtre de la photo attend une réponse.")
        } else {
            None
        }
    }

    /// Les touches de la fenêtre de la carte qui servent avant elle.
    fn touches_avant_la_carte(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        self.traiter_les_raccourcis_globaux(contexte, cadre);
        self.fermer_la_vue_partagee_si_echap(contexte);
        self.abandonner_la_mesure_de_la_carte_si_echap(contexte);
    }

    /// Les touches de la photo et de l'objet SIG, tapées dans la fenêtre de la carte.
    fn touches_de_la_photo(&mut self, ui: &Ui) -> ClavierDeLaCarte {
        let interrupteurs = self.interrupteurs(ui.ctx());
        self.supprimer_l_objet_au_clavier(ui.ctx());
        self.photo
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
            })
    }

    /// Dessine la carte dans sa fenêtre et y lit les touches de la photo. La fermer remet la carte au-dessus du panneau.
    pub fn afficher_la_fenetre_de_la_carte(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
    ) -> (CarteAffichee, ClavierDeLaCarte) {
        let demande = self.affichage.fenetre_carte.demande();
        contexte.show_viewport_immediate(id(), demande, |ui, _| {
            let contexte = ui.ctx().clone();
            let fenetre = &mut self.affichage.fenetre_carte;
            fenetre.suivre_le_format(&contexte);
            // Un champ ou un menu de la fenêtre principale ne garde pas les touches de celle-ci.
            let saisie_texte = fenetre.saisie_de_texte.active(&contexte);
            let pris_dans_la_principale = self.clavier_photo_bloque;
            self.clavier_photo_bloque = self.clavier_pris(&contexte, saisie_texte);
            let attente = self.attente_de_la_carte();
            if attente.is_none() {
                self.touches_avant_la_carte(&contexte, cadre);
            } else if self.hauteur.simulation.export.en_file()
                && contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                self.hauteur.simulation.export.annuler();
            }
            let mut carte = CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| self.afficher_la_carte(ui))
                .inner;
            let mut clavier = ClavierDeLaCarte::default();
            if let Some(raison) = attente {
                carte.action = None;
                voile(&contexte, raison);
            } else {
                clavier = self.touches_de_la_photo(ui);
            }
            if self.raccourcis_dans_la_carte() {
                raccourcis::fenetre(&contexte, &mut self.raccourcis);
            }
            self.affichage
                .fenetre_carte
                .saisie_de_texte
                .noter(&contexte);
            self.clavier_photo_bloque = pris_dans_la_principale;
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
    use eframe::egui::{Area, Event, Order, Pos2, RawInput, Rect, Sense, pos2};

    use super::*;
    use crate::boite::boite_infos::essais::clic;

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

    #[test]
    fn sous_le_voile_la_carte_ne_recoit_aucun_clic() {
        let contexte = Context::default();
        let ecran = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let ici = pos2(40.0, 40.0);
        let clics = |attend: bool| {
            let mut clics = 0;
            for bouton in [None, None, Some(true), Some(false), None] {
                let mut events = vec![Event::PointerMoved(ici)];
                events.extend(bouton.map(|presse| clic(ici, presse)));
                let entree = RawInput {
                    screen_rect: Some(ecran),
                    events,
                    ..RawInput::default()
                };
                let mut sortie = contexte.run_ui(entree, |ui| {
                    // La carte, puis sa barre flottante
                    let carte = ui.interact(ecran, Id::unique("carte"), Sense::click());
                    let barre = Area::new(Id::unique("barre"))
                        .order(Order::Foreground)
                        .fixed_pos(pos2(20.0, 20.0))
                        .show(ui.ctx(), |ui| ui.button("Bouton de la barre").clicked());
                    clics += usize::from(carte.clicked()) + usize::from(barre.inner);
                    if attend {
                        voile(ui.ctx(), "Attente");
                    }
                });
                sortie.textures_delta.clear();
            }
            clics
        };
        assert_eq!(clics(false), 1, "la barre");
        assert_eq!(clics(true), 0);
    }
}
