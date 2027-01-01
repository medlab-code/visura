// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les objets posés sur la photo affichée, les réglages de leur affichage, et ce que la carte graphique doit peindre.

use std::sync::Arc;

use coeur::simulation::alertes::{Lieu, Regle};
use coeur::simulation::objets::{Appui, Objet, ObjetPose};

use crate::photo::rendu_photo::Image;
use crate::simulation::calcul::Calcul;
use crate::simulation::etape::Etape;
use crate::simulation::gestes::Prise;
use crate::simulation::panneau_objet::correction_possible;
use crate::simulation::rendu::SimulationAPoser;
use crate::simulation::vues::Teintes;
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
    /// Bords et grille montrés à « Caler » ([`Simulation::reperes_de_la_route`]).
    pub reperes: bool,
    /// Marquage peint ; sans lui, la photo d'origine.
    pub projet_visible: bool,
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
            Objet::Panneau(panneau)
                if panneau.carrefour.is_none() && panneau.decalage * decalage > 0.0 =>
            {
                Some(panneau.abscisse)
            }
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

    /// Les teintes sont à la photo affichée, u et le lieu à son aménagement ; le reste est commun à la séance.
    pub fn regler_l_affichage(&mut self, affichage: Affichage) {
        let ancien = self.affichage;
        let teintes = Teintes::de(affichage) != Teintes::de(ancien);
        let amenagement = (affichage.u_cm, affichage.lieu) != (ancien.u_cm, ancien.lieu);
        let photo = self.affichee.as_ref().map(|a| a.photo.clone());
        // Avant de changer l'affichage : une photo jamais touchée part des teintes montrées
        if let Some(photo) = photo.as_deref().filter(|_| teintes) {
            self.toucher(photo).teintes = Teintes::de(affichage);
            self.annulation.noter_un_changement();
        }
        self.affichage = affichage;
        let a_reecrire = photo.filter(|_| {
            amenagement && self.etat_affiche().is_some_and(|e| e.amenagement.is_some())
        });
        if let Some(photo) = a_reecrire {
            self.reecrire_l_amenagement(&photo);
            self.annulation.noter_un_changement();
        }
        self.actualiser();
    }

    /// Côté de la chaussée par rapport à la ligne de référence : −1 à gauche (le cas courant), +1 à droite.
    pub fn cote_de_la_chaussee(&self) -> f64 {
        self.calcul().map_or(-1.0, Calcul::cote)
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
        let Some(calcul) = self.calcul() else {
            return;
        };
        if calcul.reference.is_none() {
            // Sans bord de route, seul un panneau se pose, au carrefour
            if let Objet::Panneau(panneau) = objet {
                self.ajouter_au_carrefour(panneau);
            }
            return;
        }
        let cote = calcul.cote();
        let etendue = calcul.etendue();
        let bande = self.objets().iter().find_map(|pose| match pose.objet {
            Objet::Bande(bande) if pose.visible => Some(bande),
            _ => None,
        });
        match &mut objet {
            // La bande se place d'elle-même du côté de la chaussée
            Objet::Bande(_) => {}
            // Au milieu, le décalage se compte depuis lui : rien à retourner
            Objet::Ligne(ligne) if ligne.appui == Appui::Milieu => {}
            Objet::Ligne(ligne) => ligne.decalage = cote * ligne.decalage.abs(),
            Objet::Marque(marque) => marque.decalage = cote * marque.decalage.abs(),
            // Sous la bande cyclable s'il y en a une, contre le bord côté chaussée
            Objet::Aplat(aplat) => {
                if let Some(bande) = bande {
                    aplat.largeur = bande.largeur;
                    (aplat.debut, aplat.fin) = (bande.debut, bande.fin);
                }
                aplat.decalage = cote * aplat.largeur / 2.0;
            }
            // Sur l'accotement, de l'autre côté du bord cliqué que la chaussée
            Objet::Panneau(panneau) => {
                panneau.decalage = -cote * RECUL_DE_POSE;
                if let Some((premier, dernier)) = etendue {
                    let place = place_libre(self.objets(), panneau.decalage);
                    panneau.abscisse = place.max(premier).min(dernier);
                }
            }
        }
        self.poser(objet);
        self.ecarter_un_grand_panneau(self.objets().len() - 1);
    }

    /// Ajoute `objet` tel qu'il est et le choisit.
    pub(super) fn poser(&mut self, objet: Objet) {
        let objet = self.normaliser_objet(objet);
        self.modifier(|etat| {
            etat.saisie.objets.push(ObjetPose {
                objet,
                visible: true,
                gardees: Default::default(),
            });
            etat.choisi = Some(etat.saisie.objets.len() - 1);
            etat.etape = Etape::Amenager;
            etat.pointage = Pointage::Objets;
        });
    }

    /// Un panneau large, juste posé, déborderait vers la chaussée : il se met d'emblée à la distance que l'alerte
    /// conseillerait.
    fn ecarter_un_grand_panneau(&mut self, rang: usize) {
        // Au carrefour, aucun bord de chaussée dont s'écarter
        if matches!(self.objets().get(rang).map(|p| p.objet), Some(Objet::Panneau(p)) if p.carrefour.is_some())
        {
            return;
        }
        let ecarte = self
            .alertes_a_voir(rang)
            .iter()
            .filter(|a| a.regle == Regle::PanneauTropPres)
            .find_map(|a| correction_possible(self, rang, a));
        if let Some((_, panneau)) = ecarte {
            self.changer(rang, Objet::Panneau(panneau));
        }
    }

    pub fn choisir(&mut self, rang: usize) {
        self.pied_attendu = None;
        self.montrer_le_projet_pour(Etape::Amenager);
        self.modifier(|etat| {
            etat.choisi = Some(rang);
            etat.etape = Etape::Amenager;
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
        let objet = self.normaliser_objet(objet);
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.objet = objet;
            }
        });
    }

    fn normaliser_objet(&self, mut objet: Objet) -> Objet {
        if let Objet::Panneau(panneau) = &mut objet {
            let supports = self.supports_importes();
            panneau.normaliser_section(&supports);
        }
        objet
    }

    pub(super) fn normaliser_sections_panneaux(&mut self) {
        let supports = self.supports_importes();
        for amenagement in self.amenagements.values_mut() {
            for pose in &mut amenagement.objets {
                if let Objet::Panneau(panneau) = &mut pose.objet {
                    panneau.normaliser_section(&supports);
                }
            }
        }
        for etat in self.photos.values_mut() {
            for pose in &mut etat.saisie.objets {
                if let Objet::Panneau(panneau) = &mut pose.objet {
                    panneau.normaliser_section(&supports);
                }
            }
        }
    }

    pub fn basculer_la_visibilite(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.visible = !pose.visible;
            }
        });
    }

    pub fn supprimer(&mut self, rang: usize) {
        // Les rangs des objets suivants changent : le geste en cours tiendrait un autre objet
        if matches!(self.prise, Prise::Tenue { .. }) {
            self.prise = Prise::Abandonnee;
        }
        self.brouillons.clear();
        self.pied_attendu = None;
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

    /// La photo `photo` montre un marquage peint, une ligne effacée ou un objet ôté.
    pub fn peint(&self, photo: &str) -> bool {
        self.affichage.projet_visible
            && !self.avant_tenu
            && self.calcul().is_some_and(|c| {
                c.entrees.photo == photo
                    && (montre_quelque_chose(c) || !self.retraits.pieces().is_empty())
            })
    }

    /// La simulation ôte, efface, peint ou dresse quelque chose sur la photo affichée, « Projet » coché ou non.
    #[cfg(test)]
    pub fn retouche_la_photo(&self) -> bool {
        self.calcul().is_some_and(|c| {
            montre_quelque_chose(c)
                || !self.retraits.pieces().is_empty()
                || self.retraits.en_attente()
        })
    }

    /// Ce que la carte graphique doit dessiner sur la photo `photo`, dont `image` est la SD.
    pub fn simulation_a_poser(
        &mut self,
        photo: &str,
        image: Option<&Arc<Image>>,
    ) -> Option<SimulationAPoser> {
        let complete = self.simulation_complete(photo, image);
        let volet = self.volet.coupe;
        complete
            .filter(|_| self.peint(photo))
            .map(|pose| SimulationAPoser { volet, ..pose })
    }

    /// Places du panorama de la photo `photo` que copient ses tampons, aucune si elle n'est pas calculée.
    pub fn places_copiees(&self, photo: &str) -> &[(f64, f64)] {
        let calcul = self.calcul.as_ref().filter(|c| c.entrees.photo == photo);
        calcul.map_or(&[], Calcul::places_copiees)
    }

    /// Toute la simulation de la photo `photo`, même « Projet » décoché : ce que l'export montre.
    pub fn simulation_complete(
        &mut self,
        photo: &str,
        image: Option<&Arc<Image>>,
    ) -> Option<SimulationAPoser> {
        let saisie = self.saisie_de(photo)?;
        let (effacements, masques) = (saisie.effacements.clone(), saisie.masques.clone());
        let tampons = saisie.tampons.clone();
        let remplaces = self.remplaces(&effacements, &tampons, image.is_some());
        let pieces = self.retraits.pieces();
        let calcul = self.calcul.as_mut().filter(|c| c.entrees.photo == photo)?;
        // Même projet caché : les tracés des effacements en viennent
        calcul.effacer(&effacements, image, &remplaces.effacements);
        calcul.tamponner(&tampons, image, &remplaces.tampons);
        if !montre_quelque_chose(calcul) && pieces.is_empty() {
            return None;
        }
        let affichage = self.affichage;
        Some(SimulationAPoser {
            pieces,
            tampons: calcul.tamponnage().cloned(),
            effacements: calcul.gomme().cloned(),
            effacements_sous_le_vehicule: calcul.gomme_sous_le_vehicule().cloned(),
            peinture: calcul.peinture.clone(),
            panneaux: calcul.dresses.scene.clone(),
            importes: Arc::clone(&self.importes),
            force_des_ombres: affichage.force_des_ombres,
            luminosite_des_panneaux: affichage.luminosite_des_panneaux,
            masques: calcul.masquage(&masques),
            enrobe: calcul.enrobe(image),
            usure: affichage.usure,
            eclaircissement: affichage.eclaircissement,
            vehicule: calcul.coupe_du_vehicule(),
            volet: None,
        })
    }
}

