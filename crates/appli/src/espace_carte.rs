// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Espace de la carte : la carte, sa barre d'outils et le requêteur, dessinés ensemble là où la disposition les place.

use std::time::Instant;

use eframe::egui::{Align2, Area, Button, Checkbox, Frame, Id, Order, Rect, Ui, Vec2, vec2};
use interface::requeteur::{self, ActionRequeteur};
use interface::theme;

use crate::Visura;
use crate::barre_outils_carte;
use crate::barre_photo::{self, Demande};
use crate::carte::{ActionCarte, Marqueur, Surimpressions};
use crate::dessin_mesures_carte::Mesurage;
use crate::disposition::{self, Disposition};
use crate::historique;
use crate::selecteur_fond;

/// Ce que rend l'espace de la carte à chaque image.
pub struct CarteAffichee {
    pub action: Option<ActionCarte>,
    /// Durée du dessin de la carte seule, en secondes (pour le chronomètre).
    pub duree_s: f32,
}

impl Visura {
    /// Dessine la carte dans toute la place de `ui`, puis sa barre d'outils et le requêteur par-dessus.
    pub fn afficher_la_carte(&mut self, ui: &mut Ui) -> CarteAffichee {
        let dessins = self
            .hauteur
            .mesures
            .dessins_carte(self.hauteur.preparations.calage());
        let marqueur = self.marqueur();
        let route_active = self
            .photo
            .as_ref()
            .and_then(|photo| self.lieux.voie(&photo.fiche.id))
            .or_else(|| self.requeteur.route_choisie())
            .map(str::to_owned);
        let depart = Instant::now();
        let action = self.carte.afficher(
            ui,
            self.fond,
            &self.territoire,
            Surimpressions {
                marqueur,
                dessins: &dessins,
                vue_du_dessus: self.vue_dessus.sur_la_carte(),
                profil: self.profil.sur_la_carte(),
                mesurage: Mesurage {
                    outil: self.outils_carte.outil(),
                    trace: self.outils_carte.trace(),
                    mesures: self.hauteur.mesures.cartes(),
                    en_evidence: self.hauteur.mesures.survol_carte(),
                    largeurs: self.hauteur.mesures.largeurs(),
                    droite: self.hauteur.mesures.droite_de_la_carte(),
                },
                route_active: route_active.as_deref(),
                sig: Some(&self.sig),
                parcelles: self.parcelle_visee.en_evidence(),
            },
        );
        let duree_s = depart.elapsed().as_secs_f32();
        let zone = self
            .carte
            .derniere_zone()
            .unwrap_or_else(|| ui.ctx().content_rect());
        let (barre, requeteur) = if !self.fiches_sig.capture_en_cours() {
            let barre = self.barre_flottante(ui, zone);
            if self.disposition == Disposition::Normale {
                self.barre_etat(ui, zone);
            }
            (Some(barre), true)
        } else {
            (None, false)
        };
        if requeteur && let Some(barre) = barre {
            for action in self.requeteur.afficher(ui.ctx(), zone, barre) {
                self.suivre_le_requeteur(action);
            }
        }
        CarteAffichee { action, duree_s }
    }

    fn suivre_le_requeteur(&mut self, action: ActionRequeteur) {
        match action {
            ActionRequeteur::Centrer {
                position,
                zoom,
                marquer,
                effacer_contour,
            } => {
                self.carte.centrer_sur(position, zoom);
                let point = marquer.then_some(position);
                if effacer_contour {
                    self.carte.definir_repere_recherche(point, None);
                } else {
                    self.carte.definir_point_recherche(point);
                }
            }
            ActionRequeteur::ContourCommune(anneaux) => {
                self.carte.definir_repere_recherche(None, Some(anneaux));
            }
            ActionRequeteur::EffacerRepere => self.carte.definir_repere_recherche(None, None),
        }
    }

    /// Marqueur de la photo affichée sur la carte, avec le cône de la vue ; aucun en mode « Véhicule masqué ».
    fn marqueur(&self) -> Option<Marqueur> {
        if self.vue_dessus.masque_le_vehicule() {
            return None;
        }
        let photo = self.photo.as_ref()?;
        Some(Marqueur {
            position: photo.fiche.position,
            cap: photo.cap_regarde(),
            champ_horizontal: photo.champ_horizontal(),
        })
    }

