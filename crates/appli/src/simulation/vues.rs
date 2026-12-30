// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Plusieurs photos d'un même aménagement. L'aménagement (objets, u, lieu) est gardé dans son repère ; chaque vue en a
//! la copie dans le sien (`coeur::simulation::repere_de_vue`), et ses teintes à elle.

use coeur::repere::vers_local;
use coeur::simulation::alertes::Lieu;
use coeur::simulation::objets::{Objet, ObjetPose};
use coeur::simulation::repere_de_vue::{ECART_ENTRE_BORDS_MAX, ecart_entre_bords, rattacher};
use coeur::vue::Vue;
use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::simulation::amenagement::Affichage;
use crate::simulation::etape::Etape;
use crate::simulation::{DECALAGE_MAX, EtatDeLaPhoto, Pointage, Simulation};

/// Distance (m) jusqu'où l'aménagement d'une autre photo est proposé : choix de Visura.
const PORTEE_DE_LA_REPRISE: f64 = 150.0;
/// Recalage (m) le plus grand le long de la route, dans un sens ou l'autre : l'erreur du GPS, largement.
pub const RECALAGE_MAX: f64 = 10.0;

/// Ce qui est partagé entre les vues ; les objets sont dans le repère de l'aménagement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Amenagement {
    pub objets: Vec<ObjetPose>,
    pub u_cm: f64,
    pub lieu: Lieu,
}

/// Les réglages d'affichage propres à une vue : ils suivent la lumière de sa photo.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Teintes {
    pub usure: f32,
    pub eclaircissement: f32,
    pub ombres: bool,
    pub force_des_ombres: f32,
    pub luminosite_des_panneaux: f32,
    pub image_redressee: bool,
}

impl Teintes {
    pub fn de(affichage: Affichage) -> Self {
        Self {
            usure: affichage.usure,
            eclaircissement: affichage.eclaircissement,
            ombres: affichage.ombres,
            force_des_ombres: affichage.force_des_ombres,
            luminosite_des_panneaux: affichage.luminosite_des_panneaux,
            image_redressee: affichage.image_redressee,
        }
    }

    pub fn poser(self, affichage: &mut Affichage) {
        affichage.usure = self.usure;
        affichage.eclaircissement = self.eclaircissement;
        affichage.ombres = self.ombres;
        affichage.force_des_ombres = self.force_des_ombres;
        affichage.luminosite_des_panneaux = self.luminosite_des_panneaux;
        affichage.image_redressee = self.image_redressee;
    }
}

impl Default for Teintes {
    fn default() -> Self {
        Self::de(Affichage::default())
    }
}

/// La direction regardée et le champ (radians) d'une vue, pour la retrouver.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CadrageDeVue {
    pub lacet: f64,
    pub tangage: f64,
    pub champ_vertical: f64,
}

/// Une autre photo, et sa distance (m).
#[derive(Clone, Debug, PartialEq)]
pub struct VueProche {
    pub photo: String,
    pub distance: f64,
}

fn distance_au_sol(a: LonLat, b: LonLat) -> f64 {
    let p = vers_local(b, a);
    p.est.hypot(p.nord)
}

impl Simulation {
    /// L'état de la photo `photo`, créé avec les teintes affichées s'il n'y en avait pas.
    pub(super) fn toucher(&mut self, photo: &str) -> &mut EtatDeLaPhoto {
        let teintes = Teintes::de(self.affichage);
        self.photos
            .entry(photo.to_owned())
            .or_insert_with(|| EtatDeLaPhoto::nouvelle(teintes))
    }

    pub(super) fn photo_affichee(&self) -> Option<String> {
        self.affichee.as_ref().map(|a| a.photo.clone())
    }

    /// Reprend les réglages de la photo qu'on affiche : ses teintes, u et le lieu de son aménagement.
    pub(super) fn charger_la_vue(&mut self) {
        let en_file = self.export.en_file();
        let Some(etat) = self
            .affichee
            .as_ref()
            .and_then(|a| self.photos.get_mut(&a.photo))
        else {
            return;
        };
        // La file des images reste à « Présenter » d'une vue à l'autre
        if en_file {
            etat.etape = Etape::Presenter;
            etat.choisi = None;
            etat.pointage = Pointage::Objets;
        }
        etat.teintes.poser(&mut self.affichage);
        if let Some(amenagement) = etat.amenagement.and_then(|id| self.amenagements.get(&id)) {
            self.affichage.u_cm = amenagement.u_cm;
            self.affichage.lieu = amenagement.lieu;
        }
    }

    /// Refait la copie, dans leur repère, des objets des vues de l'aménagement `id`, `sauf` celle d'où vient le
    /// changement.
    pub(super) fn recopier(&mut self, id: u32, sauf: Option<&str>) {
        let Some(amenagement) = self.amenagements.get(&id) else {
            return;
        };
        for (photo, etat) in &mut self.photos {
            if etat.amenagement != Some(id) || sauf == Some(photo.as_str()) {
                continue;
            }
            let repere = etat.repere;
            etat.saisie.objets = amenagement
                .objets
                .iter()
                .map(|&pose| repere.vers_la_vue(pose))
                .collect();
            etat.borner_les_choix();
        }
    }

