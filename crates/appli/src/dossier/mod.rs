// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dossier de travail : mesures, simulation, couche SIG, favoris et photo ouverte dans un seul fichier `.visura`, à
//! enregistrer puis à rouvrir, sur ce poste ou sur un autre, en choisissant ce qui est repris.

#[cfg(windows)]
mod association;
pub mod fenetre;
pub mod format;
pub mod passage;

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::Context;
use geo::departements::Departement;
use interface::tache::Tache;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::FileDialog;

use crate::boite::boite_infos::Onglet;
use crate::enregistrer_sous::{dossier_propose, enregistrer_sous, nom_du_fichier};
use crate::favoris::cap_de_la_vision;
use crate::horloge::DateHeure;
use crate::mesures::releve::OutilPhoto;
use crate::{Visura, horloge};
use fenetre::{Choix, Partie, Reponse, TravailEnCours};
use format::{AEnregistrer, Dossier, Vue};
use passage::Reception;

pub const EXTENSION: &str = "visura";
/// Délai avant de regarder à nouveau si le dossier suivant peut s'ouvrir.
const ATTENTE: Duration = Duration::from_millis(500);

/// Fin d'une opération sur un fichier.
enum Fin {
    Enregistre(PathBuf),
    Lu(PathBuf, Box<Dossier>),
}

/// Ce que l'onglet « Application » montre du dossier de travail.
#[derive(Clone, Copy, Default)]
pub struct EtatDuDossier<'a> {
    /// Pourquoi chaque bouton est grisé ; `None` s'il peut servir.
    pub enregistrement_interdit: Option<&'static str>,
    pub ouverture_interdite: Option<&'static str>,
    pub message: Option<&'a str>,
    /// Un double-clic sur un dossier ouvre ce programme ; `None` si cela ne se règle pas ici.
    pub associe: Option<bool>,
}

/// Opération en cours, choix proposé et dernier message.
#[derive(Default)]
pub struct DossierDeTravail {
    /// Rend `None` si l'utilisateur a annulé.
    tache: Option<Tache<Result<Option<Fin>, String>>>,
    choix: Option<Choix>,
    message: Option<String>,
    /// Le message dit un échec que l'utilisateur n'a pas encore sous les yeux.
    echec_a_montrer: bool,
    /// Dernier dossier enregistré, ou repris en entier : le prochain enregistrement propose de le remplacer.
    dernier: Option<PathBuf>,
    /// Dossiers passés par d'autres lancements.
    reception: Option<Reception>,
    /// Dossiers à ouvrir l'un après l'autre : déposés sur la fenêtre, donnés au lancement ou reçus.
    en_attente: VecDeque<PathBuf>,
    associe: Option<bool>,
}

impl DossierDeTravail {
    /// `premier` : dossier donné au lancement.
    pub fn new(reception: Option<Reception>, premier: Option<PathBuf>, contexte: &Context) -> Self {
        if let Some(reception) = &reception {
            reception.suivre(contexte);
        }
        Self {
            reception,
            en_attente: premier.into_iter().collect(),
            #[cfg(windows)]
            associe: Some(association::retrouver()),
            ..Self::default()
        }
    }

    /// Associe les fichiers `.visura` à ce programme, ou retire l'association.
    #[cfg(windows)]
    fn changer_l_association(&mut self, associer: bool) {
        match association::changer(associer) {
            Ok(()) => self.associe = Some(associer),
            Err(erreur) => self.message = Some(format!("Association impossible : {erreur}")),
        }
    }

    /// Met un dossier en attente ; il s'ouvre dès que rien d'autre n'est en cours.
    pub fn ajouter(&mut self, chemin: PathBuf) {
        self.en_attente.push_back(chemin);
    }