    /// Barre d'outils en haut à gauche de la carte : verticale en icônes seules quand la carte est dans la colonne,
    /// horizontale avec libellés et état sinon.
    fn barre_flottante(&mut self, ui: &Ui, zone_carte: Rect) -> Rect {
        let marge = requeteur::MARGE_CARTE;
        let cadre = Frame::window(ui.style());
        let largeur_contenu =
            (zone_carte.width() - 2.0 * marge - cadre.total_margin().sum().x).max(0.0);
        let verticale = self.disposition == Disposition::Normale;
        Area::new(Id::unique("barre_flottante"))
            .order(Order::Middle)
            .fixed_pos(zone_carte.min + Vec2::splat(marge))
            .show(ui.ctx(), |ui| {
                cadre.show(ui, |ui| {
                    ui.set_max_width(largeur_contenu);
                    if verticale {
                        ui.vertical(|ui| self.contenu_barre(ui, true));
                    } else {
                        ui.horizontal_wrapped(|ui| self.contenu_barre(ui, false));
                    }
                });
            })
            .response
            .rect
    }

    fn contenu_barre(&mut self, ui: &mut Ui, verticale: bool) {
        selecteur_fond::afficher(ui, &mut self.fond, verticale);
        self.menu(ui);
        if disposition::bouton_echange(ui, self.disposition) {
            self.disposition = self.disposition.echangee();
            ui.ctx().request_repaint();
        }
        if disposition::bouton_detacher(ui, self.disposition) {
            self.disposition = self.disposition.detachee();
            // Seule dans la colonne, la boîte s'ouvre.
            self.boite.repliee &= self.disposition != Disposition::Detachee;
            ui.ctx().request_repaint();
        }
        let outil = if verticale {
            barre_outils_carte::afficher_verticale(ui, self.outils_carte.outil())
        } else {
            barre_outils_carte::afficher(ui, self.outils_carte.outil())
        };
        if let Some(outil) = outil {
            self.outils_carte.basculer(outil);
        }
        if !verticale {
            if self.disposition != Disposition::Normale {
                self.outils_repris_de_la_photo(ui);
            }
            self.etat(ui);
        }
    }

    fn a_un_etat(&self) -> bool {
        self.recherche.is_some()
            || self.ouverture.is_some()
            || self.vidage_cache.is_some()
            || self.message_cache.is_some()
            || self.photo.is_none()
            || self.carte.filaire_en_panne()
            || self.carte.cadastre_en_panne()
            || self.carte.avertissement_cache.is_some()
    }

    /// Messages d'état en bas à gauche de la carte (quand la barre d'outils du haut est verticale).
    fn barre_etat(&self, ui: &Ui, zone_carte: Rect) {
        if !self.a_un_etat() {
            return;
        }
        let marge = requeteur::MARGE_CARTE;
        let cadre = Frame::window(ui.style());
        let largeur_contenu =
            (zone_carte.width() - 2.0 * marge - cadre.total_margin().sum().x).max(0.0);
        Area::new(Id::unique("etat_carte"))
            .order(Order::Middle)
            .fixed_pos(zone_carte.left_bottom() + vec2(marge, -marge))
            .pivot(Align2::LEFT_BOTTOM)
            .show(ui.ctx(), |ui| {
                cadre.show(ui, |ui| {
                    ui.set_max_width(largeur_contenu);
                    ui.horizontal_wrapped(|ui| self.etat(ui));
                });
            });
    }

    /// Menu « hamburger » : thème, filaire Panoramax, cadastre et vidage du cache.
    fn menu(&mut self, ui: &mut Ui) {
        use eframe::egui::containers::menu::MenuButton;
        // Bouton sans texte : les trois barres sont dessinées par-dessus.
        let hauteur = ui.spacing().interact_size.y.max(24.0);
        let bouton = Button::new("").min_size(vec2(34.0, hauteur));
        let (reponse, _) = MenuButton::from_button(bouton).ui(ui, |ui| {
            theme::choix_jour_nuit(ui);
            ui.separator();
            if ui
                .checkbox(&mut self.carte.afficher_filaire, "Filaire Panoramax")
                .on_hover_text(
                    "Afficher ou masquer les lignes orange des photos Panoramax sur la carte",
                )
                .changed()
            {
                ui.ctx().request_repaint();
            }
            self.options_du_cadastre(ui);
            ui.separator();
            let libre = self.vidage_cache.is_none();
            if ui
                .add_enabled(libre, Button::new("Vider le cache"))
                .on_hover_text("Supprimer les tuiles et données IGN mises en cache")
                .clicked()
            {
                self.lancer_vidage_cache(ui.ctx());
                ui.close();
            }
        });
        theme::icone_menu(ui, reponse.rect);
        reponse.on_hover_text("Menu");
    }