    /// Réécrit l'aménagement de la photo `photo` depuis sa vue ; son premier objet lui en donne un.
    pub(super) fn reecrire_l_amenagement(&mut self, photo: &str) {
        let Some(etat) = self.photos.get_mut(photo) else {
            return;
        };
        let id = match etat.amenagement {
            Some(id) => id,
            None if etat.saisie.objets.is_empty() => return,
            None => {
                let id = self.prochain_amenagement;
                self.prochain_amenagement += 1;
                etat.amenagement = Some(id);
                id
            }
        };
        let repere = etat.repere;
        let objets = etat
            .saisie
            .objets
            .iter()
            .map(|&pose| repere.vers_l_amenagement(pose))
            .collect();
        let Affichage { u_cm, lieu, .. } = self.affichage;
        self.amenagements
            .insert(id, Amenagement { objets, u_cm, lieu });
        self.recopier(id, Some(photo));
    }

    /// L'aménagement de la photo affichée et le nombre de ses vues.
    fn partage(&self) -> Option<(u32, usize)> {
        let id = self.etat_affiche()?.amenagement?;
        let vues = self.photos.values().filter(|e| e.amenagement == Some(id));
        Some((id, vues.count()))
    }

    /// Les vues de l'aménagement de la photo affichée, elle comprise (distance 0), dans l'ordre de la route ; la
    /// distance le long de la route est positive devant.
    pub fn vues_de_l_amenagement(&self) -> Vec<VueProche> {
        let Some((etat, id)) = self
            .etat_affiche()
            .and_then(|etat| Some((etat, etat.amenagement?)))
        else {
            return Vec::new();
        };
        let ici = etat.repere;
        let mut vues: Vec<VueProche> = self
            .photos
            .iter()
            .filter(|(_, autre)| autre.amenagement == Some(id))
            .map(|(photo, autre)| VueProche {
                photo: photo.clone(),
                distance: ici.sens * (autre.repere.origine - ici.origine),
            })
            .collect();
        vues.sort_by(|a, b| {
            a.distance
                .total_cmp(&b.distance)
                .then_with(|| a.photo.cmp(&b.photo))
        });
        vues
    }

