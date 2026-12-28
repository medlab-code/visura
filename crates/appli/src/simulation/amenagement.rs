// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les objets posés sur la photo affichée, les réglages de leur affichage, et ce que la carte graphique doit peindre.

use std::sync::Arc;

use coeur::simulation::alertes::Lieu;
use coeur::simulation::objets::{Appui, Objet, ObjetPose};

use crate::photo::rendu_photo::Image;
use crate::simulation::calcul::Calcul;
use crate::simulation::rendu::SimulationAPoser;
use crate::simulation::{Pointage, Simulation};

/// Largeur (cm) de l'unité u au départ : la plus répandue (IISR 7e partie, § C).
const U_DE_DEPART: f64 = 5.0;
/// Abscisse (m) où une ligne reste en place quand on change ce d'où son décalage se compte : choix de Visura.
const REPERE_DU_PLACEMENT: f64 = 10.0;
/// Usure et éclaircissement à l'ombre au départ (0 à 1) : choix de Visura, un projet se montre presque
/// neuf.
const USURE_DE_DEPART: f32 = 0.15;
const ECLAIRCISSEMENT_DE_DEPART: f32 = 0.25;
/// Force des ombres portées et luminosité des panneaux au départ : choix de Visura.
const FORCE_DES_OMBRES_DE_DEPART: f32 = 0.5;
const LUMINOSITE_DE_DEPART: f32 = 1.0;
/// Recul (m) du bord de chaussée d'un panneau posé : IISR 1re partie, art. 8 i).
const RECUL_DE_POSE: f64 = 2.0;
/// Abscisse (m) d'un panneau posé : choix de Visura.
const ABSCISSE_DE_POSE: f64 = 15.0;
/// Écart (m) entre deux panneaux posés l'un après l'autre : choix de Visura.
const ECART_DE_POSE: f64 = 5.0;

/// Réglages communs à toutes les photos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affichage {
    /// Largeur de l'unité u (cm).
    pub u_cm: f64,
    /// Peinture neuve (0) à usagée (1).
    pub usure: f32,
    /// Part de l'ombre ôtée de la peinture (0 à 1).
    pub eclaircissement: f32,
    /// Lignes verte et bleue, traits en travers et points cliqués.
    pub reperes: bool,
    /// Marquage peint ; sans lui, la photo d'origine.
    pub projet_visible: bool,
    /// L'image, exports compris, tourne pour que la verticale y soit verticale.
    pub image_redressee: bool,
    /// Ombres portées des panneaux ; à éteindre par ciel couvert.
    pub ombres: bool,
    /// De 0 à 1.
    pub force_des_ombres: f32,
    pub luminosite_des_panneaux: f32,
    pub lieu: Lieu,
}

impl Default for Affichage {
    fn default() -> Self {
        Self {
            u_cm: U_DE_DEPART,
            usure: USURE_DE_DEPART,
            eclaircissement: ECLAIRCISSEMENT_DE_DEPART,
            reperes: true,
            projet_visible: true,
            image_redressee: true,
            ombres: true,
            force_des_ombres: FORCE_DES_OMBRES_DE_DEPART,
            luminosite_des_panneaux: LUMINOSITE_DE_DEPART,
            lieu: Lieu::default(),
        }
    }
}

/// Première abscisse, à partir de [`ABSCISSE_DE_POSE`], sans panneau du même côté : un nouveau panneau n'en cache pas un
/// autre.
fn place_libre(objets: &[ObjetPose], decalage: f64) -> f64 {
    let prises: Vec<f64> = objets
        .iter()
        .filter_map(|pose| match pose.objet {
            Objet::Panneau(panneau) if panneau.decalage * decalage > 0.0 => Some(panneau.abscisse),
            _ => None,
        })
        .collect();
    let mut place = ABSCISSE_DE_POSE;
    while prises
        .iter()
        .any(|&prise| (prise - place).abs() < ECART_DE_POSE / 2.0)
    {
        place += ECART_DE_POSE;
    }
    place
}

