// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! État du profil en travers : photos lues, lecture en cours et profil calculé de la photo affichée.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::dessus::profils::profil_de;
use coeur::precision::Resultat as Position;
use coeur::profil::{AnalyseFine, Profil, calculer};
use eframe::egui::Context;
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::Photo;

use super::analyse::{self, AvancementPartage, Bilan};
use super::coupe::{Coupe, Etendue};
use super::dessin::SceneGardee;
use super::export::ExportProfil;
use super::lecture::{self, Echec, Releve};
use super::preferences::Preferences;
use super::recalage::{Curseur, Recalage, Recalages, Reperes, curseurs};
use super::saisie::{Geste, Saisie};
use super::scene::{Resultat, Sujet};
use super::trace::{SurLaCarte, Trace};
use crate::mesures::mesure_hauteur::{Mesures, hauteur_camera};
use crate::mesures::preparation::Preparations;

/// Temps pendant lequel une nouvelle photo doit rester affichée avant la lecture de son terrain, fenêtre ouverte : une
/// navigation rapide ne lance aucune requête.
const ATTENTE_LECTURE: Duration = Duration::from_millis(800);
/// Photos dont le terrain lu est gardé en mémoire.
const RELEVES_GARDES: usize = 10;
/// Analyses fines du nuage gardées en mémoire.
const ANALYSES_GARDES: usize = 10;

/// Analyse fine du nuage d'une photo, gardée avec ce qu'elle a coûté au réseau.
pub struct AnalyseFaite {
    pub fine: AnalyseFine,
    pub bilan: Bilan,
}

/// Ce qu'une analyse fine rapporte : la valeur, ou la raison de l'échec.
type ResultatAnalyse = Result<(AnalyseFine, Bilan), String>;

/// Profil de la photo affichée, pour les préférences du moment.
pub struct Calcule {
    /// Ce dont il dépend.
    photo: String,
    preferences: Preferences,
    recalage: Recalage,
    pub profil: Profil,
    pub coupes: Vec<Coupe>,
    pub etendue: Etendue,
    pub trace: Trace,
    pub curseurs: Vec<Curseur>,
}

/// Point du graphique survolé.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Survol {
    /// Abscisse sur le travers de la photo (m), si le terrain y est lu.
    pub abscisse: Option<f64>,
    pub resultat: Option<Resultat>,
}

