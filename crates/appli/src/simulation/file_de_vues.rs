// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La file des vues à enregistrer : ouvrir chacune, attendre qu'elle soit prête, la rendre, puis revenir à la vue de
//! départ. Aucune interface ici : l'application dit ce qu'elle voit à chaque image et exécute l'ordre rendu.

use std::time::{Duration, Instant};

/// Au-delà, une vue qui ne se charge pas est passée : choix de Visura.
pub const DELAI_D_UNE_VUE: Duration = Duration::from_secs(60);
/// Temps pendant lequel une vue doit rester prête : les demandes qui suivent son arrivée (haute définition,
/// rebouchages) sont alors parties.
const STABILITE: Duration = Duration::from_millis(600);
/// Attente au plus du confort (lieu pour le nom du fichier, véhicule masqué) : ensuite, on fait sans.
const DELAI_DU_CONFORT: Duration = Duration::from_secs(15);

/// Une vue à enregistrer : sa photo et son numéro dans le projet (à partir de 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Vue {
    pub photo: String,
    pub numero: usize,
}

/// Ce que l'application voit de la photo affichée.
#[derive(Clone, Debug, Default)]
pub struct Constat {
    pub affichee: String,
    /// Photo, haute définition, relief et calculs sont là.
    pub pret: bool,
    /// Le nom du fichier et le véhicule masqué aussi.
    pub confort: bool,
    /// La photo demandée ou affichée ne se chargera pas.
    pub erreur: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ordre {
    Ouvrir(String),
    Attendre,
    /// Rendre la vue affichée, puis appeler [`FileDeVues::rendue`] ou [`FileDeVues::echouer`].
    Rendre(Vue),
    Finir,
}

pub struct FileDeVues {
    depart: String,
    vues: Vec<Vue>,
    rang: usize,
    /// La photo en cours a été demandée.
    demandee: bool,
    /// Début de l'attente de la vue en cours, puis de la vue prête.
    depuis: Instant,
    pret_depuis: Option<Instant>,
    annulee: bool,
    retour: bool,
    echecs: Vec<(usize, String)>,
}

impl FileDeVues {
    /// La vue affichée, `depart`, passe en premier si elle est de la file : rien à attendre.
    pub fn nouvelle(depart: String, mut vues: Vec<Vue>, maintenant: Instant) -> Self {
        vues.sort_by_key(|vue| vue.photo != depart);
        Self {
            depart,
            vues,
            rang: 0,
            demandee: false,
            depuis: maintenant,
            pret_depuis: None,
            annulee: false,
            retour: false,
            echecs: Vec::new(),
        }
    }

    /// Ce qu'on en dit au pied du panneau : le numéro de la vue, comme dans le menu des vues, et le rang dans la file.
    pub fn avancement(&self) -> String {
        match self.vues.get(self.rang) {
            Some(vue) if !self.retour => format!(
                "Vue {} ({} sur {})…",
                vue.numero,
                self.rang + 1,
                self.vues.len()
            ),
            _ => "Retour à la vue de départ…".to_owned(),
        }
    }

    pub fn annuler(&mut self, maintenant: Instant) {
        if !self.annulee {
            self.annulee = true;
            self.commencer_le_retour(maintenant);
        }
    }

    pub fn annulee(&self) -> bool {
        self.annulee
    }

    /// La photo que la file veut voir à l'écran.
    pub fn cible(&self) -> &str {
        match self.vues.get(self.rang) {
            Some(vue) if !self.retour => &vue.photo,
            _ => &self.depart,
        }
    }

    /// Les vues passées : leur numéro et la raison.
    pub fn echecs(&self) -> &[(usize, String)] {
        &self.echecs
    }

    /// La vue rendue est en file d'écriture : à la suivante.
    pub fn rendue(&mut self, maintenant: Instant) {
        self.suivante(maintenant);
    }

    pub fn echouer(&mut self, raison: &str, maintenant: Instant) {
        if let Some(vue) = self.vues.get(self.rang) {
            self.echecs.push((vue.numero, raison.to_owned()));
        }
        self.suivante(maintenant);
    }

    fn suivante(&mut self, maintenant: Instant) {
        self.rang += 1;
        self.attendre_de_nouveau(maintenant);
    }

    fn attendre_de_nouveau(&mut self, maintenant: Instant) {
        self.demandee = false;
        self.depuis = maintenant;
        self.pret_depuis = None;
    }

    fn commencer_le_retour(&mut self, maintenant: Instant) {
        self.retour = true;
        self.attendre_de_nouveau(maintenant);
    }