impl Simulation {
    /// La ligne de référence de la photo affichée est tracée : on peut y poser des objets.
    pub fn reference_connue(&self) -> bool {
        self.calcul()
            .is_some_and(|calcul| calcul.reference.is_some())
    }

    pub fn affichage(&self) -> Affichage {
        self.affichage
    }

    pub fn regler_l_affichage(&mut self, affichage: Affichage) {
        self.affichage = affichage;
        self.actualiser();
    }

    /// Rang de l'objet choisi sur la photo affichée.
    pub fn choisi(&self) -> Option<usize> {
        let etat = self.etat_affiche()?;
        etat.choisi.filter(|&rang| rang < etat.saisie.objets.len())
    }

    /// Objets de la photo affichée.
    pub fn objets(&self) -> &[ObjetPose] {
        self.etat_affiche()
            .map_or(&[], |etat| etat.saisie.objets.as_slice())
    }

    /// Pose un objet du côté de la chaussée, le choisit et fait porter les gestes sur l'aménagement.
    pub fn ajouter(&mut self, mut objet: Objet) {
        let Some(calcul) = self.calcul().filter(|calcul| calcul.reference.is_some()) else {
            return;
        };
        let cote = calcul.cote();
        let etendue = calcul.etendue();
        match &mut objet {
            // La bande se place d'elle-même du côté de la chaussée
            Objet::Bande(_) => {}
            // Au milieu, le décalage se compte depuis lui : rien à retourner
            Objet::Ligne(ligne) if ligne.appui == Appui::Milieu => {}
            Objet::Ligne(ligne) => ligne.decalage = cote * ligne.decalage.abs(),
            Objet::Marque(marque) => marque.decalage = cote * marque.decalage.abs(),
            // Sur l'accotement, de l'autre côté du bord cliqué que la chaussée
            Objet::Panneau(panneau) => {
                panneau.decalage = -cote * RECUL_DE_POSE;
                if let Some((premier, dernier)) = etendue {
                    let place = place_libre(self.objets(), panneau.decalage);
                    panneau.abscisse = place.max(premier).min(dernier);
                }
            }
        }
        self.modifier(|etat| {
            etat.saisie.objets.push(ObjetPose {
                objet,
                visible: true,
            });
            etat.choisi = Some(etat.saisie.objets.len() - 1);
            etat.pointage = Pointage::Objets;
        });
    }

    pub fn choisir(&mut self, rang: usize) {
        self.modifier(|etat| {
            etat.choisi = Some(rang);
            etat.pointage = Pointage::Objets;
        });
    }

    /// Compte le décalage de la ligne `rang` depuis `appui`, sans la déplacer au droit de [`REPERE_DU_PLACEMENT`].
    pub fn placer_depuis(&mut self, rang: usize, appui: Appui) {
        let Some(Objet::Ligne(mut ligne)) = self.objets().get(rang).map(|pose| pose.objet) else {
            return;
        };
        let milieu = self
            .calcul()
            .and_then(|calcul| calcul.milieu(self.objets(), self.affichage.u_cm));
        let Some(milieu) = milieu.filter(|_| ligne.appui != appui) else {
            return;
        };
        let place = milieu.decalage_de(&ligne, REPERE_DU_PLACEMENT);
        ligne.appui = appui;
        ligne.decalage = match appui {
            Appui::Bord => place,
            Appui::Milieu => place - milieu.a(REPERE_DU_PLACEMENT),
        };
        self.changer(rang, Objet::Ligne(ligne));
    }

