// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Espace de la carte : la carte, sa barre d'outils et le requêteur, dessinés ensemble là où la disposition les place.

use std::time::Instant;

use eframe::egui::{Align2, Area, Frame, Id, Order, Rect, Ui, Vec2, pos2, vec2};
use interface::requeteur::{self, ActionRequeteur};
use interface::theme;

use crate::Visura;
use crate::carte::barre_outils_carte;
use crate::carte::menu_carte::{self, Reglages};
use crate::carte::selecteur_fond;
use crate::carte::{ActionCarte, Marqueur, Surimpressions};
use crate::fenetre::disposition::{self, Disposition};
use crate::historique;
use crate::mesures::dessin_mesures_carte::Mesurage;
use crate::photo::barre_photo::{self, Demande};

/// Espace entre les boutons de la barre d'outils.
const ECART_BOUTONS: f32 = 2.0;
/// Largeur de la barre verticale, bords du cadre compris.
const LARGEUR_BARRE_VERTICALE: f32 = barre_outils_carte::LARGEUR_ICONE_SEULE + 16.0;
/// Hauteur minimale de la carte pour garder la barre en colonne sans la couper.
const HAUTEUR_MIN_BARRE_VERTICALE: f32 = 265.0;
/// Espace entre les boutons et les messages d'état.
const ECART_ETAT: f32 = 6.0;

/// Largeur laissée à la mention des sources, en bas à droite de la carte.
const LARGEUR_SOURCES: f32 = 140.0;

/// Forme de la barre d'outils de la carte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormeBarre {
    /// Icônes en colonne, à côté de la recherche.
    Verticale,
    /// Icônes en ligne, au-dessus de la recherche : la carte est trop étroite pour les deux côte à côte.
    EnLigne,
    /// Icônes et libellés en ligne, gestes à annuler et état : la carte est en grand.
    Complete,
}

impl FormeBarre {
    fn choisir(disposition: Disposition, taille_carte: Vec2) -> Self {
        let cote_a_cote =
            requeteur::LARGEUR_MIN_CARTE + requeteur::MARGE_CARTE + LARGEUR_BARRE_VERTICALE;
        if disposition != Disposition::Normale {
            Self::Complete
        } else if taille_carte.x >= cote_a_cote && taille_carte.y >= HAUTEUR_MIN_BARRE_VERTICALE {
            Self::Verticale
        } else {
            Self::EnLigne
        }
    }
}

/// Ce que rend l'espace de la carte à chaque image.
pub struct CarteAffichee {
    pub action: Option<ActionCarte>,
    /// Durée du dessin de la carte seule, en secondes (pour le chronomètre).
    pub duree_s: f32,
}

