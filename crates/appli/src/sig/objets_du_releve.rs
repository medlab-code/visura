// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Objets que le relevé place dans la couche SIG (`mesures::releve`).

use std::collections::HashMap;

use coeur::calage::Calage;
use coeur::hauteur::Direction;
use coeur::sig::projection::{PhotoDeProjection, altitudes_lues, premiere_direction_sans_recalage};
use coeur::sig::{CoucheSig, Crs, Geometrie, ObjetSig, PointGeo, Recalage, Valeur, est_uuid};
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
pub const DEPLACEMENT_MAX_M: f64 = 2.0;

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

/// Objet placé par le relevé : la couche où il est, et son numéro dans celle-ci.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjetReleve {
    couche: u64,
    id: usize,
}

/// Valeurs écrites par le relevé dans chaque objet (par son numéro) et chaque colonne. Toutes sont gardées, car annuler peut
/// rendre une ancienne.
#[derive(Default)]
pub struct ValeursEcrites(HashMap<(usize, String), Vec<Valeur>>);

impl ValeursEcrites {
    /// Le relevé peut remplir la colonne : elle est vide, ou garde une valeur de lui. Ce que l'utilisateur a saisi ou effacé
    /// ne change plus.
    fn permettent(&self, objet: &ObjetSig, colonne: &str) -> bool {
        let actuelle = objet.attributs.get(colonne).unwrap_or(&Valeur::Nulle);
        match self.0.get(&(objet.id, colonne.to_owned())) {
            Some(ecrites) => ecrites.contains(actuelle),
            None => actuelle.est_vide(),
        }
    }

    /// Remplit les colonnes permises ; vrai si l'objet a changé.
    fn remplir(&self, objet: &mut ObjetSig, valeurs: &[(&str, Valeur)]) -> bool {
        let mut change = false;
        for (colonne, valeur) in valeurs {
            let actuelle = objet.attributs.get(*colonne).unwrap_or(&Valeur::Nulle);
            if actuelle != valeur && self.permettent(objet, colonne) {
                objet
                    .attributs
                    .insert((*colonne).to_owned(), valeur.clone());
                change = true;
            }
        }
        change
    }

    fn noter(&mut self, id: usize, valeurs: &[(&str, Valeur)]) {
        for (colonne, valeur) in valeurs {
            let cle = (id, (*colonne).to_owned());
            // Une colonne laissée vide n'a pas été écrite.
            if valeur.est_vide() && !self.0.contains_key(&cle) {
                continue;
            }
            let ecrites = self.0.entry(cle).or_default();
            if !ecrites.contains(valeur) {
                ecrites.push(valeur.clone());
            }
        }
    }

    /// Oublie un objet supprimé, dont le numéro sert à un nouveau.
    fn oublier(&mut self, id: usize) {
        self.0.retain(|(objet, _), _| *objet != id);
    }
}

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
    pub objet: ObjetReleve,
    pub geste: u64,
}

impl CoucheChargee {
    fn indice_de(&self, objet: ObjetReleve) -> Option<usize> {
        let numero = (objet.couche == self.identite).then_some(objet.id)?;
        self.couche.objets.iter().position(|o| o.id == numero)
    }

    /// L'objet `id`, puis ses copies gardées pour annuler ou refaire.
    fn exemplaires(&mut self, id: usize) -> impl Iterator<Item = &mut ObjetSig> {
        let copies = self.historique.tous_mut();
        let copies = copies.filter_map(move |geste| geste.copie_de(id));
        let objets = self.couche.objets.iter_mut();
        objets.filter(move |objet| objet.id == id).chain(copies)
    }

    /// Écrit `valeurs`, et la `position` si elle est donnée, dans l'objet et dans celles de ses copies que `concerne` retient :
    /// annuler un autre geste ne les défait pas.
    fn ecrire_du_releve(
        &mut self,
        id: usize,
        concerne: impl Fn(&ObjetSig) -> bool,
        position: Option<LonLat>,
        valeurs: &[(&str, Valeur)],
    ) {
        let ecrites = std::mem::take(&mut self.valeurs_ecrites);
        let mut change = false;
        for objet in self.exemplaires(id).filter(|objet| concerne(objet)) {
            if let Some(position) = position {
                objet.geometrie = point(position);
                change = true;
            }
            change |= ecrites.remplir(objet, valeurs);
        }
        self.valeurs_ecrites = ecrites;
        if change {
            self.noter_les_valeurs(id, valeurs);
            self.marquer_modifiee();
            self.recalculer();
        }
    }

    /// Note que le relevé a écrit `valeurs` dans l'objet `id`, et ajoute à la couche les colonnes remplies.
    fn noter_les_valeurs(&mut self, id: usize, valeurs: &[(&str, Valeur)]) {
        self.valeurs_ecrites.noter(id, valeurs);
        for (colonne, _) in valeurs.iter().filter(|(_, valeur)| !valeur.est_vide()) {
            self.couche.assurer_colonne(colonne);
        }
    }
}

