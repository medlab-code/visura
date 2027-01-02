// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ajoute une simulation gardée à l'état : celle d'un dossier de travail, ou de la séance précédente. Une photo déjà
//! simulée est remplacée entièrement.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use coeur::simulation::objets::{Dessin, Objet};

use crate::simulation::etape::{Etape, tache_de_calage};
use crate::simulation::format::{Contenu, SimulationGardee, VueEcrite, rangs_des_dessins};
use crate::simulation::gestes::Prise;
use crate::simulation::import::DessinImporte;
use crate::simulation::{EtatDeLaPhoto, Pointage, Simulation};

/// Ce qui distingue la simulation d'une photo d'une autre : ni son cadrage, ni ce qui se recalcule de ses clics.
fn empreinte(contenu: &Contenu, vue: &VueEcrite) -> Option<String> {
    let amenagement = vue
        .amenagement
        .and_then(|rang| contenu.amenagements.get(rang))
        .filter(|amenagement| !amenagement.objets.is_empty());
    let mut objets: Vec<_> = amenagement.map_or_else(Vec::new, |a| {
        a.objets
            .iter()
            .map(|&pose| vue.repere.vers_la_vue(pose))
            .collect()
    });
    // Les rangs des dessins dépendent des autres photos : chacun est comparé en entier
    let mut dessins = Vec::new();
    for rang in rangs_des_dessins(&mut objets) {
        dessins.push(contenu.dessins.get(*rang as usize));
        *rang = dessins.len() as u32 - 1;
    }
    let reglages = amenagement.map(|a| (a.u_cm, a.lieu));
    serde_json::to_string(&(
        &vue.saisie,
        objets,
        reglages,
        dessins,
        vue.repere,
        vue.origine_calculee,
        vue.teintes,
    ))
    .ok()
}

fn empreintes(contenu: &Contenu) -> BTreeMap<&str, Option<String>> {
    contenu
        .vues
        .iter()
        .map(|vue| (vue.photo.as_str(), empreinte(contenu, vue)))
        .collect()
}

impl Simulation {
    /// Parmi les photos de `gardee` simulées ici : combien le sont à l'identique, et combien autrement.
    pub fn deja_simulees(&self, gardee: &SimulationGardee) -> (usize, usize) {
        let Some(ici) = self.contenu() else {
            return (0, 0);
        };
        let ici = empreintes(&ici);
        let mut nombres = (0, 0);
        for (photo, autre) in empreintes(&gardee.contenu) {
            match (ici.get(photo), autre) {
                (Some(Some(mienne)), Some(autre)) if *mienne == autre => nombres.0 += 1,
                (Some(_), _) => nombres.1 += 1,
                (None, _) => {}
            }
        }
        nombres
    }

    /// Ajoute la simulation d'un dossier de travail ; un seul geste, que Ctrl+Z annule.
    pub fn ajouter_du_dossier(&mut self, gardee: SimulationGardee) {
        self.noter_le_geste(false, true, Instant::now());
        self.integrer(gardee);
        self.annulation.noter_un_changement();
        self.noter_le_geste(false, true, Instant::now());
    }

    /// Le rang de ce dessin ici : celui qui a le même fichier, la même saisie et la même largeur, sinon un nouveau.
    pub(super) fn rang_du_dessin(&mut self, dessin: DessinImporte) -> u32 {
        let connu = self.importes.iter().position(|d| {
            d.sorte == dessin.sorte
                && d.octets == dessin.octets
                && d.compose == dessin.compose
                && d.taille == dessin.taille
        });
        let rang = connu.unwrap_or_else(|| {
            Arc::make_mut(&mut self.importes).push(dessin);
            self.importes.len() - 1
        });
        rang as u32
    }

    /// Libère l'image d'un dessin que plus rien ne porte ; son rang n'est pas repris.
    pub(super) fn oublier_l_image(&mut self, rang: u32) {
        if let Some(dessin) = Arc::make_mut(&mut self.importes).get_mut(rang as usize) {
            dessin.oublier_l_image();
            self.vignettes.oublier(Dessin::Importe(rang));
        }
    }

    /// Ajoute `gardee` à l'état, sous de nouveaux identifiants et rangs.
    pub(super) fn integrer(&mut self, gardee: SimulationGardee) {
        let SimulationGardee { contenu, dessins } = gardee;
        let rangs: Vec<u32> = dessins
            .into_iter()
            .map(|dessin| self.rang_du_dessin(dessin))
            .collect();
        let premier = self.prochain_amenagement;
        let supports = self.supports_importes();
        for mut amenagement in contenu.amenagements {
            for rang in rangs_des_dessins(&mut amenagement.objets) {
                // Les rangs ont été vérifiés à la lecture
                *rang = rangs[*rang as usize];
            }
            for pose in &mut amenagement.objets {
                if let Objet::Panneau(panneau) = &mut pose.objet {
                    panneau.normaliser_section(&supports);
                }
            }
            self.amenagements
                .insert(self.prochain_amenagement, amenagement);
            self.prochain_amenagement += 1;
        }
        for vue in contenu.vues {
            let amenagement = vue.amenagement.map(|rang| premier + rang as u32);
            let a_des_objets = amenagement
                .and_then(|id| self.amenagements.get(&id))
                .is_some_and(|a| !a.objets.is_empty());
            let mut saisie = vue.saisie;
            for pose in &mut saisie.objets {
                if let Objet::Panneau(panneau) = &mut pose.objet {
                    panneau.normaliser_section(&supports);
                }
            }
            let etape = Etape::de_depart(&saisie, a_des_objets);
            let mut etat = EtatDeLaPhoto {
                // Sur l'aménagement, un clic n'ajoute aucun point à ce qui est repris
                pointage: if a_des_objets || etape == Etape::Amenager {
                    Pointage::Objets
                } else {
                    tache_de_calage(&saisie, None)
                },
                etape,
                amenagement,
                repere: vue.repere,
                origine_calculee: vue.origine_calculee,
                position: vue.position,
                cap: vue.cap,
                reference: vue.reference,
                ecart_au_bord_oppose: vue.ecart_au_bord_oppose,
                teintes: vue.teintes,
                teintes_de_depart: vue.teintes_de_depart,
                cadrage: vue.cadrage,
                saisie,
                ..EtatDeLaPhoto::default()
            };
            etat.noter_le_depart();
            self.photos.insert(vue.photo, etat);
        }
        for id in premier..self.prochain_amenagement {
            self.recopier(id, None);
        }
        self.prise = Prise::default();
        self.charger_la_vue();
        self.actualiser();
    }
}