    pub fn changer(&mut self, rang: usize, objet: Objet) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.objet = objet;
            }
        });
    }

    pub fn basculer_la_visibilite(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.visible = !pose.visible;
            }
        });
    }

    pub fn supprimer(&mut self, rang: usize) {
        self.modifier(|etat| {
            if rang >= etat.saisie.objets.len() {
                return;
            }
            etat.saisie.objets.remove(rang);
            etat.choisi = etat
                .choisi
                .filter(|&choisi| choisi != rang)
                .map(|choisi| choisi - usize::from(choisi > rang));
        });
    }

    /// La photo `photo` montre un marquage peint ou une ligne effacée.
    pub fn peint(&self, photo: &str) -> bool {
        self.affichage.projet_visible
            && self
                .calcul()
                .is_some_and(|c| c.entrees.photo == photo && montre_quelque_chose(c))
    }

    /// La simulation efface, peint ou dresse quelque chose sur la photo affichée, « Projet » coché ou non.
    pub fn retouche_la_photo(&self) -> bool {
        self.calcul().is_some_and(montre_quelque_chose)
    }

    /// Ce que la carte graphique doit dessiner sur la photo `photo`, dont `image` est la SD.
    pub fn simulation_a_poser(
        &mut self,
        photo: &str,
        image: Option<&Arc<Image>>,
    ) -> Option<SimulationAPoser> {
        let complete = self.simulation_complete(photo, image);
        complete.filter(|_| self.peint(photo))
    }

    /// Toute la simulation de la photo `photo`, même « Projet » décoché : ce que l'export montre.
    pub fn simulation_complete(
        &mut self,
        photo: &str,
        image: Option<&Arc<Image>>,
    ) -> Option<SimulationAPoser> {
        let saisie = self.saisie_de(photo)?;
        let (effacements, masques) = (saisie.effacements.clone(), saisie.masques.clone());
        let calcul = self.calcul.as_mut().filter(|c| c.entrees.photo == photo)?;
        // Même projet caché : les tracés des effacements en viennent
        calcul.effacer(&effacements, image);
        if !montre_quelque_chose(calcul) {
            return None;
        }
        let affichage = self.affichage;
        Some(SimulationAPoser {
            effacements: calcul.gomme().cloned(),
            peinture: calcul.peinture.clone(),
            panneaux: calcul.dresses.scene.clone(),
            importes: Arc::clone(&self.importes),
            force_des_ombres: affichage.force_des_ombres,
            luminosite_des_panneaux: affichage.luminosite_des_panneaux,
            masques: calcul.masquage(&masques),
            enrobe: calcul.enrobe(image),
            usure: affichage.usure,
            eclaircissement: affichage.eclaircissement,
            vehicule: calcul.vehicule(),
        })
    }
}

/// Il y a une ligne à effacer, de la peinture ou un panneau.
fn montre_quelque_chose(calcul: &Calcul) -> bool {
    calcul.peinture.is_some() || calcul.gomme().is_some() || calcul.dresses.scene.is_some()
}

#[cfg(test)]
mod tests {
    use coeur::simulation::objets::{BandeCyclable, Ligne, Marque, Panneau};

    use super::*;
    use crate::dessus::vue_dessus::EtatCalage;
    use crate::mesures::mesure_largeur::essais::{fiche, posee};
    use crate::simulation::essais::scene;

    fn bande() -> Objet {
        Objet::Bande(BandeCyclable::default())
    }

    #[test]
    fn la_peinture_suit_les_objets_la_photo_et_le_projet() {
        let (mut simulation, photo) = scene();
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
        simulation.ajouter(bande());
        assert_eq!(simulation.pointage(), Pointage::Objets);
        assert_eq!(simulation.choisi(), Some(0));
        let posee_une = simulation
            .simulation_a_poser(&photo.id, None)
            .expect("bande");
        let encore = simulation
            .simulation_a_poser(&photo.id, None)
            .expect("bande");
        assert!(posee_une == encore, "maillage gardé");
        assert!(simulation.simulation_a_poser("autre", None).is_none());

        simulation.basculer_la_visibilite(0);
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
        simulation.basculer_la_visibilite(0);
        let sans_projet = Affichage {
            projet_visible: false,
            ..simulation.affichage()
        };
        simulation.regler_l_affichage(sans_projet);
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
        simulation.regler_l_affichage(Affichage::default());

        let autre = fiche("b", 5.0);
        simulation.suivre(Some(&autre), Some(posee(&autre, 2.0, EtatCalage::Calee)));
        assert!(simulation.simulation_a_poser("b", None).is_none());
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
    }

