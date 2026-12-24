// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Objets que le relevé place dans la couche SIG (`mesures::releve`).

use std::collections::BTreeMap;

use coeur::calage::Calage;
use coeur::hauteur::Direction;
use coeur::sig::projection::{altitudes_lues, premiere_direction_sans_recalage};
use coeur::sig::{CoucheSig, Crs, Geometrie, PointGeo, Recalage, Valeur, est_uuid};
use coeur::vue::normaliser_angle;
use geo::geodesie::LonLat;
use services::panoramax::{Photo, distance_m};

use super::sig_gestes::GesteSig;
use super::{CoucheChargee, SessionSig};

/// Champs à remplir par l'utilisateur dans une couche de relevé neuve, gardés d'une couche et d'une séance à l'autre.
pub struct ChampsDuReleve(Vec<String>);

impl Default for ChampsDuReleve {
    fn default() -> Self {
        Self(["type", "commentaire"].map(str::to_owned).to_vec())
    }
}

impl ChampsDuReleve {
    /// Champs enregistrés par [`Self::en_json`] ; ceux de départ s'ils sont illisibles.
    pub fn depuis_json(texte: &str) -> Self {
        serde_json::from_str(texte).map(Self).unwrap_or_default()
    }

    pub fn en_json(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_default()
    }

    pub fn contient(&self, nom: &str) -> bool {
        self.0.iter().any(|champ| champ.eq_ignore_ascii_case(nom))
    }

    /// Reprend ou non le champ `nom` dans les prochaines couches.
    pub fn reprendre(&mut self, nom: &str, repris: bool) {
        if !repris {
            self.0.retain(|champ| !champ.eq_ignore_ascii_case(nom));
        } else if !self.contient(nom) && !est_remplie_par_le_releve(nom) {
            self.0.push(nom.to_owned());
        }
    }
}

/// Colonnes que le relevé remplit seul.
const COLONNES_REMPLIES: [&str; 9] = [
    "voie",
    "pr",
    "commune",
    "z_ngf",
    "incert_m",
    "nb_visees",
    "photos",
    "date_photo",
    "date_mesure",
];
/// Un objet déplacé de plus de cette distance (m) depuis le début d'une lecture n'est plus celui qu'elle décrit.
const DEPLACEMENT_MAX_M: f64 = 2.0;

/// La colonne `nom` se remplit seule.
pub fn est_remplie_par_le_releve(nom: &str) -> bool {
    COLONNES_REMPLIES.contains(&nom)
}

/// Ce que la couche chargée permet au relevé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtatCouche {
    /// Aucune couche : une couche de relevé est à créer.
    Absente,
    /// Une couche est chargée : à l'utilisateur de dire si les objets y vont.
    AChoisir,
    Prete,
}

/// Décalages (lacet, tangage, en radians) écrits par le relevé pour un objet, par photo.
pub type RecalagesEcrits = BTreeMap<String, [f64; 2]>;

/// Un objet visé dans une photo.
pub struct VueDeLObjet<'a> {
    pub photo: &'a Photo,
    /// Direction brute du pied visé.
    pub direction: Direction,
    pub hauteur_camera: f64,
    pub calage: &'a Calage,
}

/// Objet placé dans la couche et numéro du geste qui l'a placé.
pub struct Placement {
    pub objet: usize,
    pub geste: u64,
}

impl CoucheChargee {
    fn indice_de(&self, id: usize) -> Option<usize> {
        self.couche.objets.iter().position(|objet| objet.id == id)
    }

    fn remplir(&mut self, index: usize, valeurs: &[(&str, Valeur)]) {
        for (colonne, valeur) in valeurs {
            self.couche.assurer_colonne(colonne);
            self.couche.objets[index]
                .attributs
                .insert((*colonne).to_owned(), valeur.clone());
        }
        self.marquer_modifiee();
        self.recalculer();
    }

    fn deplacer(&mut self, index: usize, position: LonLat) {
        self.couche.objets[index].geometrie = Geometrie::Point(PointGeo {
            lon: position.lon,
            lat: position.lat,
            z: None,
        });
    }
}

impl SessionSig {
    pub fn etat_pour_le_releve(&self) -> EtatCouche {
        match &self.couche {
            None => EtatCouche::Absente,
            Some(couche) if couche.recoit_le_releve => EtatCouche::Prete,
            Some(_) => EtatCouche::AChoisir,
        }
    }

    /// Les objets relevés vont dans la couche chargée.
    pub fn recevoir_le_releve(&mut self) {
        if let Some(couche) = &mut self.couche {
            couche.recoit_le_releve = true;
            couche.visible = true;
        }
    }

    /// Remplace la couche chargée par une couche de relevé vide.
    pub fn creer_la_couche_du_releve(&mut self, nom: String) {
        let champs = self.champs_du_releve.0.clone();
        let etiquette = champs.first().cloned().unwrap_or_default();
        let remplies = COLONNES_REMPLIES.map(str::to_owned);
        let couche = CoucheSig {
            objets: Vec::new(),
            colonnes: champs.into_iter().chain(remplies).collect(),
            crs_origine: Crs::Wgs84,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };
        let mut chargee = CoucheChargee::nouvelle(couche, nom, None);
        chargee.style.etiquette_carte = etiquette;
        chargee.recalculer();
        self.remplacer_la_couche(chargee);
        self.message = None;
        self.recevoir_le_releve();
    }

    /// L'objet relevé `id` est dans la couche.
    pub fn a_l_objet(&self, id: usize) -> bool {
        self.couche
            .as_ref()
            .is_some_and(|couche| couche.recoit_le_releve && couche.indice_de(id).is_some())
    }