    pub fn avancer(&mut self, constat: &Constat, maintenant: Instant) -> Ordre {
        if !self.retour && self.rang >= self.vues.len() {
            self.commencer_le_retour(maintenant);
        }
        let trop_long = maintenant.duration_since(self.depuis) >= DELAI_D_UNE_VUE;
        if self.retour {
            if constat.affichee == self.depart || (self.demandee && constat.erreur.is_some()) {
                return Ordre::Finir;
            }
            if !std::mem::replace(&mut self.demandee, true) {
                return Ordre::Ouvrir(self.depart.clone());
            }
            return if trop_long {
                Ordre::Finir
            } else {
                Ordre::Attendre
            };
        }
        let vue = self.vues[self.rang].clone();
        let ici = constat.affichee == vue.photo;
        if !ici && !std::mem::replace(&mut self.demandee, true) {
            return Ordre::Ouvrir(vue.photo);
        }
        if let Some(erreur) = constat.erreur.as_deref() {
            self.echouer(erreur, maintenant);
            return Ordre::Attendre;
        }
        if ici && constat.pret {
            let prete = *self.pret_depuis.get_or_insert(maintenant);
            let confort = constat.confort || maintenant.duration_since(prete) >= DELAI_DU_CONFORT;
            if confort && maintenant.duration_since(prete) >= STABILITE {
                return Ordre::Rendre(vue);
            }
        } else {
            self.pret_depuis = None;
        }
        if trop_long {
            self.echouer("chargement trop long", maintenant);
        }
        Ordre::Attendre
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vues() -> Vec<Vue> {
        ["a", "b", "c"]
            .iter()
            .enumerate()
            .map(|(rang, photo)| Vue {
                photo: (*photo).to_owned(),
                numero: rang + 1,
            })
            .collect()
    }

    fn constat(affichee: &str, pret: bool) -> Constat {
        Constat {
            affichee: affichee.to_owned(),
            pret,
            confort: true,
            erreur: None,
        }
    }

    /// Joue la file jusqu'au bout, les photos arrivant aussitôt ; rend les ordres donnés, sauf les attentes.
    fn jouer(file: &mut FileDeVues, depart: &str, mut a: Instant) -> Vec<Ordre> {
        let mut affichee = depart.to_owned();
        let mut ordres = Vec::new();
        for _ in 0..100 {
            a += STABILITE;
            let ordre = file.avancer(&constat(&affichee, true), a);
            match &ordre {
                Ordre::Attendre => continue,
                Ordre::Ouvrir(photo) => affichee.clone_from(photo),
                Ordre::Rendre(_) => file.rendue(a),
                Ordre::Finir => {
                    ordres.push(ordre);
                    return ordres;
                }
            }
            ordres.push(ordre);
        }
        panic!("la file ne finit pas : {ordres:?}");
    }

    fn rendre(photo: &str, numero: usize) -> Ordre {
        Ordre::Rendre(Vue {
            photo: photo.to_owned(),
            numero,
        })
    }

    fn ouvrir(photo: &str) -> Ordre {
        Ordre::Ouvrir(photo.to_owned())
    }

    #[test]
    fn la_vue_affichee_d_abord_puis_les_autres_et_retour() {
        let t = Instant::now();
        let mut file = FileDeVues::nouvelle("b".to_owned(), vues(), t);
        assert_eq!(file.avancement(), "Vue 2 (1 sur 3)…");
        let ordres = jouer(&mut file, "b", t);
        assert_eq!(
            ordres,
            [
                rendre("b", 2),
                ouvrir("a"),
                rendre("a", 1),
                ouvrir("c"),
                rendre("c", 3),
                ouvrir("b"),
                Ordre::Finir
            ]
        );
    }

    #[test]
    fn une_vue_prete_un_instant_attend_encore() {
        let t = Instant::now();
        let mut file = FileDeVues::nouvelle("a".to_owned(), vues(), t);
        assert_eq!(file.avancer(&constat("a", true), t), Ordre::Attendre);
        assert_eq!(file.avancer(&constat("a", false), t), Ordre::Attendre);
        let t = t + STABILITE;
        assert_eq!(file.avancer(&constat("a", true), t), Ordre::Attendre);
        assert_eq!(
            file.avancer(&constat("a", true), t + STABILITE),
            rendre("a", 1)
        );
    }

    #[test]
    fn sans_le_confort_on_attend_puis_on_fait_sans() {
        let t = Instant::now();
        let mut file = FileDeVues::nouvelle("a".to_owned(), vues(), t);
        let sans = Constat {
            confort: false,
            ..constat("a", true)
        };
        assert_eq!(file.avancer(&sans, t), Ordre::Attendre);
        assert_eq!(file.avancer(&sans, t + STABILITE), Ordre::Attendre);
        assert_eq!(file.avancer(&sans, t + DELAI_DU_CONFORT), rendre("a", 1));
    }

    #[test]
    fn une_vue_en_erreur_ou_trop_lente_est_passee_et_dite() {
        let t = Instant::now();
        let mut file = FileDeVues::nouvelle("a".to_owned(), vues(), t);
        file.rendue(t);
        assert_eq!(file.avancer(&constat("a", true), t), ouvrir("b"));
        let erreur = Constat {
            erreur: Some("photo introuvable".to_owned()),
            ..constat("a", true)
        };
        assert_eq!(file.avancer(&erreur, t), Ordre::Attendre);
        assert_eq!(file.avancer(&constat("a", true), t), ouvrir("c"));
        let tard = t + DELAI_D_UNE_VUE;
        assert_eq!(file.avancer(&constat("c", false), tard), Ordre::Attendre);
        assert_eq!(
            file.echecs(),
            [
                (2, "photo introuvable".to_owned()),
                (3, "chargement trop long".to_owned())
            ]
        );
        assert_eq!(file.avancer(&constat("c", false), tard), ouvrir("a"));
        assert_eq!(file.avancer(&constat("a", false), tard), Ordre::Finir);
    }

    #[test]
    fn annuler_revient_au_depart_sans_autre_rendu() {
        let t = Instant::now();
        let mut file = FileDeVues::nouvelle("a".to_owned(), vues(), t);
        file.rendue(t);
        assert_eq!(file.avancer(&constat("a", true), t), ouvrir("b"));
        file.annuler(t);
        assert!(file.annulee());
        assert_eq!(file.avancement(), "Retour à la vue de départ…");
        assert_eq!(file.avancer(&constat("b", true), t), ouvrir("a"));
        assert_eq!(file.avancer(&constat("a", true), t), Ordre::Finir);
    }
}