fn point(position: LonLat) -> Geometrie {
    Geometrie::Point(PointGeo {
        lon: position.lon,
        lat: position.lat,
        z: None,
    })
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

    /// L'objet relevé est dans la couche chargée.
    pub fn a_l_objet(&self, objet: ObjetReleve) -> bool {
        self.couche
            .as_ref()
            .is_some_and(|couche| couche.indice_de(objet).is_some())
    }

    /// L'objet relevé est dans la couche chargée, à cette `position` exacte.
    pub fn a_l_objet_en(&self, objet: ObjetReleve, position: LonLat) -> bool {
        self.couche.as_ref().is_some_and(|couche| {
            let index = couche.indice_de(objet);
            index.is_some_and(|index| couche.couche.objets[index].geometrie == point(position))
        })
    }

    /// La couche où est l'objet relevé, et son rang dans celle-ci.
    pub fn couche_de_l_objet(&mut self, objet: ObjetReleve) -> Option<(&mut CoucheChargee, usize)> {
        let couche = self.couche.as_mut()?;
        let index = couche.indice_de(objet)?;
        Some((couche, index))
    }

    /// Place l'objet déjà relevé `objet`, ou un nouveau, en un geste annulable, et le sélectionne ; `None` sans couche.
    pub fn placer_du_releve(
        &mut self,
        objet: Option<ObjetReleve>,
        position: LonLat,
        valeurs: &[(&str, Valeur)],
    ) -> Option<Placement> {
        self.recalage_photo = None;
        let couche = self.couche.as_mut()?;
        couche.terminer_saisie();
        let connu = objet.and_then(|objet| couche.indice_de(objet));
        let (index, geste) = match connu {
            Some(index) => (index, couche.retenir_objet(index)?),
            None => {
                let geste = GesteSig::retirer_le_prochain(&couche.couche);
                let geste = couche.historique.retenir(geste);
                let index = couche.couche.ajouter_point(position);
                let id = couche.couche.objets[index].id;
                couche.valeurs_ecrites.oublier(id);
                (index, geste)
            }
        };
        let objet = &mut couche.couche.objets[index];
        let id = objet.id;
        objet.geometrie = point(position);
        couche.valeurs_ecrites.remplir(objet, valeurs);
        couche.noter_les_valeurs(id, valeurs);
        couche.objet_selectionne = Some(index);
        couche.marquer_modifiee();
        couche.recalculer();
        let objet = ObjetReleve {
            couche: couche.identite,
            id,
        };
        Some(Placement { objet, geste })
    }

    /// Affine la place de l'objet et ce qui la qualifie, sans geste à annuler : une lecture est arrivée après la visée.
    pub fn affiner_du_releve(
        &mut self,
        objet: ObjetReleve,
        position: LonLat,
        valeurs: &[(&str, Valeur)],
    ) {
        let Some((couche, index)) = self.couche_de_l_objet(objet) else {
            return;
        };
        // Une copie placée ailleurs l'a été par d'autres visées.
        let avant = couche.couche.objets[index].geometrie.clone();
        let a_la_meme_place = |copie: &ObjetSig| copie.geometrie == avant;
        couche.ecrire_du_releve(objet.id, a_la_meme_place, Some(position), valeurs);
    }

    /// Remplit les colonnes `valeurs`, lues à `position`, de l'objet s'il y est toujours, sans geste à annuler.
    pub fn completer_du_releve(
        &mut self,
        objet: ObjetReleve,
        position: LonLat,
        valeurs: &[(&str, Valeur)],
    ) {
        // Supprimé, l'objet peut encore être rendu par « Annuler » : sa copie se remplit aussi.
        let couche = self.couche.as_mut();
        let Some(couche) = couche.filter(|couche| couche.identite == objet.couche) else {
            return;
        };
        let a_sa_place = |copie: &ObjetSig| {
            copie
                .premier_sommet()
                .is_some_and(|p| distance_m(p.lon_lat(), position) <= DEPLACEMENT_MAX_M)
        };
        couche.ecrire_du_releve(objet.id, a_sa_place, None, valeurs);
    }

    /// Recale l'objet dans la photo où il a été visé, pour qu'il s'y dessine au pied cliqué et non d'après le relief. Sans
    /// effet tant que l'altitude du sol n'est pas lue, ou si l'utilisateur l'y a recalé.
    pub fn dessiner_au_pied_vise(&mut self, objet: ObjetReleve, vue: &VueDeLObjet) {
        let photo = vue.photo;
        let Some(cap) = photo.cap_de_mesure() else {
            return;
        };
        let Some((couche, index)) = self.couche_de_l_objet(objet) else {
            return;
        };
        let releve = &couche.couche.objets[index];
        let actuel = releve.recalages.get(&photo.id).cloned();
        if actuel.as_ref().is_some_and(|r| !r.automatique)
            || !altitudes_lues(releve, photo.position, &couche.altitudes_sol)
        {
            return;
        }
        let Some((lacet, tangage)) = premiere_direction_sans_recalage(
            releve,
            &PhotoDeProjection {
                id: &photo.id,
                position: photo.position,
                cap,
                hauteur_camera: vue.hauteur_camera,
                calage: vue.calage,
                altitudes_sol: &couche.altitudes_sol,
            },
        ) else {
            return;
        };
        let recalage = Recalage {
            decalage: [
                normaliser_angle((vue.direction.cap - cap).to_radians() - lacet),
                vue.direction.elevation.to_radians() - tangage,
            ],
            position: Some([photo.position.lon, photo.position.lat]),
            sequence: photo.sequence.clone().filter(|s| est_uuid(s)),
            automatique: true,
        };
        if actuel.as_ref() == Some(&recalage) {
            return;
        }
        let geometrie = releve.geometrie.clone();
        for exemplaire in couche.exemplaires(objet.id) {
            let pareil = exemplaire.geometrie == geometrie
                && exemplaire.recalages.get(&photo.id) == actuel.as_ref();
            if pareil {
                exemplaire
                    .recalages
                    .insert(photo.id.clone(), recalage.clone());
            }
        }
        couche.marquer_modifiee();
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
        for geste in couche.historique.tous_mut() {
            geste.ajouter_un_champ(nom, &couche.couche);
        }
        couche.marquer_modifiee();
        couche.recalculer();
        self.champs_du_releve.reprendre(nom, true);
        true
    }
}