    /// Place l'objet `id`, ou un nouveau, en un geste annulable, et le sélectionne ; `None` sans couche.
    pub fn placer_du_releve(
        &mut self,
        id: Option<usize>,
        position: LonLat,
        valeurs: &[(&str, Valeur)],
    ) -> Option<Placement> {
        self.recalage_photo = None;
        let couche = self.couche.as_mut()?;
        couche.terminer_saisie();
        let connu = id.and_then(|id| couche.indice_de(id));
        let (index, geste) = match connu {
            Some(index) => (index, couche.retenir_objet(index)?),
            None => {
                let geste = GesteSig::retirer_le_prochain(&couche.couche);
                let geste = couche.historique.retenir(geste);
                (couche.couche.ajouter_point(position), geste)
            }
        };
        couche.deplacer(index, position);
        couche.objet_selectionne = Some(index);
        couche.remplir(index, valeurs);
        Some(Placement {
            objet: couche.couche.objets[index].id,
            geste,
        })
    }

    /// Affine la position de l'objet `id`, sans geste à annuler : une lecture est arrivée après la visée.
    pub fn deplacer_du_releve(&mut self, id: usize, position: LonLat) {
        if let Some(couche) = &mut self.couche
            && let Some(index) = couche.indice_de(id)
        {
            couche.deplacer(index, position);
            couche.marquer_modifiee();
            couche.recalculer();
        }
    }

    /// La colonne de l'objet `id` n'a pas encore de valeur.
    pub fn est_a_remplir(&self, id: usize, colonne: &str) -> bool {
        self.couche.as_ref().is_some_and(|couche| {
            let index = couche.indice_de(id);
            let objet = index.map(|index| &couche.couche.objets[index]);
            objet.is_some_and(|o| o.attributs.get(colonne).is_none_or(Valeur::est_vide))
        })
    }

    /// Remplit les colonnes `valeurs` de l'objet `id` s'il est toujours à `position`, sans geste à annuler.
    pub fn completer_du_releve(&mut self, id: usize, position: LonLat, valeurs: &[(&str, Valeur)]) {
        let Some(couche) = &mut self.couche else {
            return;
        };
        let Some(index) = couche.indice_de(id) else {
            return;
        };
        let a_sa_place = couche.couche.objets[index]
            .premier_sommet()
            .is_some_and(|p| distance_m(p.lon_lat(), position) <= DEPLACEMENT_MAX_M);
        if a_sa_place {
            couche.remplir(index, valeurs);
        }
    }

    /// Recale l'objet `id` dans la photo où il a été visé, pour qu'il s'y dessine au pied cliqué et non d'après le relief.
    /// Sans effet tant que l'altitude du sol n'est pas lue, ou si l'utilisateur l'a recalé depuis. `ecrits` : les recalages
    /// déjà faits ici pour cet objet.
    pub fn dessiner_au_pied_vise(
        &mut self,
        id: usize,
        vue: &VueDeLObjet,
        ecrits: &mut RecalagesEcrits,
    ) {
        let (Some(couche), Some(cap)) = (&mut self.couche, vue.photo.cap_de_mesure()) else {
            return;
        };
        let Some(index) = couche.indice_de(id) else {
            return;
        };
        let photo = vue.photo;
        let objet = &couche.couche.objets[index];
        let actuel = objet.recalages.get(&photo.id).map(|r| r.decalage);
        if actuel != ecrits.get(&photo.id).copied()
            || !altitudes_lues(objet, photo.position, &couche.altitudes_sol)
        {
            return;
        }
        let Some((lacet, tangage)) = premiere_direction_sans_recalage(
            objet,
            &photo.id,
            photo.position,
            cap,
            vue.hauteur_camera,
            vue.calage,
            &couche.altitudes_sol,
        ) else {
            return;
        };
        let decalage = [
            normaliser_angle((vue.direction.cap - cap).to_radians() - lacet),
            vue.direction.elevation.to_radians() - tangage,
        ];
        if actuel == Some(decalage) {
            return;
        }
        let recalage = Recalage {
            decalage,
            position: Some([photo.position.lon, photo.position.lat]),
            sequence: photo.sequence.clone().filter(|s| est_uuid(s)),
        };
        couche.couche.objets[index]
            .recalages
            .insert(photo.id.clone(), recalage);
        couche.marquer_modifiee();
        ecrits.insert(photo.id.clone(), decalage);
    }

    /// Altitude du sol déjà lue à `position`, pour les essais.
    #[cfg(test)]
    pub fn donner_l_altitude(&mut self, position: LonLat, altitude: f64) {
        if let Some(couche) = &mut self.couche {
            let cle = coeur::sig::projection::cle_sol(position.lon, position.lat);
            couche.altitudes_sol.insert(cle, Some(altitude));
        }
    }

    /// Ajoute un champ à la couche et aux prochaines couches de relevé ; faux si son nom est vide ou déjà pris.
    pub fn ajouter_un_champ(&mut self, nom: &str) -> bool {
        let nom = nom.trim();
        let Some(couche) = &mut self.couche else {
            return false;
        };
        let pris = |colonne: &String| colonne.eq_ignore_ascii_case(nom);
        if nom.is_empty() || couche.couche.colonnes.iter().any(pris) {
            return false;
        }
        couche.couche.ajouter_un_champ(nom);
        couche.marquer_modifiee();
        couche.recalculer();
        self.champs_du_releve.reprendre(nom, true);
        true
    }
}