    #[test]
    fn les_objets_se_posent_du_cote_de_la_chaussee_et_se_suppriment() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Ligne(Ligne::default()));
        simulation.ajouter(Objet::Marque(Marque::default()));
        // Le bord cliqué est à droite : la chaussée est à sa gauche
        for pose in simulation.objets() {
            let decalage = match pose.objet {
                Objet::Ligne(ligne) => ligne.decalage,
                Objet::Marque(marque) => marque.decalage,
                Objet::Bande(_) | Objet::Panneau(_) => continue,
            };
            assert!(decalage < 0.0, "{decalage}");
        }
        simulation.supprimer(0);
        assert_eq!(simulation.choisi(), Some(0));
        simulation.supprimer(0);
        assert_eq!(simulation.choisi(), None);
        assert!(simulation.objets().is_empty());
    }

    #[test]
    fn un_nouveau_panneau_n_en_cache_pas_un_autre() {
        let pose = |decalage, abscisse| ObjetPose {
            objet: Objet::Panneau(Panneau {
                decalage,
                abscisse,
                ..Panneau::default()
            }),
            visible: true,
        };
        assert_eq!(place_libre(&[], 2.0), 15.0);
        assert_eq!(place_libre(&[pose(2.0, 14.0), pose(3.5, 20.0)], 2.0), 25.0);
        assert_eq!(place_libre(&[pose(-9.0, 15.0)], 2.0), 15.0);
    }

    #[test]
    fn changer_d_appui_garde_la_ligne_a_sa_place() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Ligne(Ligne::default()));
        let place = |s: &Simulation| {
            let milieu = s.calcul().expect("calcul").milieu(s.objets(), 5.0);
            let Objet::Ligne(ligne) = s.objets()[0].objet else {
                panic!("une ligne");
            };
            milieu.expect("milieu").decalage_de(&ligne, 10.0)
        };
        let depart = place(&simulation);
        for appui in [Appui::Milieu, Appui::Bord] {
            simulation.placer_depuis(0, appui);
            assert!(matches!(simulation.objets()[0].objet, Objet::Ligne(l) if l.appui == appui));
            assert!((place(&simulation) - depart).abs() < 1e-9);
        }
    }

    #[test]
    fn un_effacement_se_pose_et_suit_le_projet() {
        let (mut simulation, photo) = scene();
        simulation.choisir_le_pointage(Pointage::Effacements);
        let sol = crate::simulation::essais::verite(simulation.posee().expect("posée").pose);
        for nord in [6.0, 30.0] {
            let point = coeur::repere::PointLocal { est: 0.0, nord };
            let direction = sol.direction_du_point(point).expect("direction");
            simulation.pointer(&photo.id, direction);
        }
        let pose = simulation
            .simulation_a_poser(&photo.id, None)
            .expect("effacement");
        assert!(pose.effacements.is_some() && pose.peinture.is_none());
        let encore = simulation
            .simulation_a_poser(&photo.id, None)
            .expect("effacement");
        assert!(pose == encore, "maillage gardé");
        assert!(simulation.peint(&photo.id));
        let cache = Affichage {
            projet_visible: false,
            ..simulation.affichage()
        };
        simulation.regler_l_affichage(cache);
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
        simulation.regler_l_affichage(Affichage::default());
        simulation.basculer_l_effacement(0);
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
    }

    #[test]
    fn une_saisie_sans_objets_se_relit() {
        let (simulation, _) = scene();
        let mut valeur = serde_json::to_value(simulation.saisie()).expect("écriture");
        for champ in ["objets", "effacements", "masques"] {
            valeur.as_object_mut().expect("objet").remove(champ);
        }
        let relue: crate::simulation::Saisie = serde_json::from_value(valeur).expect("lecture");
        assert!(relue.objets.is_empty() && relue.effacements.is_empty());
    }
}