/// Où en est la photo affichée.
pub enum Etape<'a> {
    Lecture,
    Echec(&'a Echec),
    Pret(Sujet<'a>),
}

pub struct ProfilEnTravers {
    ouvert: bool,
    pub agrandi: bool,
    pub legende_ouverte: bool,
    pub preferences: Preferences,
    pub survol: Option<Survol>,
    pub scene: SceneGardee,
    /// Réglage en cours sur le graphique.
    pub saisie: Saisie,
    /// Photo affichée et instant à partir duquel la lire.
    affichee: Option<(String, Instant)>,
    lecture: Option<(String, Tache<Result<Releve, Echec>>)>,
    echec: Option<(String, Echec)>,
    /// Les plus récents à la fin.
    releves: VecDeque<Releve>,
    /// Analyse fine en cours : photo et tâche de fond.
    analyse: Option<(String, Tache<ResultatAnalyse>)>,
    /// Avancement de l'analyse en cours, partagé avec la tâche.
    avancement: AvancementPartage,
    /// Analyses fines faites, les plus récentes à la fin.
    analyses: VecDeque<(String, AnalyseFaite)>,
    /// Échec de la dernière analyse fine : photo et raison.
    echec_analyse: Option<(String, String)>,
    calcule: Option<Calcule>,
    version: u64,
    hauteur_camera: f64,
    /// Cette hauteur part du sol lu sous la photo, non de la route d'une campagne ou d'une séquence.
    hauteur_sur_le_sol_lu: bool,
    pub export: ExportProfil,
}

impl ProfilEnTravers {
    pub fn new(preferences: Preferences) -> Self {
        Self {
            ouvert: false,
            agrandi: false,
            legende_ouverte: false,
            preferences,
            survol: None,
            scene: SceneGardee::default(),
            saisie: Saisie::default(),
            affichee: None,
            lecture: None,
            echec: None,
            releves: VecDeque::new(),
            analyse: None,
            avancement: Arc::default(),
            analyses: VecDeque::new(),
            echec_analyse: None,
            calcule: None,
            version: 0,
            hauteur_camera: 0.0,
            hauteur_sur_le_sol_lu: false,
            export: ExportProfil::default(),
        }
    }

    pub fn ouvert(&self) -> bool {
        self.ouvert
    }

    /// Ouvre la fenêtre et lit aussitôt le terrain de `photo`, ou la ferme et abandonne la lecture.
    pub fn basculer(&mut self, photo: Option<&Photo>) {
        self.ouvert = !self.ouvert;
        self.lecture = None;
        self.survol = None;
        self.saisie = Saisie::default();
        self.echec = None;
        self.affichee = photo.map(|photo| (photo.id.clone(), Instant::now()));
    }

    /// Lance l'analyse fine du nuage LiDAR HD de la photo affichée ; faux sans profil prêt, si une
    /// analyse est déjà en cours ou déjà faite.
    pub fn lancer_analyse(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        id: &str,
    ) -> bool {
        let Some(releve) = self.releve(id) else {
            return false;
        };
        let Some(calcule) = self.calcule.as_ref().filter(|c| c.photo == id) else {
            return false;
        };
        let Some(coupe0) = calcule.coupes.iter().find(|c| c.le_long == 0.0) else {
            return false;
        };
        if self.analyse.is_some() || self.analyse_faite(id).is_some() {
            return false;
        }
        let (client, photo, lecture, coupe0) = (
            Arc::clone(client),
            releve.photo.clone(),
            releve.lecture.clone(),
            coupe0.clone(),
        );
        let avancement: AvancementPartage = Arc::default();
        self.avancement = Arc::clone(&avancement);
        self.echec_analyse = None;
        self.analyse = Some((
            id.to_owned(),
            Tache::lancer(contexte, move || {
                analyse::analyser(&client, &photo, &lecture, &coupe0, &avancement)
            }),
        ));
        true
    }

    /// Relance la lecture qui a échoué.
    pub fn reessayer(&mut self) {
        self.echec = None;
    }

    /// Coche ou décoche « Autoriser le profil sur les ponts ». Les relevés lus avec l'ancienne valeur ne valent
    /// plus rien : la route ne suit pas le même tronçon, ils sont relus.
    pub fn poser_ponts_autorises(&mut self, valeur: bool) {
        if self.preferences.ponts_autorises == valeur {
            return;
        }
        self.preferences.ponts_autorises = valeur;
        self.lecture = None;
        self.echec = None;
        self.affichee = None;
        self.releves.clear();
        self.analyse = None;
        self.avancement = Arc::default();
        self.echec_analyse = None;
        self.analyses.clear();
    }

    /// À chaque image : relève la lecture arrivée, lance celle de la photo affichée quand il est temps, et tient le profil
    /// calculé à jour. `tablier` : points du pont sous la photo, une fois lus. `en_lecture` : la
    /// séquence défile, aucune lecture n'est lancée.
    pub fn avancer(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        photo: Option<&Photo>,
        (preparations, recalages): (&mut Preparations, &Recalages),
        tablier: Option<&[[f64; 3]]>,
        en_lecture: bool,
    ) {
        self.export.relever();
        self.relever_analyse();
        self.relever(preparations);
        let Some(photo) = photo.filter(|_| self.ouvert) else {
            self.calcule = None;
            return;
        };
        if !en_lecture {
            self.lire_si_besoin(contexte, client, photo, preparations);
        }
        if let Some(points) = tablier
            && let Some(releve) = self.releves.iter_mut().find(|r| r.photo.id == photo.id)
            && releve.poser_le_tablier(points)
        {
            self.calcule = None;
        }
        self.hauteur_camera = hauteur_camera(preparations, photo);
        self.hauteur_sur_le_sol_lu = hauteur_sur_le_sol_lu(photo, preparations.precision(photo));
        self.calculer_si_besoin(&photo.id, &recalages.de(&photo.id));
    }

    /// Releve l'analyse fine arrivée, s'il y en a une.
    fn relever_analyse(&mut self) {
        let Some((id, tache)) = &mut self.analyse else {
            return;
        };
        let resultat = match tache.relever() {
            Some(resultat) => resultat,
            None if tache.en_cours() => return,
            None => Err("Le calcul de l'analyse fine a échoué".to_owned()),
        };
        let id = std::mem::take(id);
        self.analyse = None;
        self.avancement = Arc::default();
        match resultat {
            Ok((fine, bilan)) => {
                if self.analyses.len() >= ANALYSES_GARDES {
                    self.analyses.pop_front();
                }
                self.analyses.push_back((id, AnalyseFaite { fine, bilan }));
                // La scène se recompose avec le nuage.
                self.version += 1;
            }
            Err(erreur) => self.echec_analyse = Some((id, erreur)),
        }
    }

    /// Releve la lecture du terrain arrivée, s'il y en a une.
    fn relever(&mut self, preparations: &mut Preparations) {
        let Some((id, tache)) = &mut self.lecture else {
            return;
        };
        let resultat = match tache.relever() {
            Some(resultat) => resultat,
            None if tache.en_cours() => return,
            None => Err(Echec::definitif("Le calcul du profil a échoué")),
        };
        let id = std::mem::take(id);
        self.lecture = None;
        match resultat {
            Ok(releve) => {
                preparations.retenir_la_position(&releve.photo, &releve.position);
                if self.releves.len() >= RELEVES_GARDES {
                    self.releves.pop_front();
                }
                self.releves.push_back(releve);
            }
            Err(echec) => self.echec = Some((id, echec)),
        }
    }

    fn releve(&self, id: &str) -> Option<&Releve> {
        self.releves.iter().find(|r| r.photo.id == id)
    }

    /// Analyse fine faite d'une photo, les plus récentes gardées en mémoire.
    fn analyse_de(&self, id: &str) -> Option<&AnalyseFaite> {
        self.analyses
            .iter()
            .find(|(de, _)| de == id)
            .map(|(_, faite)| faite)
    }

    /// Analyse fine déjà faite pour cette photo : son bilan.
    pub fn analyse_faite(&self, id: &str) -> Option<&Bilan> {
        self.analyse_de(id).map(|faite| &faite.bilan)
    }

    /// Analyse fine en cours pour cette photo, avec son avancement partagé.
    pub fn analyse_en_cours(&self, id: &str) -> Option<&AvancementPartage> {
        let (de, _) = self.analyse.as_ref()?;
        (de == id).then_some(&self.avancement)
    }

    /// Une analyse fine est en cours, pour cette photo ou une autre : une seule à la fois.
    pub fn analyse_occupee(&self) -> bool {
        self.analyse.is_some()
    }

    /// Pourquoi l'analyse fine n'a pas abouti pour cette photo.
    pub fn echec_d_analyse(&self, id: &str) -> Option<&str> {
        let (de, erreur) = self.echec_analyse.as_ref()?;
        (de == id).then_some(erreur.as_str())
    }

    /// Points du sol lus dans le nuage par l'analyse fine d'une photo.
    pub fn points_du_sol(&self, id: &str) -> Option<usize> {
        self.analyse_de(id).map(|faite| faite.fine.points_sol)
    }

    fn lire_si_besoin(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        photo: &Photo,
        preparations: &Preparations,
    ) {
        let maintenant = Instant::now();
        let des = match &self.affichee {
            Some((id, des)) if *id == photo.id => *des,
            _ => {
                let des = maintenant + ATTENTE_LECTURE;
                self.affichee = Some((photo.id.clone(), des));
                des
            }
        };
        let concerne = |id: &String| *id == photo.id;
        let deja = self.releve(&photo.id).is_some()
            || self.lecture.as_ref().is_some_and(|(id, _)| concerne(id))
            || self.echec.as_ref().is_some_and(|(id, _)| concerne(id));
        if deja {
            return;
        }
        if let Some(reste) = des.checked_duration_since(maintenant)
            && !reste.is_zero()
        {
            contexte.request_repaint_after(reste);
            return;
        }
        let (client, a_lire) = (Arc::clone(client), photo.clone());
        let position = preparations.precision(photo).cloned();
        let ponts_autorises = self.preferences.ponts_autorises;
        self.echec = None;
        self.lecture = Some((
            photo.id.clone(),
            Tache::lancer(contexte, move || {
                lecture::lire(&client, a_lire, position, ponts_autorises)
            }),
        ));
    }

    fn calculer_si_besoin(&mut self, id: &str, recalage: &Recalage) {
        let a_jour = self.calcule.as_ref().is_some_and(|c| {
            c.photo == id && c.preferences == self.preferences && c.recalage == *recalage
        });
        if a_jour {
            return;
        }
        self.calcule = None;
        self.version += 1;
        let Some(releve) = self.releve(id) else {
            return;
        };
        self.calcule = calculer_le_releve(releve, &self.preferences, recalage);
        // L'échec gardé peut être celui d'une autre photo.
        let deja_dit = self.echec.as_ref().is_some_and(|(de, _)| de == id);
        if self.calcule.is_none() && !deja_dit {
            let echec = Echec::definitif("Pas d'altitude de l'IGN sous la route à cet endroit");
            self.echec = Some((id.to_owned(), echec));
        }
    }

    /// Où en est la photo `id` ; la lecture en attente compte comme en cours.
    pub fn etape(&self, id: &str) -> Etape<'_> {
        if let Some(sujet) = self.sujet(id) {
            return Etape::Pret(sujet);
        }
        match &self.echec {
            Some((de, echec)) if de == id => Etape::Echec(echec),
            _ => Etape::Lecture,
        }
    }

    fn sujet(&self, id: &str) -> Option<Sujet<'_>> {
        let calcule = self.calcule.as_ref().filter(|c| c.photo == id)?;
        let releve = self.releve(id)?;
        let coupe0 = calcule.coupes.iter().find(|c| c.le_long == 0.0);
        Some(Sujet {
            profil: &calcule.profil,
            coupes: &calcule.coupes,
            etendue: &calcule.etendue,
            origine: releve.lecture.origine,
            hauteur_camera: if self.hauteur_sur_le_sol_lu {
                hauteur_sur_le_tablier(self.hauteur_camera, coupe0)
            } else {
                self.hauteur_camera
            },
            carrefour: releve.route.carrefour_proche(),
            abords_de_pont: releve.route.abords_de_pont,
            sur_un_pont: releve.sur_un_pont,
            nuage: self.analyse_de(id).map(|faite| &faite.fine),
            preferences: &calcule.preferences,
            recalage: &calcule.recalage,
        })
    }

    /// Curseurs du profil calculé.
    pub fn curseurs(&self) -> &[Curseur] {
        self.calcule.as_ref().map_or(&[], |c| &c.curseurs)
    }

    /// Applique un geste de la carte ou du graphique à la photo dont le profil est affiché ; il s'annule avec les mesures.
    pub fn regler(&self, geste: Geste, mesures: &mut Mesures) {
        let Some(calcule) = &self.calcule else { return };
        let Some(sujet) = self.sujet(&calcule.photo) else {
            return;
        };
        if let Some(recalage) = sujet.reperes().poser(geste.poignee, geste.abscisse) {
            mesures.recaler_le_profil(&calcule.photo, recalage, geste.numero);
        }
    }

    /// Numéro du profil calculé, pour ne recomposer son graphique que s'il change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Nom de la route de la photo `id`, d'après la BD TOPO.
    pub fn nom_de_la_route(&self, id: &str) -> Option<&str> {
        self.releve(id)?.route.nom.as_deref()
    }

    /// La photo `id` est-elle posée sur un pont ? `None` tant que rien de lu ne le dit : ni relevé (option
    /// « Autoriser le profil sur les ponts »), ni échec de lecture (tablier détecté malgré l'option décochée).
    pub fn sur_un_pont(&self, id: &str) -> Option<bool> {
        if let Some(releve) = self.releve(id) {
            return Some(releve.sur_un_pont);
        }
        self.echec
            .as_ref()
            .filter(|(de, _)| de == id)
            .map(|(_, echec)| echec.sur_un_pont)
    }

    /// Tracé de la carte : le profil calculé, fenêtre ouverte, et le point survolé sur le graphique.
    pub fn sur_la_carte(&self) -> Option<SurLaCarte<'_>> {
        Some(SurLaCarte {
            trace: &self.calcule.as_ref()?.trace,
            curseurs: self.curseurs(),
            survol: self.survol.and_then(|s| s.abscisse),
        })
    }
}