    /// Prochain dossier à lire, quand rien n'est en cours. `fenetre_occupee` : la fenêtre de choix ne peut pas s'ouvrir.
    fn prochain(&mut self, fenetre_occupee: bool) -> Option<PathBuf> {
        while let Some(chemin) = self.reception.as_ref().and_then(Reception::prendre) {
            self.ajouter(chemin);
        }
        if fenetre_occupee || self.tache.is_some() || self.choix_ouvert() {
            return None;
        }
        self.en_attente.pop_front()
    }

    pub fn choix_ouvert(&self) -> bool {
        self.choix.is_some()
    }

    pub fn nom_courant(&self) -> Option<String> {
        self.dernier.as_deref().map(nom_du_fichier)
    }

    pub fn occupe(&self, fiches_occupees: bool) -> bool {
        self.tache.is_some() || fiches_occupees
    }

    /// `fiches_occupees` : des fiches PDF capturent la fenêtre, qui ne doit pas changer.
    pub fn etat(&self, rien_a_enregistrer: bool, fiches_occupees: bool) -> EtatDuDossier<'_> {
        let occupe = if self.tache.is_some() {
            Some("Un dossier est déjà en cours d'enregistrement ou de lecture")
        } else {
            fiches_occupees.then_some("Des fiches PDF sont en préparation")
        };
        EtatDuDossier {
            enregistrement_interdit: occupe.or(rien_a_enregistrer.then_some(
                "Rien à enregistrer : ni mesure, ni simulation, ni couche SIG, ni favori, ni photo ouverte",
            )),
            ouverture_interdite: occupe,
            message: self.message.as_deref(),
            associe: self.associe,
        }
    }

    fn lancer(
        &mut self,
        contexte: &Context,
        operation: impl FnOnce() -> Result<Option<Fin>, String> + Send + 'static,
    ) {
        if self.tache.is_none() {
            self.message = None;
            self.tache = Some(Tache::lancer(contexte, operation));
        }
    }

    /// Demande où enregistrer le dossier, puis l'écrit, sur un fil de fond.
    fn enregistrer(
        &mut self,
        contexte: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
        contenu: AEnregistrer,
    ) {
        let date = horloge::maintenant();
        let mut dialogue = dialogue(fenetre)
            .set_title("Enregistrer le dossier de travail")
            .set_file_name(self.nom_propose(date));
        if let Some(dossier) = self.dernier.as_deref().and_then(Path::parent) {
            dialogue = dialogue.set_directory(dossier);
        }
        self.lancer(contexte, move || {
            enregistrer_sous(dialogue, EXTENSION, || contenu.ecrire(date))
                .map(|chemin| chemin.map(Fin::Enregistre))
                .map_err(|erreur| format!("Enregistrement impossible : {erreur}"))
        });
    }

    /// Écrit directement le dossier dans `chemin`, sans fenêtre de choix, sur un fil de fond.
    fn enregistrer_direct(&mut self, contexte: &Context, chemin: PathBuf, contenu: AEnregistrer) {
        let date = horloge::maintenant();
        self.lancer(contexte, move || {
            let octets = contenu
                .ecrire(date)
                .map_err(|erreur| format!("Enregistrement impossible : {erreur}"))?;
            services::fichier::ecrire_atomique(&chemin, &octets)
                .map_err(|erreur| format!("Enregistrement impossible : {erreur}"))?;
            Ok(Some(Fin::Enregistre(chemin)))
        });
    }

    /// Nom du dernier dossier ; sans lui, `dossier-AAAA-MM-JJ.visura`.
    fn nom_propose(&self, [annee, mois, jour, ..]: DateHeure) -> String {
        match &self.dernier {
            Some(chemin) => nom_du_fichier(chemin),
            None => format!("dossier-{annee:04}-{mois:02}-{jour:02}.{EXTENSION}"),
        }
    }

    /// Demande quel dossier ouvrir, puis le lit, sur un fil de fond.
    fn ouvrir(&mut self, contexte: &Context, fenetre: &(impl HasWindowHandle + HasDisplayHandle)) {
        let dialogue = dialogue(fenetre).set_title("Ouvrir un dossier de travail");
        self.lancer(contexte, move || {
            dialogue.pick_file().map(lire_le_fichier).transpose()
        });
    }

    fn lire(&mut self, contexte: &Context, chemin: PathBuf) {
        self.lancer(contexte, move || lire_le_fichier(chemin).map(Some));
    }

    /// Relève la fin de l'opération ; rend le dossier lu et son chemin.
    fn relever(&mut self) -> Option<(PathBuf, Dossier)> {
        let tache = self.tache.as_mut()?;
        let fin = match tache.relever() {
            Some(fin) => fin,
            None if tache.en_cours() => return None,
            // Le fil a paniqué avant de répondre : plus rien à attendre.
            None => Err("L'opération sur le dossier s'est interrompue".to_owned()),
        };
        self.tache = None;
        match fin {
            Ok(Some(Fin::Lu(chemin, dossier))) => return Some((chemin, *dossier)),
            Ok(Some(Fin::Enregistre(chemin))) => {
                self.message = Some(format!("Dossier enregistré : {}", nom_du_fichier(&chemin)));
                self.dernier = Some(chemin);
            }
            Ok(None) => {}
            Err(erreur) => self.echouer(erreur),
        }
        None
    }

    fn echouer(&mut self, erreur: String) {
        self.message = Some(erreur);
        self.echec_a_montrer = true;
    }
}

