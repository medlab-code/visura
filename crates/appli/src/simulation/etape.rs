// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les quatre étapes du travail (`docs/SIMULATION.md` § 4) : l'utilisateur choisit une étape et prend un outil ; le
//! [`Pointage`] que lisent les gestes en découle. L'étape est propre à la photo et à la séance : elle n'est pas
//! enregistrée.

use coeur::hauteur::Direction;
use coeur::simulation::alertes::{Alerte, Regle, Regles, aplat_sans_marquage, points_a_verifier};
use coeur::simulation::objets::{Objet, Panneau};
use coeur::simulation::traits::TRAITS_MIN;
use eframe::egui::{Id, Key, Modifiers, Popup, Ui};

use crate::simulation::{EtatDeLaPhoto, Pointage, Saisie, Simulation};

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Etape {
    #[default]
    Caler,
    Retoucher,
    Amenager,
    Presenter,
}

impl Etape {
    pub const TOUTES: [Self; 4] = [
        Self::Caler,
        Self::Retoucher,
        Self::Amenager,
        Self::Presenter,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Caler => "Caler",
            Self::Retoucher => "Retoucher",
            Self::Amenager => "Aménager",
            Self::Presenter => "Présenter",
        }
    }

    /// Le bouton du pied qui mène à cette étape.
    pub fn invitation(self) -> &'static str {
        match self {
            Self::Caler => "Caler la photo",
            Self::Retoucher => "Retoucher la photo",
            Self::Amenager => "Aménager la route",
            Self::Presenter => "Présenter",
        }
    }

    pub fn suivante(self) -> Option<Self> {
        Self::TOUTES.get(self as usize + 1).copied()
    }

    /// L'étape à l'ouverture d'une photo : on aménage dès que le bord est là, ou des objets.
    pub(super) fn de_depart(saisie: &Saisie, a_des_objets: bool) -> Self {
        if saisie.bord.len() >= 2 || a_des_objets || !saisie.objets.is_empty() {
            Self::Amenager
        } else {
            Self::Caler
        }
    }
}

/// La première tâche du calage à faire, `sauf` celle qu'on quitte ; aucun outil quand tout est fait. Le bord cliqué, les
/// traits ne sont plus proposés : l'utilisateur les a passés.
pub(super) fn tache_de_calage(saisie: &Saisie, sauf: Option<Pointage>) -> Pointage {
    let sans_bord = saisie.bord.len() < 2;
    [
        (
            Pointage::Traits,
            sans_bord && saisie.traits.len() < TRAITS_MIN,
        ),
        (Pointage::Bord, sans_bord),
    ]
    .into_iter()
    .find(|&(tache, a_faire)| a_faire && sauf != Some(tache))
    .map_or(Pointage::Objets, |(tache, _)| tache)
}

impl EtatDeLaPhoto {
    /// Retient la liste telle qu'on la prend : Échap y revient.
    pub(super) fn noter_le_depart(&mut self) {
        self.depart = self.liste().map_or_else(Vec::new, |liste| liste.clone());
    }

    /// Prend un outil, ou le pose avec [`Pointage::Objets`] ; aucun effacement, tampon ni masque n'est encore choisi.
    fn prendre(&mut self, outil: Pointage) {
        self.pointage = outil;
        (self.effacement, self.tampon, self.masque) = (None, None, None);
        self.noter_le_depart();
    }

    fn abandonner(&mut self) {
        let depart: Vec<Direction> = std::mem::take(&mut self.depart);
        if let Some(liste) = self.liste() {
            *liste = depart;
            self.oter_le_vide();
        }
        self.prendre(Pointage::Objets);
    }
}

impl Simulation {
    pub fn etape(&self) -> Etape {
        self.etat_affiche()
            .map_or_else(Etape::default, |etat| etat.etape)
    }