/// La hauteur de la caméra vient-elle de cette seule photo ? Celle d'une campagne ou d'une séquence, comme la hauteur
/// supposée, part de la route, même sur un pont.
fn hauteur_sur_le_sol_lu(photo: &Photo, position: Option<&Position>) -> bool {
    let campagne = profil_de(
        &photo.fournisseurs,
        photo.sequence.as_deref(),
        photo.date.as_deref(),
    );
    campagne.is_none()
        && position.is_some_and(|r| r.hauteur_camera.is_some() && r.nombre_photos == 0)
}

/// Hauteur de la caméra au-dessus de la plateforme dessinée, quand elle est mesurée au-dessus du sol lu sous la photo.
/// Sur un tablier, ce sol est le fond franchi : remontée à l'altitude du tablier, sans jamais passer sous un demi-mètre.
fn hauteur_sur_le_tablier(hauteur: f64, coupe: Option<&Coupe>) -> f64 {
    let Some(coupe) = coupe else {
        return hauteur;
    };
    let Some(tablier) = coupe.tablier else {
        return hauteur;
    };
    let Some(fond) = coupe.altitude(0.0) else {
        return hauteur;
    };
    (hauteur - (tablier - fond)).max(0.5)
}

/// Profil d'un relevé ; `None` sans terrain sous la photo. L'étendue vient du profil automatique avec tous ses travers.
pub fn calculer_le_releve(
    releve: &Releve,
    preferences: &Preferences,
    recalage: &Recalage,
) -> Option<Calcule> {
    let zone = preferences.zone;
    let complet = Preferences {
        zone,
        ..Preferences::default()
    };
    let automatique = calculer(
        &releve.lecture,
        &releve.terrain,
        &complet.reglages(),
        &releve.route,
        &releve.eau,
        releve.pont(),
    )?;
    let etendue = Etendue::new(&Coupe::toutes(&automatique), zone)?;
    let profil = calculer(
        &releve.lecture,
        &releve.terrain,
        &recalage.reglages(preferences),
        &releve.route,
        &releve.eau,
        releve.pont(),
    )?;
    let coupes = Coupe::toutes(&profil);
    let trace = Trace::new(releve, &profil, &coupes, &etendue, preferences);
    let reperes = Reperes {
        profil: &profil,
        coupes: &coupes,
        recalage,
    };
    let curseurs = curseurs(
        &reperes,
        preferences,
        releve.lecture.origine,
        releve.sur_un_pont,
    );
    Some(Calcule {
        photo: releve.photo.id.clone(),
        preferences: preferences.clone(),
        recalage: *recalage,
        profil,
        coupes,
        etendue,
        trace,
        curseurs,
    })
}