/// Il y a un objet ôté, une ligne à effacer, de la peinture ou un panneau, outre les pièces rebouchées.
fn montre_quelque_chose(calcul: &Calcul) -> bool {
    calcul.tamponnage().is_some()
        || calcul.peinture.is_some()
        || calcul.gomme().is_some()
        || calcul.dresses.scene.is_some()
}

#[cfg(test)]
mod tests {
    use coeur::simulation::objets::{Aplat, BandeCyclable, Ligne, Marque, Panneau};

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
                Objet::Bande(_) | Objet::Panneau(_) | Objet::Aplat(_) => continue,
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
    fn un_aplat_reprend_la_bande_visible_ou_se_pose_contre_le_bord() {
        let pose_d_aplat = |simulation: &mut Simulation| {
            simulation.ajouter(Objet::Aplat(Aplat::default()));
            let rang = simulation.choisi().expect("choisi");
            let Objet::Aplat(aplat) = simulation.objets()[rang].objet else {
                panic!("un aplat");
            };
            aplat
        };
        let (mut simulation, _) = scene();
        // Le bord cliqué est à droite : la chaussée est à sa gauche
        let seul = pose_d_aplat(&mut simulation);
        assert_eq!((seul.largeur, seul.decalage), (1.5, -0.75));
        simulation.ajouter(Objet::Bande(BandeCyclable {
            largeur: 2.0,
            debut: Some(3.0),
            fin: Some(40.0),
            ..BandeCyclable::default()
        }));
        let sous = pose_d_aplat(&mut simulation);
        assert_eq!((sous.largeur, sous.decalage), (2.0, -1.0));
        assert_eq!((sous.debut, sous.fin), (Some(3.0), Some(40.0)));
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
            gardees: Default::default(),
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