    /// Change d'étape et choisit l'outil qui va avec ; rien n'est choisi en arrivant.
    pub fn aller_a(&mut self, etape: Etape) {
        // Hors de « Présenter », plus rien ne permettrait de revoir le projet caché
        if etape != Etape::Presenter && !self.affichage.projet_visible {
            let mut affichage = self.affichage;
            affichage.projet_visible = true;
            self.regler_l_affichage(affichage);
        }
        self.modifier(|etat| {
            etat.etape = etape;
            etat.choisi = None;
            etat.prendre(match etape {
                Etape::Caler => tache_de_calage(&etat.saisie, None),
                Etape::Retoucher | Etape::Amenager | Etape::Presenter => Pointage::Objets,
            });
        });
    }

    /// Une tâche de tracé est en cours : Entrée la termine, Échap l'abandonne.
    pub fn trace_en_cours(&self) -> bool {
        matches!(self.etape(), Etape::Caler | Etape::Retoucher)
            && self.pointage() != Pointage::Objets
    }

    /// Finit la tâche en cours ; au calage, la suivante qui reste à faire est prise.
    pub fn terminer(&mut self) {
        let caler = self.etape() == Etape::Caler;
        self.modifier(|etat| {
            let suivante = if caler {
                tache_de_calage(&etat.saisie, Some(etat.pointage))
            } else {
                Pointage::Objets
            };
            etat.prendre(suivante);
        });
    }

    /// Abandonne la tâche en cours : sa liste redevient ce qu'elle était quand on l'a prise.
    pub fn abandonner(&mut self) {
        self.modifier(EtatDeLaPhoto::abandonner);
    }

    /// Reprend l'effacement, le tampon ou le masque de rang `rang`.
    pub fn reprendre(&mut self, outil: Pointage, rang: usize) {
        self.modifier(|etat| {
            etat.etape = Etape::Retoucher;
            etat.prendre(outil);
            match outil {
                Pointage::Effacements => etat.effacement = Some(rang),
                Pointage::Tampons => etat.tampon = Some(rang),
                Pointage::Masques => etat.masque = Some(rang),
                _ => {}
            }
            etat.noter_le_depart();
        });
    }

    /// Revient à la liste des objets.
    pub fn deselectionner(&mut self) {
        self.pied_attendu = None;
        self.modifier(|etat| etat.choisi = None);
    }

    /// L'objet dont la page remplace la liste.
    pub fn objet_en_page(&self) -> Option<usize> {
        self.choisi().filter(|_| self.etape() == Etape::Amenager)
    }

    /// Ce qui tient à la tâche ou à l'objet en cours (points, contours) : masqué le temps de présenter.
    pub fn outils_montres(&self) -> bool {
        self.etape() != Etape::Presenter
    }

    /// Les deux bords et la grille sont montrés.
    pub fn reperes_de_la_route(&self) -> bool {
        match self.etape() {
            Etape::Caler => self.affichage().reperes,
            Etape::Retoucher | Etape::Amenager => self.reperes_en_travail,
            Etape::Presenter => false,
        }
    }

    /// Montre ou cache les bords et la grille à l'étape présente.
    pub fn basculer_les_reperes(&mut self) {
        match self.etape() {
            Etape::Caler => {
                let mut affichage = self.affichage();
                affichage.reperes = !affichage.reperes;
                self.regler_l_affichage(affichage);
            }
            Etape::Retoucher | Etape::Amenager => {
                self.reperes_en_travail = !self.reperes_en_travail;
            }
            Etape::Presenter => {}
        }
    }

    /// L'étape a de quoi servir à la suivante.
    pub fn etape_faite(&self, etape: Etape) -> bool {
        let Some(saisie) = self.etat_affiche().map(|etat| &etat.saisie) else {
            return false;
        };
        match etape {
            Etape::Caler => saisie.bord.len() >= 2,
            Etape::Retoucher => {
                !(saisie.effacements.is_empty()
                    && saisie.tampons.is_empty()
                    && saisie.masques.is_empty())
            }
            Etape::Amenager => !saisie.objets.is_empty(),
            Etape::Presenter => false,
        }
    }