fn dialogue(fenetre: &(impl HasWindowHandle + HasDisplayHandle)) -> FileDialog {
    let dialogue = FileDialog::new()
        .add_filter("Dossier de travail", &[EXTENSION])
        .set_parent(fenetre);
    match dossier_propose() {
        Some(dossier) => dialogue.set_directory(dossier),
        None => dialogue,
    }
}

fn lire_le_fichier(chemin: PathBuf) -> Result<Fin, String> {
    fs::read_to_string(&chemin)
        .map_err(|erreur| erreur.to_string())
        .and_then(|texte| Dossier::lire(&texte))
        .map_err(|erreur| format!("« {} » ne s'ouvre pas : {erreur}", nom_du_fichier(&chemin)))
        .map(|dossier| Fin::Lu(chemin, Box::new(dossier)))
}

pub fn est_un_dossier(chemin: &Path) -> bool {
    chemin
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

impl Visura {
    pub(crate) fn rien_a_enregistrer(&self) -> bool {
        self.photo.is_none()
            && self.favoris.liste.vide()
            && self.sig.couche().is_none()
            && self.hauteur.mesures.nombre_total() == 0
            && self.hauteur.mesures.recalages().est_vide()
            && self.hauteur.simulation.rien_a_garder()
    }

    fn preparer_le_dossier(&mut self) -> Option<AEnregistrer> {
        self.sig.appliquer_saisie();
        self.boite
            .terminer_les_renommages(&mut self.hauteur.mesures, &mut self.favoris.liste);
        let mesures = match self.hauteur.a_garder() {
            Ok(mesures) => mesures,
            Err(erreur) => {
                self.dossier
                    .echouer(format!("Enregistrement impossible : {erreur}"));
                return None;
            }
        };
        let simulation = match self.hauteur.simulation.a_garder() {
            Ok(simulation) => simulation,
            Err(erreur) => {
                self.dossier
                    .echouer(format!("Enregistrement impossible : {erreur}"));
                return None;
            }
        };
        Some(AEnregistrer {
            vue: self.vue_a_garder(),
            favoris: self.favoris.liste.clone(),
            mesures,
            couche: self.sig.couche_a_garder(),
            simulation,
        })
    }

    pub(crate) fn enregistrer_le_dossier(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.rien_a_enregistrer() || self.dossier.occupe(self.fiches_sig.est_occupee()) {
            return;
        }
        if let Some(contenu) = self.preparer_le_dossier() {
            self.dossier.enregistrer(contexte, cadre, contenu);
        }
    }

    pub(crate) fn enregistrer_le_dossier_rapide(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
    ) {
        if self.rien_a_enregistrer() || self.dossier.occupe(self.fiches_sig.est_occupee()) {
            return;
        }
        let Some(contenu) = self.preparer_le_dossier() else {
            return;
        };
        if let Some(chemin) = self.dossier.dernier.clone() {
            self.dossier.enregistrer_direct(contexte, chemin, contenu);
        } else {
            self.dossier.enregistrer(contexte, cadre, contenu);
        }
    }

    #[cfg(windows)]
    pub(crate) fn associer_les_dossiers(&mut self, associer: bool) {
        self.dossier.changer_l_association(associer);
    }

    pub(crate) fn ouvrir_un_dossier(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.dossier.occupe(self.fiches_sig.est_occupee()) {
            return;
        }
        self.dossier.ouvrir(contexte, cadre);
    }

    /// Relève les opérations sur les dossiers ; un dossier lu ouvre la fenêtre de choix. Il attend la fermeture de
    /// l'écran d'accueil, et la fin des fiches PDF en préparation : la fenêtre entrerait dans leurs captures.
    pub(crate) fn relever_le_dossier(&mut self, contexte: &Context) {
        let fenetre_occupee = self.accueil_ouvert || self.fiches_sig.est_occupee();
        if let Some(chemin) = self.dossier.prochain(fenetre_occupee) {
            self.dossier.lire(contexte, chemin);
            self.boite.ouvrir(Onglet::Application);
        }
        if fenetre_occupee || !self.dossier.en_attente.is_empty() {
            // Sans geste de l'utilisateur, rien d'autre ne ferait reprendre la suite.
            contexte.request_repaint_after(ATTENTE);
        }
        if fenetre_occupee {
            return;
        }
        let Some((chemin, dossier)) = self.dossier.relever() else {
            return;
        };
        let en_cours = TravailEnCours {
            mesures: &self.hauteur,
            sig: &self.sig,
            couche_occupee: self.sig.en_cours_fichier(),
            favoris: &self.favoris.liste,
            filtres: &self.filtres,
        };
        match Choix::new(chemin, dossier, &en_cours) {
            Ok(choix) => self.dossier.choix = Some(choix),
            Err(message) => self.dossier.echouer(message),
        }
    }

    /// Un raccourci clavier agit sans l'onglet « Application » : son échec l'ouvre, hors du plein écran qui le cache.
    pub(crate) fn montrer_l_echec_du_dossier(&mut self, contexte: &Context) {
        if !std::mem::take(&mut self.dossier.echec_a_montrer) {
            return;
        }
        if self.affichage.plein_ecran() {
            self.affichage.basculer_le_plein_ecran(contexte);
        }
        self.boite.ouvrir(Onglet::Application);
    }

    /// Affiche la fenêtre de choix et reprend les parties cochées.
    pub(crate) fn proposer_le_dossier(&mut self, contexte: &Context) {
        let Some(choix) = &mut self.dossier.choix else {
            return;
        };
        match choix.afficher(contexte) {
            Reponse::EnAttente => {}
            Reponse::Annulee => self.dossier.choix = None,
            Reponse::Reprendre => {
                if let Some(choix) = self.dossier.choix.take() {
                    self.reprendre_le_dossier(contexte, choix);
                }
            }
        }
    }

    fn reprendre_le_dossier(&mut self, contexte: &Context, choix: Choix) {
        self.dossier.message = Some(choix.bilan());
        if choix.tout_est_repris() {
            self.dossier.dernier = Some(choix.chemin.clone());
        }
        let simulation_deja_la = choix.est_deja_la(Partie::Simulation);
        let [mesures, simulation, couche, favoris, vue] = [
            Partie::Mesures,
            Partie::Simulation,
            Partie::Couche,
            Partie::Favoris,
            Partie::Vue,
        ]
        .map(|partie| choix.est_reprise(partie));
        let dossier = choix.dossier;
        // La photo rouverte a sa simulation ici après la reprise : l'outil s'active
        let simulee = dossier.vue.as_ref().filter(|_| vue).and_then(|vue| {
            let gardee = dossier.simulation.as_ref()?.as_ref().ok()?;
            let ici = (simulation || simulation_deja_la) && gardee.contient(&vue.photo);
            ici.then(|| vue.photo.clone())
        });
        if let Some(Ok(gardees)) = dossier.mesures.filter(|_| mesures) {
            self.hauteur.ajouter_du_dossier(gardees);
        }
        if let Some(Ok(gardee)) = dossier.simulation.filter(|_| simulation) {
            self.hauteur.simulation.ajouter_du_dossier(gardee);
        }
        if let Some(Ok(gardee)) = dossier.couche.filter(|_| couche) {
            self.sig.reprendre_du_dossier(gardee);
        }
        if let Some(Ok(gardes)) = dossier.favoris.filter(|_| favoris) {
            self.favoris.liste.completer(gardes.liste().iter().cloned());
        }
        if let Some(vue) = dossier.vue.filter(|_| vue) {
            // La carte suit la photo rouverte, elle ne se cadre pas sur la couche.
            self.sig.prendre_emprise_a_cadrer();
            let affichee = self.photo.as_ref().map(|photo| photo.fiche.id.as_str());
            // Déjà affichée, la rouvrir remplacerait le cadrage rétabli par le cap du dossier
            if simulee.is_none() || affichee != Some(vue.photo.as_str()) {
                self.rouvrir_la_vue(contexte, &vue);
            }
        }
        if let Some(photo) = simulee {
            self.hauteur.choisir_l_outil(Some(OutilPhoto::Simulation));
            self.hauteur.simulation.retablir_le_cadrage(&photo);
        }
    }

    fn vue_a_garder(&self) -> Option<Vue> {
        self.photo.as_ref().map(|photo| Vue {
            photo: photo.fiche.id.clone(),
            cap: photo
                .fiche
                .cap
                .map(|_| cap_de_la_vision(photo.cap_regarde())),
            departement: self.filtres.departement.code.to_owned(),
            instance: self.filtres.instance.clone(),
        })
    }

    /// Rouvre la photo dans sa direction, après avoir rejoint son département et son instance.
    fn rouvrir_la_vue(&mut self, contexte: &Context, vue: &Vue) {
        if let Some(departement) = Departement::trouver(&vue.departement)
            && departement != self.filtres.departement
        {
            self.filtres.choisir_departement(departement);
            self.changer_de_departement(contexte);
        }
        let instance = self.filtres.instance_sure(vue.instance.as_deref());
        if instance != self.filtres.instance {
            self.filtres.instance = instance;
            self.appliquer_filtres(true);
        }
        self.aller_a(contexte, &vue.photo, vue.cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_boutons_sont_grises_pendant_une_operation_ou_sans_rien_a_enregistrer() {
        let mut dossier = DossierDeTravail::default();
        assert!(dossier.etat(false, false).enregistrement_interdit.is_none());
        let vide = dossier.etat(true, false);
        assert!(vide.enregistrement_interdit.is_some() && vide.ouverture_interdite.is_none());
        let fiches = dossier.etat(false, true);
        assert!(fiches.enregistrement_interdit.is_some() && fiches.ouverture_interdite.is_some());
        dossier.lancer(&Context::default(), || Ok(None));
        let occupe = dossier.etat(false, false);
        assert!(occupe.enregistrement_interdit.is_some() && occupe.ouverture_interdite.is_some());
    }

    #[test]
    fn le_nom_propose_est_celui_du_dernier_dossier() {
        let date = [2026, 1, 2, 3, 4, 5];
        let mut dossier = DossierDeTravail::default();
        assert_eq!(dossier.nom_propose(date), "dossier-2026-01-02.visura");
        dossier.dernier = Some("/a/ponts.visura".into());
        assert_eq!(dossier.nom_propose(date), "ponts.visura");
    }

    #[test]
    fn plusieurs_dossiers_s_ouvrent_l_un_apres_l_autre() {
        let mut dossier = DossierDeTravail::default();
        for chemin in ["/a.visura", "/b.visura"] {
            dossier.ajouter(chemin.into());
        }
        assert_eq!(dossier.prochain(true), None, "accueil ou fiches PDF");
        assert_eq!(dossier.prochain(false), Some("/a.visura".into()));
        dossier.lancer(&Context::default(), || Ok(None));
        assert_eq!(dossier.prochain(false), None, "une lecture est en cours");
        dossier.tache = None;
        assert_eq!(dossier.prochain(false), Some("/b.visura".into()));
    }

    /// Un fichier `.visura` déposé n'est pas une couche SIG.
    #[test]
    fn un_dossier_se_reconnait_a_son_extension() {
        assert!(est_un_dossier(Path::new("/a/ponts.VISURA")));
        assert!(!est_un_dossier(Path::new("/a/ponts.json")));
    }

    #[test]
    fn un_fichier_illisible_donne_un_message() {
        let chemin = std::env::temp_dir().join("visura-essai-dossier-absent.visura");
        let mut dossier = DossierDeTravail::default();
        dossier.lire(&Context::default(), chemin);
        while dossier.tache.is_some() {
            assert!(dossier.relever().is_none());
            std::thread::yield_now();
        }
        assert!(dossier.echec_a_montrer);
        let message = dossier.message.unwrap();
        assert!(message.starts_with("« visura-essai-dossier-absent.visura » ne s'ouvre pas : "));
    }

    #[test]
    fn nom_courant_et_occupation_suivent_l_etat_du_dossier() {
        let mut dossier = DossierDeTravail::default();
        assert_eq!(dossier.nom_courant(), None);
        assert!(!dossier.occupe(false));
        assert!(dossier.occupe(true));

        dossier.dernier = Some("/tmp/mon_projet.visura".into());
        assert_eq!(dossier.nom_courant().as_deref(), Some("mon_projet.visura"));

        dossier.lancer(&Context::default(), || Ok(None));
        assert!(dossier.occupe(false));
    }

    fn contenu_vide() -> AEnregistrer {
        AEnregistrer {
            vue: None,
            favoris: crate::favoris::Favoris::default(),
            mesures: Default::default(),
            couche: None,
            simulation: Default::default(),
        }
    }

    #[test]
    fn enregistrement_direct_ecrit_le_fichier_et_le_retient() {
        let chemin =
            std::env::temp_dir().join(format!("visura-essai-direct-{}.visura", std::process::id()));
        let _ = fs::remove_file(&chemin);
        let mut dossier = DossierDeTravail::default();
        dossier.enregistrer_direct(&Context::default(), chemin.clone(), contenu_vide());
        while dossier.tache.is_some() {
            assert!(dossier.relever().is_none());
            std::thread::yield_now();
        }
        assert!(chemin.exists());
        assert_eq!(dossier.dernier.as_deref(), Some(chemin.as_path()));
        assert_eq!(
            dossier.nom_courant().as_deref(),
            chemin.file_name().and_then(|n| n.to_str())
        );
        assert!(
            dossier
                .message
                .as_deref()
                .is_some_and(|m| m.starts_with("Dossier enregistré : "))
        );
        let _ = fs::remove_file(&chemin);
    }

    #[test]
    fn un_enregistrement_direct_qui_echoue_est_a_montrer() {
        let absent = std::env::temp_dir().join("visura-essai-absent/ponts.visura");
        let mut dossier = DossierDeTravail::default();
        dossier.enregistrer_direct(&Context::default(), absent, contenu_vide());
        while dossier.tache.is_some() {
            assert!(dossier.relever().is_none());
            std::thread::yield_now();
        }
        assert!(dossier.echec_a_montrer);
        assert!(
            dossier
                .message
                .is_some_and(|m| m.starts_with("Enregistrement impossible : "))
        );
    }
}