    /// La vue la plus proche dont la photo affichée, encore sans objet à elle, peut reprendre l'aménagement.
    pub fn proposition(&self) -> Option<VueProche> {
        let ici = self.photo_affichee()?;
        let position = self.posee()?.pose.position;
        let libre = self.objets().is_empty() && self.partage().is_none_or(|(_, vues)| vues < 2);
        if !libre {
            return None;
        }
        self.photos
            .iter()
            .filter(|(photo, etat)| {
                let amenagement = etat.amenagement.and_then(|id| self.amenagements.get(&id));
                **photo != ici
                    && !etat.reference.is_empty()
                    && amenagement.is_some_and(|a| !a.objets.is_empty())
            })
            .filter_map(|(photo, etat)| {
                Some(VueProche {
                    photo: photo.clone(),
                    distance: distance_au_sol(position, etat.position?),
                })
            })
            .filter(|vue| vue.distance <= PORTEE_DE_LA_REPRISE)
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// Rattache la photo affichée à l'aménagement de la photo `autre`.
    pub fn reprendre_l_amenagement(&mut self, autre: &str) {
        let Some((photo, pose)) = self.photo_affichee().zip(self.posee().map(|p| p.pose)) else {
            return;
        };
        let Some(source) = self.photos.get(autre) else {
            return;
        };
        let Some((id, position)) = source.amenagement.zip(source.position) else {
            return;
        };
        let Some(repere) = rattacher(
            &source.reference,
            source.repere,
            position,
            pose.position,
            pose.cap,
        ) else {
            return;
        };
        let relatif = repere.sens * source.repere.sens;
        let modulation = source.saisie.modulation;
        let decalage = relatif * source.saisie.decalage;
        // Une largeur mesurée l'emporte sur le décalage de contrôle, qui ne sert pas quand le bord opposé est cliqué
        let mesure = source
            .ecart_au_bord_oppose
            .map(|ecart| (relatif * ecart).clamp(-DECALAGE_MAX, DECALAGE_MAX));
        let etat = self.toucher(&photo);
        etat.amenagement = Some(id);
        etat.repere = repere;
        etat.origine_calculee = Some(repere.origine);
        etat.choisi = None;
        if etat.saisie.traits.is_empty() && etat.saisie.bord.is_empty() {
            etat.saisie.modulation = modulation;
            etat.saisie.decalage = decalage;
        }
        if let Some(mesure) = mesure.filter(|_| etat.saisie.bord_oppose.is_empty()) {
            etat.saisie.decalage = mesure;
        }
        self.recopier(id, None);
        self.apres_un_partage();
    }

    /// La photo affichée garde une copie des objets dans un aménagement à elle.
    pub fn detacher(&mut self) {
        let Some((id, _)) = self.partage().filter(|&(_, vues)| vues > 1) else {
            return;
        };
        let (Some(photo), Some(copie)) = (self.photo_affichee(), self.amenagements.get(&id)) else {
            return;
        };
        let copie = copie.clone();
        let nouveau = self.prochain_amenagement;
        self.prochain_amenagement += 1;
        self.amenagements.insert(nouveau, copie);
        let etat = self.toucher(&photo);
        etat.amenagement = Some(nouveau);
        etat.origine_calculee = None;
        self.apres_un_partage();
    }

    /// Recalage (m) en usage, positif quand les objets ont avancé dans cette vue ; `None` si la photo affichée n'est pas
    /// rattachée à une autre.
    pub fn recalage(&self) -> Option<f64> {
        self.partage().filter(|&(_, vues)| vues > 1)?;
        let etat = self.etat_affiche()?;
        Some(etat.repere.sens * (etat.origine_calculee? - etat.repere.origine))
    }

    /// Avance les objets de `metres` m dans cette vue, depuis la place que donnent les positions des photos.
    pub fn recaler(&mut self, metres: f64) {
        let Some((photo, (id, _))) = self.photo_affichee().zip(self.partage()) else {
            return;
        };
        let etat = self.toucher(&photo);
        let Some(calculee) = etat.origine_calculee else {
            return;
        };
        let metres = metres.clamp(-RECALAGE_MAX, RECALAGE_MAX);
        let origine = calculee - etat.repere.sens * metres;
        etat.repere.origine = (origine * 100.0).round() / 100.0;
        self.recopier(id, None);
        self.apres_un_partage();
    }

    fn apres_un_partage(&mut self) {
        self.annulation.noter_un_changement();
        self.charger_la_vue();
        self.actualiser();
    }

    /// Écart (m) entre le bord de cette vue et celui de la vue la plus proche, quand ce ne sont sans doute pas les mêmes.
    pub fn autre_bord_probable(&self) -> Option<f64> {
        let ici = self.photo_affichee()?;
        let reference = &self.etat_affiche()?.reference;
        let mut vues = self.vues_de_l_amenagement();
        vues.sort_by(|a, b| a.distance.abs().total_cmp(&b.distance.abs()));
        vues.iter()
            .filter(|vue| vue.photo != ici)
            .find_map(|vue| ecart_entre_bords(&self.photos.get(&vue.photo)?.reference, reference))
            .filter(|&ecart| ecart > ECART_ENTRE_BORDS_MAX)
    }

    /// Rien de cet objet n'est le long de la ligne de référence de la photo affichée.
    pub fn hors_de_cette_vue(&self, objet: &Objet) -> bool {
        self.calcul()
            .and_then(|calcul| calcul.etendue())
            .is_some_and(|(premier, dernier)| objet.hors_de(premier, dernier))
    }

    /// Demande l'ouverture de la photo d'une autre vue.
    pub fn demander_la_vue(&mut self, photo: &str) {
        self.vue_demandee = Some(photo.to_owned());
    }

    /// Le cadrage gardé de `photo` sera rétabli à son affichage.
    pub fn retablir_le_cadrage(&mut self, photo: &str) {
        self.cadrage_a_retablir = Some(photo.to_owned());
    }

    /// La photo à ouvrir, dont le cadrage sera rétabli à son arrivée.
    pub fn prendre_la_vue_demandee(&mut self) -> Option<String> {
        let photo = self.vue_demandee.take()?;
        self.cadrage_a_retablir = Some(photo.clone());
        Some(photo)
    }

    /// Rétablit le cadrage d'une vue qu'on vient d'ouvrir ; sinon retient, outil actif, celui de la photo affichée.
    pub fn suivre_le_cadrage(&mut self, photo: &str, vue: &mut Vue) {
        let arrivee = self.cadrage_a_retablir.as_deref() == Some(photo);
        if arrivee {
            self.cadrage_a_retablir = None;
        }
        // Ouvrir des vues pour les enregistrer ne change pas leur cadrage gardé
        let active = self.active && !self.export.en_file();
        let Some(etat) = self.photos.get_mut(photo) else {
            return;
        };
        if let Some(cadrage) = etat.cadrage.filter(|_| arrivee) {
            vue.lacet = cadrage.lacet;
            vue.tangage = cadrage.tangage;
            vue.champ_vertical = cadrage.champ_vertical;
        } else if active {
            etat.cadrage = Some(CadrageDeVue {
                lacet: vue.lacet,
                tangage: vue.tangage,
                champ_vertical: vue.champ_vertical,
            });
        }
    }
}

#[cfg(test)]
mod tests;