    fn options_du_cadastre(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.carte.afficher_cadastre, "Cadastre sur la carte")
            .on_hover_text(
                "Parcelles et, de plus près, bâtiments, bornes et numéros du Parcellaire Express (IGN). \
                 Limites indicatives. En vert, la parcelle regardée par la photo, à 50 m au plus ; en jaune, \
                 celle où se tient la caméra.",
            );
        ui.add_enabled(
            self.carte.afficher_cadastre,
            Checkbox::new(
                &mut self.numero_de_parcelle,
                "Parcelle visée dans la visionneuse",
            ),
        )
        .on_hover_text(
            "Section et numéro de la parcelle regardée, à 1,50 m du sol dans la photo, et croix au centre de la vue",
        )
        .on_disabled_hover_text("Affichez d'abord le cadastre sur la carte");
    }

    /// Consigne, recherche en cours, vidage du cache et avertissement du cache.
    fn etat(&self, ui: &mut Ui) {
        if self.recherche.is_some() || self.ouverture.is_some() {
            theme::statut(ui, "Recherche de la photo…");
        } else if self.vidage_cache.is_some() {
            theme::statut(ui, "Vidage du cache…");
        } else if let Some((texte, _)) = &self.message_cache {
            theme::statut(ui, texte);
        } else if self.photo.is_none() {
            let invite = if self.carte.afficher_filaire {
                "Cliquez sur une ligne orange"
            } else {
                "Cliquez sur la carte"
            };
            theme::statut(ui, invite);
        }
        if self.carte.filaire_en_panne() {
            ui.colored_label(theme::COULEUR_VIGILANCE, "⚠ Panoramax ne répond pas")
                .on_hover_text(
                    "Les lignes orange peuvent être incomplètes et les photos ne pas s'ouvrir. \
                     Nouvel essai automatique toutes les dix secondes.",
                );
        }
        if self.carte.cadastre_en_panne() {
            ui.colored_label(theme::COULEUR_VIGILANCE, "⚠ Cadastre indisponible")
                .on_hover_text(
                    "L'IGN ne fournit pas toutes les parcelles. Nouvel essai automatique toutes les dix secondes.",
                );
        }
        if let Some(avertissement) = &self.carte.avertissement_cache {
            ui.colored_label(theme::COULEUR_VIGILANCE, "⚠ Cache disque inactif")
                .on_hover_text(avertissement);
        }
    }

    /// Annuler, refaire et tout effacer : repris sur la carte en grand (la petite photo n'a pas sa barre) et sur la
    /// carte détachée (la barre de la photo est sur l'autre écran).
    fn outils_repris_de_la_photo(&mut self, ui: &mut Ui) {
        let (mesures, sig) = (&mut self.hauteur.mesures, &mut self.sig);
        let etat = barre_photo::Etat {
            peut_annuler: historique::peut_annuler(mesures, sig),
            peut_refaire: historique::peut_refaire(mesures, sig),
            peut_tout_effacer: mesures.peut_tout_effacer(),
            ..barre_photo::Etat::default()
        };
        match barre_photo::afficher_en_ligne(ui, &etat, &OUTILS_REPRIS) {
            Some(Demande::Annuler) => historique::annuler(mesures, sig),
            Some(Demande::Refaire) => historique::refaire(mesures, sig),
            Some(Demande::ToutEffacer) => mesures.tout_effacer(),
            _ => {}
        }
    }
}

/// Boutons de la barre de la photo que la carte en grand ou détachée reprend.
const OUTILS_REPRIS: [Demande; 3] = [Demande::Annuler, Demande::Refaire, Demande::ToutEffacer];