    /// Alertes non gardées des objets visibles.
    pub fn points_a_verifier(&self) -> usize {
        let affichage = self.affichage();
        let milieu = self
            .calcul()
            .and_then(|calcul| calcul.milieu(self.objets(), affichage.u_cm));
        let oppose = milieu.as_ref().map(|milieu| |s| milieu.oppose(s));
        points_a_verifier(
            self.objets(),
            affichage.lieu,
            oppose.as_ref().map(|o| o as &dyn Fn(f64) -> f64),
            &self.dimensions_importees(),
        )
    }

    /// Les alertes de l'objet `rang`, gardées ou non.
    pub fn alertes_de_l_objet(&self, rang: usize) -> Vec<Alerte> {
        match self
            .objets()
            .get(rang)
            .map(|pose| (pose.objet, pose.visible))
        {
            Some((Objet::Panneau(panneau), _)) => self.alertes_de(&panneau),
            Some((Objet::Aplat(_), true)) => {
                aplat_sans_marquage(self.objets()).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Celles que l'utilisateur n'a pas gardées.
    pub fn alertes_a_voir(&self, rang: usize) -> Vec<Alerte> {
        let gardees = self.objets().get(rang).map(|pose| pose.gardees);
        let mut alertes = self.alertes_de_l_objet(rang);
        alertes.retain(|a| gardees.is_some_and(|g| !g.contient(a.regle)));
        alertes
    }

    /// Choisit le premier objet visible qui a un point à vérifier.
    pub fn voir_le_premier_point(&mut self) {
        let rang = (0..self.objets().len())
            .find(|&rang| self.objets()[rang].visible && !self.alertes_a_voir(rang).is_empty());
        if let Some(rang) = rang {
            self.choisir(rang);
        }
    }

    /// Garde l'objet malgré `regle` ; les autres règles qu'il ne suit pas se voient toujours.
    pub fn garder(&mut self, rang: usize, regle: Regle) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.gardees = pose.gardees.avec(regle);
            }
        });
    }

    /// Montre de nouveau les alertes gardées.
    pub fn revoir(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.gardees = Regles::default();
            }
        });
    }

    pub fn corriger(&mut self, rang: usize, panneau: Panneau) {
        self.changer(rang, Objet::Panneau(panneau));
    }

    /// Entrée, Échap, Suppr et Ctrl+D de la simulation. Une touche qui sert ici est consommée : Échap ne quitte alors pas le plein
    /// écran. `saisie` : un champ ou un menu a le clavier.
    pub fn clavier(&mut self, ui: &Ui, saisie: bool) {
        // Un champ quitté par Entrée ou Échap a déjà perdu le focus : la touche était pour lui
        let id = Id::unique("simulation : un champ avait la main");
        let avait = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let a = ui.ctx().text_edit_focused();
        ui.data_mut(|d| d.insert_temp(id, a));
        if saisie || a || avait || self.catalogue_ouvert() || Popup::is_any_open(ui.ctx()) {
            return;
        }
        let appuyee = |touche| ui.input_mut(|i| i.consume_key(Modifiers::NONE, touche));
        if self.trace_en_cours() {
            if appuyee(Key::Enter) {
                self.terminer();
            } else if appuyee(Key::Escape) {
                self.abandonner();
            }
        } else if let Some(rang) = self.objet_en_page() {
            if appuyee(Key::Delete) {
                self.supprimer(rang);
            } else if appuyee(Key::Escape) {
                // Échap renonce d'abord au clic attendu, sans quitter la page
                if self.attend_le_pied().is_some() {
                    self.pied_attendu = None;
                } else {
                    self.deselectionner();
                }
            } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
                self.dupliquer(rang);
            }
        }
    }
}

#[cfg(test)]
mod tests;