impl Visura {
    /// Dessine la carte dans toute la place de `ui`, puis sa barre d'outils et le requêteur par-dessus.
    pub fn afficher_la_carte(&mut self, ui: &mut Ui) -> CarteAffichee {
        let calage = self.hauteur.preparations.calage();
        let mut dessins = self.hauteur.mesures.dessins_carte(calage);
        if self.hauteur.releve.actif()
            && let Some(pointage) = self.hauteur.pointage_en_cours()
        {
            dessins.extend(pointage.dessins_carte(calage));
        }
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
                masquer_metropoles: self.filtres.masquer_metropoles,
                photo_ouverte: self.photo.as_ref().map(|p| p.fiche.position),
            },
        );
        let duree_s = depart.elapsed().as_secs_f32();
        let zone = self
            .carte
            .derniere_zone()
            .unwrap_or_else(|| ui.ctx().content_rect());
        let (barre, requeteur) = if !self.fiches_sig.capture_en_cours() {
            let barre = self.barre_flottante(ui, zone);
            if self.affichage.disposition == Disposition::Normale {
                self.barre_etat(ui, zone);
            }
            (Some(barre), true)
        } else {
            (None, false)
        };
        if requeteur && let Some(barre) = barre {
            for action in self.requeteur.afficher(ui.ctx(), zone, barre) {
                self.suivre_le_requeteur(ui.ctx(), action);
            }
        }
        CarteAffichee { action, duree_s }
    }

    fn suivre_le_requeteur(&mut self, contexte: &eframe::egui::Context, action: ActionRequeteur) {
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
            ActionRequeteur::OuvrirPhoto(id) => self.aller_a(contexte, &id, None),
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

    /// Barre d'outils en haut à gauche de la carte.
    fn barre_flottante(&mut self, ui: &Ui, zone_carte: Rect) -> Rect {
        let marge = requeteur::MARGE_CARTE;
        let cadre = Frame::window(ui.style());
        let largeur_contenu =
            (zone_carte.width() - 2.0 * marge - cadre.total_margin().sum().x).max(0.0);
        let forme = FormeBarre::choisir(self.affichage.disposition, zone_carte.size());
        // Couchée, elle commence au même bord que la recherche, en dessous.
        let gauche = if forme == FormeBarre::EnLigne {
            zone_carte.right() - marge - requeteur::LARGEUR_CADRE
        } else {
            zone_carte.left() + marge
        };
        Area::new(Id::unique("barre_flottante"))
            .order(Order::Middle)
            .fixed_pos(pos2(gauche, zone_carte.top() + marge))
            .show(ui.ctx(), |ui| {
                cadre.show(ui, |ui| {
                    ui.set_max_width(largeur_contenu);
                    if forme == FormeBarre::Verticale {
                        ui.set_max_width(barre_outils_carte::LARGEUR_ICONE_SEULE);
                        ui.vertical(|ui| self.contenu_barre(ui, forme));
                    } else {
                        ui.horizontal_wrapped(|ui| self.contenu_barre(ui, forme));
                    }
                });
            })
            .response
            .rect
    }

    fn contenu_barre(&mut self, ui: &mut Ui, forme: FormeBarre) {
        ui.spacing_mut().item_spacing = Vec2::splat(ECART_BOUTONS);
        selecteur_fond::afficher(ui, &mut self.fond, forme == FormeBarre::Verticale);
        self.menu(ui);
        if disposition::bouton_echange(ui, self.affichage.disposition) {
            self.affichage.disposition = self.affichage.disposition.echangee();
            // La petite photo n'a pas de barre de lecture : rien n'y arrêterait la séquence.
            self.lecture.mettre_en_pause();
            ui.ctx().request_repaint();
        }
        if disposition::bouton_detacher(ui, self.affichage.disposition) {
            self.affichage.disposition = self.affichage.disposition.detachee();
            ui.ctx().request_repaint();
        }
        let pos_photo = self.photo.as_ref().map(|p| p.fiche.position);
        let clic_recentrer = ui
            .add_enabled_ui(pos_photo.is_some(), |ui| {
                barre_outils_carte::bouton_de_barre(
                    ui,
                    crate::icones::Icone::Recentrer,
                    None,
                    false,
                    "Recentrer la carte sur la photo ouverte",
                )
            })
            .inner
            .on_disabled_hover_text("Aucune photo ouverte")
            .clicked();
        if clic_recentrer && let Some(pos) = pos_photo {
            self.carte.recentrer_sur(pos);
            ui.ctx().request_repaint();
        }
        ui.separator();
        let complete = forme == FormeBarre::Complete;
        let outil = barre_outils_carte::afficher(ui, self.outils_carte.outil(), complete);
        if let Some(outil) = outil {
            self.outils_carte.basculer(outil);
        }
        if complete {
            ui.separator();
            self.outils_repris_de_la_photo(ui);
            ui.add_space(ECART_ETAT);
            self.etat(ui);
        }
    }

    fn a_un_etat(&self) -> bool {
        self.recherches.photo_attendue()
            || self.vidage_cache.is_some()
            || self.message_cache.is_some()
            || self.carte.filaire_en_panne()
            || self.carte.cadastre_en_panne()
            || self.carte.avertissement_cache.is_some()
    }

    /// Messages d'état en bas à gauche de la petite carte, à côté des sources.
    fn barre_etat(&self, ui: &Ui, zone_carte: Rect) {
        if !self.a_un_etat() {
            return;
        }
        let marge = requeteur::MARGE_CARTE;
        let cadre = Frame::window(ui.style());
        let occupee = 2.0 * marge + LARGEUR_SOURCES + cadre.total_margin().sum().x;
        let largeur_contenu = (zone_carte.width() - occupee).max(0.0);
        let decalage_echelle = self.carte.hauteur_echelle_gauche();
        Area::new(Id::unique("etat_carte"))
            .order(Order::Middle)
            .fixed_pos(zone_carte.left_bottom() + vec2(marge, -marge - decalage_echelle))
            .pivot(Align2::LEFT_BOTTOM)
            .show(ui.ctx(), |ui| {
                cadre.show(ui, |ui| {
                    ui.set_max_width(largeur_contenu);
                    ui.horizontal_wrapped(|ui| self.etat(ui));
                });
            });
    }

    /// Menu : thème, filaire Panoramax et cadastre.
    fn menu(&mut self, ui: &mut Ui) {
        menu_carte::afficher(
            ui,
            Reglages {
                filaire: &mut self.carte.afficher_filaire,
                cadastre: &mut self.carte.afficher_cadastre,
                parcelle: &mut self.numero_de_parcelle,
            },
        );
    }

    /// Recherche en cours, vidage du cache et avertissement du cache.
    fn etat(&self, ui: &mut Ui) {
        let vigilance = theme::texte_colore(ui, theme::COULEUR_VIGILANCE);
        if self.recherches.photo_attendue() {
            theme::statut(ui, "Recherche de la photo…");
        } else if self.vidage_cache.is_some() {
            theme::statut(ui, "Vidage du cache…");
        } else if let Some((texte, _)) = &self.message_cache {
            theme::statut(ui, texte);
        }
        if self.carte.filaire_en_panne() {
            ui.colored_label(vigilance, "⚠ Panoramax ne répond pas")
                .on_hover_text(
                    "Les lignes orange peuvent être incomplètes et les photos ne pas s'ouvrir. \
                     Nouvel essai automatique toutes les dix secondes.",
                );
        }
        if self.carte.cadastre_en_panne() {
            ui.colored_label(vigilance, "⚠ Cadastre indisponible")
                .on_hover_text(
                    "L'IGN ne fournit pas tout le cadastre. Nouvel essai automatique toutes les dix secondes.",
                );
        }
        if let Some(avertissement) = &self.carte.avertissement_cache {
            ui.colored_label(vigilance, "⚠ Cache disque inactif")
                .on_hover_text(avertissement);
        }
    }

    /// Annuler, refaire et tout effacer : repris sur la carte en grand (la petite photo n'a pas sa barre) et sur la
    /// carte détachée (la barre de la photo est sur l'autre écran).
    fn outils_repris_de_la_photo(&mut self, ui: &mut Ui) {
        let etat = self.etat_des_gestes();
        if let Some(demande) = barre_photo::afficher_en_ligne(ui, &etat, &OUTILS_REPRIS) {
            self.executer_le_geste(demande);
        }
    }

    /// Gestes à annuler, à refaire ou à effacer, pour une barre sans photo.
    pub fn etat_des_gestes(&self) -> barre_photo::Etat<'static> {
        let (hauteur, sig) = (&self.hauteur, &self.sig);
        barre_photo::Etat {
            peut_annuler: historique::peut_annuler(hauteur, sig),
            peut_refaire: historique::peut_refaire(hauteur, sig),
            peut_tout_effacer: hauteur.mesures.peut_tout_effacer(),
            simulation_active: hauteur.simulation.active(),
            ..barre_photo::Etat::default()
        }
    }

    /// Annule, refait ou efface tout ; les autres demandes concernent la photo.
    pub fn executer_le_geste(&mut self, demande: Demande) {
        let (hauteur, sig) = (&mut self.hauteur, &mut self.sig);
        match demande {
            Demande::Annuler => historique::annuler(hauteur, sig),
            Demande::Refaire => historique::refaire(hauteur, sig),
            Demande::ToutEffacer => hauteur.mesures.tout_effacer(),
            _ => {}
        }
    }
}

/// Boutons de la barre de la photo que la carte en grand ou détachée reprend.
const OUTILS_REPRIS: [Demande; 3] = [Demande::Annuler, Demande::Refaire, Demande::ToutEffacer];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_barre_se_couche_quand_la_recherche_ne_tient_plus_a_cote() {
        let forme = |largeur| FormeBarre::choisir(Disposition::Normale, vec2(largeur, 300.0));
        assert_eq!(forme(480.0), FormeBarre::Verticale);
        assert_eq!(forme(requeteur::LARGEUR_MIN_CARTE), FormeBarre::EnLigne);
        assert_eq!(
            FormeBarre::choisir(Disposition::Normale, vec2(480.0, 240.0)),
            FormeBarre::EnLigne
        );
        assert_eq!(
            FormeBarre::choisir(Disposition::Echangee, vec2(1440.0, 900.0)),
            FormeBarre::Complete
        );
    }
}