#[cfg(test)]
impl ProfilEnTravers {
    /// Essais : fenêtre ouverte sur un profil déjà calculé, et identifiant de sa photo.
    pub fn pret(preferences: Preferences) -> (Self, String) {
        let releve = super::essais::releve_en_remblai();
        let photo = releve.photo.clone();
        let mut profil = Self::new(preferences);
        profil.releves.push_back(releve);
        profil.basculer(Some(&photo));
        profil.calculer_si_besoin(&photo.id, &Recalage::default());
        (profil, photo.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::releve_en_remblai;
    use coeur::profil::ParCote;

    fn avec_releve() -> ProfilEnTravers {
        let mut profil = ProfilEnTravers::new(Preferences::default());
        profil.releves.push_back(releve_en_remblai());
        profil
    }

    #[test]
    fn un_profil_deja_lu_se_calcule_sans_requete_et_suit_la_reglette() {
        let mut etat = avec_releve();
        let photo = releve_en_remblai().photo;
        etat.basculer(Some(&photo));
        etat.calculer_si_besoin(&photo.id, &Recalage::default());
        let premiere = etat.version();
        etat.calculer_si_besoin(&photo.id, &Recalage::default());
        assert_eq!(etat.version(), premiere, "rien n'a changé");
        let Etape::Pret(sujet) = etat.etape(&photo.id) else {
            panic!("profil attendu");
        };
        let portee = sujet.etendue.droite - sujet.etendue.gauche;
        assert!((portee - 20.0).abs() < 1e-9);
        etat.preferences.zone = 20.0;
        etat.calculer_si_besoin(&photo.id, &Recalage::default());
        let Etape::Pret(sujet) = etat.etape(&photo.id) else {
            panic!("profil attendu");
        };
        assert!((sujet.etendue.droite - sujet.etendue.gauche - 40.0).abs() < 1e-9);
        assert!(etat.sur_la_carte().is_some());
    }

    #[test]
    fn une_autre_photo_n_affiche_pas_le_profil_de_la_precedente() {
        let mut etat = avec_releve();
        let photo = releve_en_remblai().photo;
        etat.basculer(Some(&photo));
        etat.calculer_si_besoin(&photo.id, &Recalage::default());
        etat.calculer_si_besoin("autre", &Recalage::default());
        assert!(matches!(etat.etape("autre"), Etape::Lecture));
        assert!(etat.sur_la_carte().is_none());
    }

    #[test]
    fn un_echec_vaut_pour_sa_photo_et_se_relance() {
        let mut etat = ProfilEnTravers::new(Preferences::default());
        etat.echec = Some(("a".to_owned(), Echec::definitif("pas de route")));
        assert!(matches!(etat.etape("a"), Etape::Echec(_)));
        assert!(matches!(etat.etape("b"), Etape::Lecture));
        etat.reessayer();
        assert!(matches!(etat.etape("a"), Etape::Lecture));
    }

    /// Le terrain gardé d'une photo ne donne pas de profil, juste après l'échec d'une autre.
    #[test]
    fn l_echec_d_une_autre_photo_ne_cache_pas_celui_de_celle_ci() {
        let mut releve = releve_en_remblai();
        releve.terrain.lidar_hd.fill(None);
        let id = releve.photo.id.clone();
        let mut etat = ProfilEnTravers::new(Preferences::default());
        etat.releves.push_back(releve);
        etat.echec = Some(("autre".to_owned(), Echec::definitif("pas de route")));
        etat.calculer_si_besoin(&id, &Recalage::default());
        assert!(matches!(etat.etape(&id), Etape::Echec(_)));
    }

    /// Le tablier est détecté pour sa photo : dans le relevé lu avec l'option « Autoriser le profil sur les
    /// ponts », ou dans l'échec de la lecture quand elle est refusée sans l'option. Rien de lu : `None`.
    #[test]
    fn le_tablier_est_detecte_dans_le_releve_ou_l_echec() {
        let mut etat = ProfilEnTravers::new(Preferences::default());
        etat.releves
            .push_back(crate::profil::essais::releve_sur_le_tablier());
        let id = etat.releves[0].photo.id.clone();
        assert_eq!(etat.sur_un_pont(&id), Some(true));
        assert_eq!(
            etat.sur_un_pont("autre"),
            None,
            "rien de lu pour cette photo"
        );
        // Sans relevé, l'échec de la lecture porte le tablier détecté (profil refusé sans l'option)
        let mut etat = ProfilEnTravers::new(Preferences::default());
        etat.echec = Some((id.clone(), Echec::from(coeur::profil::SansRoute::SurUnPont)));
        assert_eq!(
            etat.sur_un_pont(&id),
            Some(true),
            "l'échec porte le tablier détecté"
        );
        etat.echec = Some((id.clone(), Echec::definitif("pas de route")));
        assert_eq!(
            etat.sur_un_pont(&id),
            Some(false),
            "cet échec ne dit rien d'un pont"
        );
    }

    /// Seule la hauteur tirée de la photo elle-même part du fond franchi ; une séquence donne celle sur la route.
    #[test]
    fn la_hauteur_d_une_sequence_part_de_la_route() {
        let photo = crate::photo::essais::fiche_a_360(Some(0.0));
        let position = |nombre_photos, hauteur_camera| Position {
            precision: Some(0.05),
            terrain: coeur::precision::Terrain::Inconnu,
            nombre_photos,
            dispersion: None,
            hauteur_camera,
            motif: String::new(),
            provisoire: false,
        };
        assert!(hauteur_sur_le_sol_lu(&photo, Some(&position(0, Some(3.0)))));
        assert!(!hauteur_sur_le_sol_lu(
            &photo,
            Some(&position(20, Some(2.0)))
        ));
        assert!(!hauteur_sur_le_sol_lu(&photo, Some(&position(0, None))));
        assert!(!hauteur_sur_le_sol_lu(&photo, None));
    }

    /// Sur un tablier, la caméra est remontée de l'écart entre le tablier et le fond lu ; bornée à un demi-mètre.
    #[test]
    fn la_camera_est_remontee_au_dessus_du_tablier() {
        let coupe = Coupe {
            le_long: 0.0,
            points: vec![(-30.0, 240.0), (0.0, 240.0), (30.0, 240.0)],
            bords: ParCote::default(),
            separateur: None,
            tablier: Some(250.0),
            surface: Vec::new(),
        };
        assert_eq!(hauteur_sur_le_tablier(1.9, Some(&coupe)), 0.5);
        // Sans tablier, ni sans fond lu, la hauteur mesurée reste la sienne
        assert_eq!(hauteur_sur_le_tablier(1.9, None), 1.9);
        let au_sol = Coupe {
            tablier: None,
            surface: Vec::new(),
            ..coupe
        };
        assert_eq!(hauteur_sur_le_tablier(1.9, Some(&au_sol)), 1.9);
    }

    /// Les points du pont arrivent après le profil : ils le refont une fois, avec les bords et le dévers du tablier.
    #[test]
    fn le_tablier_du_nuage_complete_le_profil_deja_affiche() {
        let mut releve = crate::profil::essais::releve_sur_le_tablier();
        let calculer = |releve: &Releve| {
            calculer_le_releve(releve, &Preferences::default(), &Recalage::default())
                .expect("profil")
                .profil
        };
        assert_eq!(calculer(&releve).devers, None);
        let points = crate::profil::essais::points_du_tablier(&releve);
        assert!(releve.poser_le_tablier(&points));
        assert!(!releve.poser_le_tablier(&points), "une seule fois");
        let profil = calculer(&releve);
        assert!(profil.devers.is_some());
        let largeur = profil.largeur.expect("deux bords");
        assert!((largeur.valeur - 6.0).abs() <= 0.5, "{}", largeur.valeur);
    }
}
