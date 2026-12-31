// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Recalage des photos de la vue du dessus (lot D4b, `docs/VUE-DU-DESSUS.md` § 3quinquies) : la photo affichée et ses
//! voisines utilisables sont recalées les unes sur les autres par `coeur::dessus::raccords::recaler`, en tâche de fond, à
//! partir des images SD déjà en mémoire. Aucun calcul ici, aucune requête.
//!
//! Le problème posé est décrit par une clé, toujours faite avec les poses d'ORIGINE (celles d'avant tout recalage) : deux
//! clés égales donnent le même résultat, et le résultat d'un recalage ne change jamais la clé (pas de boucle). Les derniers
//! résultats sont gardés par clé : revenir sur une photo, cocher ou décocher « Véhicule masqué » ne recalcule rien. Le sol
//! (relief ou plat) est dans la clé par `PoseDessus::sol_plat`, le terrain d'une photo étant toujours le même.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coeur::dessus::contour::Contour;
use coeur::dessus::pose::PoseDessus;
use coeur::dessus::raccords::gris::Panorama;
use coeur::dessus::raccords::{Recalage, Refus, recaler_avec_arret};
use coeur::dessus::source::{PhotoDessus, Photos};
use coeur::dessus::terrain::Grille;
use coeur::repere::PointLocal;
use eframe::egui::Context;
use interface::tache::Tache;
use interface::theme::nombre;

use crate::photo::rendu_photo::Image;

/// Délai pendant lequel la clé ne doit pas changer avant de lancer le calcul : choix de Visura, pour ne pas calculer les
/// photos qu'on ne fait que traverser.
const DELAI: Duration = Duration::from_millis(200);
/// Résultats gardés, retenus ou refusés : comme les grilles de terrain, les 8 dernières photos.
const RESULTATS_GARDES: usize = 8;

/// Une photo du problème : l'affichée d'abord (position nulle), puis les voisines utilisables, précédente avant suivante.
#[derive(Clone)]
pub struct PhotoARecaler {
    pub id: String,
    /// Pose d'origine.
    pub pose: PoseDessus,
    /// Position d'origine (m, depuis la caméra de la photo affichée).
    pub position: PointLocal,
    pub contour: Contour,
    pub sd: Arc<Image>,
}

/// Le problème : les photos et le terrain (relief seulement).
pub struct Probleme {
    photos: Vec<PhotoARecaler>,
    maillage: Option<Arc<Grille>>,
}

/// Ce qui décrit le problème : identifiants, poses et positions d'origine.
#[derive(Clone, Debug, PartialEq)]
struct CleRecalage {
    photos: Vec<(String, PoseDessus, PointLocal)>,
}

impl Probleme {
    fn cle(&self) -> CleRecalage {
        CleRecalage {
            photos: self
                .photos
                .iter()
                .map(|photo| (photo.id.clone(), photo.pose, photo.position))
                .collect(),
        }
    }
}

/// Ce que la vue donne à chaque image.
pub enum Entree {
    /// Aucune voisine ne sert : rien à recaler.
    SansVoisine,
    /// Une condition manque (voisine en chargement, terrain pas lu, SD absente) : on attend.
    NonPret,
    Pret(Probleme),
}

/// Entrée de l'image : le recalage part quand le terrain de la photo est lu, qu'aucune voisine ne charge, qu'une voisine
/// au moins sert et que la SD de la photo affichée est là.
pub fn entree(
    terrain_lu: bool,
    voisine_en_chargement: bool,
    affichee: Option<PhotoARecaler>,
    voisines: Vec<PhotoARecaler>,
    maillage: Option<Arc<Grille>>,
) -> Entree {
    if voisine_en_chargement {
        return Entree::NonPret;
    }
    if voisines.is_empty() {
        return Entree::SansVoisine;
    }
    let (true, Some(affichee)) = (terrain_lu, affichee) else {
        return Entree::NonPret;
    };
    let mut photos = vec![affichee];
    photos.extend(voisines);
    Entree::Pret(Probleme { photos, maillage })
}

/// Résultat d'un recalage pour une clé.
#[derive(Clone, Debug)]
pub enum Issue {
    Retenu(Arc<Recalage>),
    Refuse(Refus),
    /// Le calcul s'est arrêté sans résultat (il a paniqué).
    Interrompu,
}

/// Où en est le recalage du problème de cette image.
#[derive(Clone, Debug)]
pub enum Avancement {
    SansVoisine,
    /// Rien n'est calculé, et aucun résultat n'est gardé pour ces photos : les poses d'origine servent
    /// ([`RaccordsDessus::deja_connu`]).
    NonDemande,
    /// Pas encore lancé : une condition manque, ou la clé n'est pas stable depuis [`DELAI`].
    EnAttente,
    Calcul,
    Termine(Issue),
}

impl Avancement {
    /// Recalage retenu, dont les poses remplacent celles d'origine.
    pub fn recalage(&self) -> Option<&Recalage> {
        match self {
            Self::Termine(Issue::Retenu(recalage)) => Some(recalage),
            _ => None,
        }
    }

    /// Le recalage a échoué ; des photos déjà bien calées ne sont pas un échec.
    pub fn echoue(&self) -> bool {
        match self {
            Self::Termine(Issue::Refuse(refus)) => !matches!(refus, Refus::DejaBienCalees { .. }),
            Self::Termine(Issue::Interrompu) => true,
            _ => false,
        }
    }

    /// La question du recalage est réglée : les tuiles HD des voisines peuvent se demander avec les poses en usage. Sans
    /// voisine, il n'y a rien à demander.
    pub fn decide(&self) -> bool {
        matches!(
            self,
            Self::SansVoisine | Self::NonDemande | Self::Termine(_)
        )
    }

    /// Texte de la ligne « Raccords » de l'onglet.
    pub fn texte(&self) -> String {
        match self {
            Self::SansVoisine => "pas de photo voisine utilisable".to_owned(),
            Self::NonDemande => "non calculés".to_owned(),
            Self::EnAttente | Self::Calcul => "calcul…".to_owned(),
            Self::Termine(Issue::Retenu(recalage)) => format!(
                "écart entre photos ramené de {} à {} cm{}",
                nombre(recalage.ecart_avant * 100.0, 1),
                nombre(recalage.ecart_apres * 100.0, 1),
                if recalage.seule_voisine.is_some() {
                    ", avec une seule photo voisine"
                } else {
                    ""
                }
            ),
            Self::Termine(Issue::Refuse(refus @ Refus::DejaBienCalees { .. })) => refus.texte(),
            Self::Termine(Issue::Refuse(refus)) => format!("non recalés : {}", refus.texte()),
            Self::Termine(Issue::Interrompu) => "non recalés : calcul interrompu".to_owned(),
        }
    }
}

fn en_photo_dessus(photo: &PhotoARecaler) -> PhotoDessus<'_> {
    PhotoDessus::nouvelle(photo.position, &photo.pose, &photo.contour)
}

/// Calcul du recalage, dans la tâche : la conversion en gris se fait ici.
fn calculer(probleme: Probleme, arret: Arc<AtomicBool>) -> Option<Result<Recalage, Refus>> {
    if arret.load(Ordering::Relaxed) {
        return None;
    }
    let panoramas: Option<Vec<Panorama>> = probleme
        .photos
        .iter()
        .map(|photo| {
            let (largeur, hauteur) = (photo.sd.largeur as usize, photo.sd.hauteur as usize);
            Panorama::depuis_rgba(largeur, hauteur, &photo.sd.rgba)
        })
        .collect();
    let Some(panoramas) = panoramas else {
        return Some(Err(Refus::DonneesIncompletes));
    };
    let Some((affichee, voisines)) = probleme.photos.split_first() else {
        return Some(Err(Refus::DonneesIncompletes));
    };
    let voisines: Vec<PhotoDessus> = voisines.iter().map(en_photo_dessus).collect();
    let photos = Photos {
        affichee: en_photo_dessus(affichee),
        voisines: &voisines,
        sol: probleme.maillage.as_deref(),
    };
    let references: Vec<&Panorama> = panoramas.iter().collect();
    recaler_avec_arret(&photos, &references, &arret)
}

type IssueRecalage = Option<Result<Recalage, Refus>>;

/// État du recalage : résultats gardés, tâche en cours, et problème posé depuis quand.
#[derive(Default)]
pub struct RaccordsDessus {
    /// Du plus ancien au plus récent.
    reserve: Vec<(CleRecalage, Issue)>,
    /// Une tâche à la fois, pour la clé dont elle porte le problème, avec son drapeau d'arrêt coopératif.
    tache: Option<(CleRecalage, Arc<AtomicBool>, Tache<IssueRecalage>)>,
    /// Clé du problème posé et instant où elle est apparue.
    posee: Option<(CleRecalage, Instant)>,
}

impl Drop for RaccordsDessus {
    fn drop(&mut self) {
        if let Some((_, arret, _)) = self.tache.take() {
            arret.store(true, Ordering::Relaxed);
        }
    }
}

impl RaccordsDessus {
    /// Fait avancer le recalage d'une image : relève la tâche finie, puis rend l'état du problème posé, en lançant le
    /// calcul quand sa clé est stable depuis [`DELAI`] et qu'aucun résultat n'est gardé pour elle.
    pub fn avancer(
        &mut self,
        contexte: &Context,
        maintenant: Instant,
        entree: Entree,
    ) -> Avancement {
        self.relever();
        let probleme = match entree {
            Entree::SansVoisine => {
                self.posee = None;
                return Avancement::SansVoisine;
            }
            Entree::NonPret => {
                self.posee = None;
                return Avancement::EnAttente;
            }
            Entree::Pret(probleme) => probleme,
        };
        let cle = probleme.cle();
        if let Some(issue) = self.issue_de(&cle) {
            self.posee = None;
            return Avancement::Termine(issue);
        }
        let depuis = match &self.posee {
            Some((posee, depuis)) if *posee == cle => *depuis,
            _ => {
                self.posee = Some((cle.clone(), maintenant));
                maintenant
            }
        };
        let ecoule = maintenant.saturating_duration_since(depuis);
        if let Some((cle_en_cours, _, _)) = &self.tache {
            if cle_en_cours == &cle {
                return Avancement::Calcul;
            }
            if let Some(reste) = DELAI.checked_sub(ecoule).filter(|reste| !reste.is_zero()) {
                contexte.request_repaint_after(reste);
                return Avancement::Calcul;
            }
            // La nouvelle clé est stable depuis DELAI : arrêter la tâche périmée avant de lancer la nouvelle.
            if let Some((_, ancien_arret, _)) = self.tache.take() {
                ancien_arret.store(true, Ordering::Relaxed);
            }
        } else if let Some(reste) = DELAI.checked_sub(ecoule).filter(|reste| !reste.is_zero()) {
            contexte.request_repaint_after(reste);
            return Avancement::EnAttente;
        }
        let arret = Arc::new(AtomicBool::new(false));
        let arret_tache = Arc::clone(&arret);
        self.tache = Some((
            cle,
            arret,
            Tache::lancer(contexte, move || calculer(probleme, arret_tache)),
        ));
        Avancement::Calcul
    }

    /// Le résultat déjà gardé pour ce problème, sans rien lancer : la tâche en cours est abandonnée.
    pub fn deja_connu(&mut self, entree: Entree) -> Avancement {
        self.abandonner();
        match entree {
            Entree::SansVoisine => Avancement::SansVoisine,
            Entree::NonPret => Avancement::NonDemande,
            Entree::Pret(probleme) => self
                .issue_de(&probleme.cle())
                .map_or(Avancement::NonDemande, Avancement::Termine),
        }
    }

    /// Vue éteinte ou sans photo : plus de calcul, la tâche en cours est arrêtée et abandonnée.
    pub fn abandonner(&mut self) {
        if let Some((_, arret, _)) = self.tache.take() {
            arret.store(true, Ordering::Relaxed);
        }
        self.posee = None;
    }

    fn issue_de(&self, cle: &CleRecalage) -> Option<Issue> {
        self.reserve
            .iter()
            .find(|(autre, _)| autre == cle)
            .map(|(_, issue)| issue.clone())
    }

    /// Garde le résultat sous sa clé, même si la vue en est déjà à une autre : il ne sert alors qu'à y revenir.
    fn garder(&mut self, cle: CleRecalage, issue: Issue) {
        self.reserve.retain(|(autre, _)| *autre != cle);
        if self.reserve.len() == RESULTATS_GARDES {
            self.reserve.remove(0);
        }
        self.reserve.push((cle, issue));
    }

    /// Prend le résultat de la tâche finie. Une tâche morte sans résultat (calcul paniqué) est gardée comme interrompue :
    /// la même clé ne relance pas le calcul. Une tâche annulée (`Some(None)`) est simplement oubliée.
    fn relever(&mut self) {
        let Some((_, _, tache)) = &mut self.tache else {
            return;
        };
        let issue = match tache.relever() {
            Some(Some(Ok(recalage))) => Issue::Retenu(Arc::new(recalage)),
            Some(Some(Err(refus))) => Issue::Refuse(refus),
            Some(None) => {
                self.tache = None;
                return;
            }
            None if !tache.en_cours() => Issue::Interrompu,
            None => return,
        };
        if let Some((cle, _, _)) = self.tache.take() {
            self.garder(cle, issue);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use coeur::dessus::pose::{OrigineHauteur, OrigineSigmaSol, SIGMA_ROUTE};
    use coeur::dessus::raccords::VoisineRecalee;
    use geo::geodesie::LonLat;

    use super::*;
    use coeur::dessus::pose::OrigineInclinaison;

    fn pose(hauteur: f64, origine: OrigineInclinaison) -> PoseDessus {
        PoseDessus {
            position: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            cap: 90.0,
            hauteur,
            origine_hauteur: OrigineHauteur::Profil,
            hauteur_sigma: 0.04,
            verticale_vraie: [0.0, 0.0, 1.0],
            sigma_inclinaison: SIGMA_ROUTE,
            origine_inclinaison: origine,
            sol_plat: None,
            niveau_sol: Some(250.0),
            sigma_sol: 0.02,
            origine_sigma_sol: OrigineSigmaSol::LidarHd,
        }
    }

    /// Photo `id` à `nord` mètres de la photo affichée, d'image SD unie de 8 × 4 pixels.
    fn photo(id: &str, nord: f64, hauteur: f64) -> PhotoARecaler {
        PhotoARecaler {
            id: id.to_owned(),
            pose: pose(hauteur, OrigineInclinaison::Route),
            position: PointLocal { est: 0.0, nord },
            contour: Contour::Ellipse,
            sd: Arc::new(Image {
                largeur: 8,
                hauteur: 4,
                rgba: vec![128; 8 * 4 * 4],
            }),
        }
    }

    /// Problème prêt : l'affichée et une voisine à 5 m derrière, de hauteur `hauteur`.
    fn pret(hauteur: f64) -> Entree {
        entree(
            true,
            false,
            Some(photo("affichee", 0.0, 2.0)),
            vec![photo("prec", -5.0, hauteur)],
            None,
        )
    }

    fn cle_de(entree: Entree) -> CleRecalage {
        match entree {
            Entree::Pret(probleme) => probleme.cle(),
            _ => panic!("problème attendu"),
        }
    }

    fn refuse() -> Issue {
        Issue::Refuse(Refus::BordSansMesures)
    }

    /// Relève la tâche en cours avec l'entrée `entree`, à l'instant `maintenant` (sans jamais lancer de calcul si
    /// `maintenant` ne laisse pas passer le délai).
    fn attendre_la_fin(
        etat: &mut RaccordsDessus,
        maintenant: Instant,
        entree: impl Fn() -> Entree,
    ) -> Avancement {
        let limite = Instant::now() + Duration::from_secs(20);
        loop {
            let avancement = etat.avancer(&Context::default(), maintenant, entree());
            if etat.tache.is_none() || Instant::now() > limite {
                return avancement;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn le_recalage_attend_que_tout_soit_pret() {
        let voisine = || vec![photo("prec", -5.0, 2.0)];
        let affichee = || Some(photo("affichee", 0.0, 2.0));
        // Une voisine charge : on attend, même si l'autre sert déjà
        let en_chargement = entree(true, true, affichee(), voisine(), None);
        assert!(matches!(en_chargement, Entree::NonPret));
        // Aucune voisine, plus rien à charger
        let sans = entree(true, false, affichee(), Vec::new(), None);
        assert!(matches!(sans, Entree::SansVoisine));
        // Terrain pas lu, ou SD de la photo affichée absente
        let terrain = entree(false, false, affichee(), voisine(), None);
        assert!(matches!(terrain, Entree::NonPret));
        let sans_sd = entree(true, false, None, voisine(), None);
        assert!(matches!(sans_sd, Entree::NonPret));
        // Prêt : l'affichée d'abord, puis les voisines
        let Entree::Pret(probleme) = pret(2.0) else {
            panic!("problème attendu");
        };
        let ids: Vec<&str> = probleme.photos.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["affichee", "prec"]);
    }

    #[test]
    fn la_cle_decrit_le_probleme_et_pas_les_images() {
        let cle = cle_de(pret(2.0));
        assert_eq!(cle, cle_de(pret(2.0)));
        assert_ne!(cle, cle_de(pret(2.1)), "pose d'une voisine");
        let autre_position = PhotoARecaler {
            position: PointLocal {
                est: 0.1,
                nord: -5.0,
            },
            ..photo("prec", -5.0, 2.0)
        };
        let decalee = entree(
            true,
            false,
            Some(photo("affichee", 0.0, 2.0)),
            vec![autre_position],
            None,
        );
        assert_ne!(cle, cle_de(decalee), "position d'une voisine");
    }

    #[test]
    fn le_calcul_attend_200_ms_sans_changement_de_cle() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        let contexte = Context::default();
        let apres = |ms| t0 + Duration::from_millis(ms);
        assert!(matches!(
            etat.avancer(&contexte, t0, pret(2.0)),
            Avancement::EnAttente
        ));
        assert!(matches!(
            etat.avancer(&contexte, apres(199), pret(2.0)),
            Avancement::EnAttente
        ));
        assert!(etat.tache.is_none());
        // Une autre clé repart de zéro, comme une réglette qu'on tire
        assert!(matches!(
            etat.avancer(&contexte, apres(250), pret(2.1)),
            Avancement::EnAttente
        ));
        assert!(matches!(
            etat.avancer(&contexte, apres(449), pret(2.1)),
            Avancement::EnAttente
        ));
        assert!(etat.tache.is_none());
        assert!(matches!(
            etat.avancer(&contexte, apres(450), pret(2.1)),
            Avancement::Calcul
        ));
        assert!(etat.tache.is_some());
    }

    #[test]
    fn sans_demande_rien_ne_se_calcule_mais_un_resultat_garde_sert() {
        let mut etat = RaccordsDessus::default();
        for entree in [pret(2.0), Entree::NonPret, pret(2.0)] {
            let avancement = etat.deja_connu(entree);
            assert!(matches!(avancement, Avancement::NonDemande));
            assert!(avancement.decide() && avancement.recalage().is_none());
            assert!(etat.tache.is_none());
        }
        etat.garder(cle_de(pret(2.0)), refuse());
        assert!(matches!(etat.deja_connu(pret(2.0)), Avancement::Termine(_)));
    }

    #[test]
    fn un_probleme_pas_pret_remet_le_delai_a_zero() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        let contexte = Context::default();
        let apres = |ms| t0 + Duration::from_millis(ms);
        etat.avancer(&contexte, t0, pret(2.0));
        etat.avancer(&contexte, apres(150), Entree::NonPret);
        assert!(matches!(
            etat.avancer(&contexte, apres(210), pret(2.0)),
            Avancement::EnAttente
        ));
        assert!(etat.tache.is_none());
    }

    #[test]
    fn un_resultat_garde_n_est_pas_recalcule_et_on_y_revient_sans_attendre() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        let contexte = Context::default();
        etat.garder(cle_de(pret(2.0)), refuse());
        for ms in [0, 1, 500, 60_000] {
            let maintenant = t0 + Duration::from_millis(ms);
            let avancement = etat.avancer(&contexte, maintenant, pret(2.0));
            assert!(matches!(
                avancement,
                Avancement::Termine(Issue::Refuse(Refus::BordSansMesures))
            ));
            assert!(etat.tache.is_none(), "aucun calcul pour une clé gardée");
        }
        // Une autre photo puis retour : toujours rien à recalculer
        etat.avancer(&contexte, t0, pret(2.5));
        assert!(matches!(
            etat.avancer(&contexte, t0, pret(2.0)),
            Avancement::Termine(_)
        ));
    }

    #[test]
    fn un_resultat_perime_est_garde_sous_sa_cle_mais_pas_applique() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        let (ancienne, courante) = (cle_de(pret(2.0)), cle_de(pret(2.5)));
        etat.tache = Some((
            ancienne.clone(),
            Arc::new(AtomicBool::new(false)),
            Tache::lancer(&Context::default(), || Some(Err(Refus::BordSansMesures))),
        ));
        // La vue est déjà à une autre clé, dont le délai n'est pas passé : on attend la fin de l'ancienne tâche
        let avancement = attendre_la_fin(&mut etat, t0, || pret(2.5));
        assert!(!matches!(avancement, Avancement::Termine(_)));
        assert!(etat.issue_de(&ancienne).is_some(), "gardé sous sa clé");
        assert!(etat.issue_de(&courante).is_none(), "pas appliqué ici");
        // Revenir à l'ancienne clé donne ce résultat
        let retour = etat.avancer(&Context::default(), t0, pret(2.0));
        assert!(matches!(
            retour,
            Avancement::Termine(Issue::Refuse(Refus::BordSansMesures))
        ));
    }

    #[test]
    fn un_calcul_qui_panique_est_interrompu_une_fois_et_ne_repart_pas() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        etat.tache = Some((
            cle_de(pret(2.0)),
            Arc::new(AtomicBool::new(false)),
            Tache::lancer(&Context::default(), || panic!("essai")),
        ));
        let avancement = attendre_la_fin(&mut etat, t0, || pret(2.0));
        assert!(matches!(avancement, Avancement::Termine(Issue::Interrompu)));
        // Bien après le délai : pas de nouveau calcul pour la même clé
        let plus_tard = t0 + Duration::from_secs(10);
        let encore = etat.avancer(&Context::default(), plus_tard, pret(2.0));
        assert!(matches!(encore, Avancement::Termine(Issue::Interrompu)));
        assert!(etat.tache.is_none());
        assert_eq!(encore.texte(), "non recalés : calcul interrompu".to_owned());
    }

    #[test]
    fn huit_resultats_au_plus_sont_gardes_les_plus_anciens_partent_d_abord() {
        let mut etat = RaccordsDessus::default();
        let cles: Vec<CleRecalage> = (0..9)
            .map(|k| cle_de(pret(2.0 + f64::from(k) * 0.01)))
            .collect();
        for cle in &cles {
            etat.garder(cle.clone(), refuse());
        }
        assert_eq!(etat.reserve.len(), RESULTATS_GARDES);
        assert!(etat.issue_de(&cles[0]).is_none());
        assert!(etat.issue_de(&cles[1]).is_some());
        // Regarder une clé déjà gardée ne la double pas
        etat.garder(cles[8].clone(), refuse());
        assert_eq!(etat.reserve.len(), RESULTATS_GARDES);
    }

    #[test]
    fn eteindre_la_vue_abandonne_la_tache_et_le_delai() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        let contexte = Context::default();
        etat.avancer(&contexte, t0, pret(2.0));
        etat.avancer(&contexte, t0 + DELAI, pret(2.0));
        let arret = Arc::clone(&etat.tache.as_ref().expect("tâche lancée").1);
        assert!(!arret.load(Ordering::Relaxed));
        etat.abandonner();
        assert!(arret.load(Ordering::Relaxed));
        assert!(etat.tache.is_none() && etat.posee.is_none());
        // Rallumée : le délai repart, rien ne se lance tout de suite
        let apres = t0 + Duration::from_secs(5);
        assert!(matches!(
            etat.avancer(&contexte, apres, pret(2.0)),
            Avancement::EnAttente
        ));
        assert!(etat.tache.is_none());
    }

    #[test]
    fn un_calcul_de_bout_en_bout_sur_des_images_sans_detail_est_refuse() {
        let (mut etat, t0) = (RaccordsDessus::default(), Instant::now());
        let contexte = Context::default();
        etat.avancer(&contexte, t0, pret(2.0));
        let lance = etat.avancer(&contexte, t0 + DELAI, pret(2.0));
        assert!(matches!(lance, Avancement::Calcul));
        let fini = attendre_la_fin(&mut etat, t0 + DELAI, || pret(2.0));
        assert!(
            matches!(fini, Avancement::Termine(Issue::Refuse(_))),
            "{fini:?}"
        );
        assert!(fini.recalage().is_none() && fini.decide());
    }

    #[test]
    fn une_image_illisible_donne_des_donnees_incompletes() {
        let mut probleme = Probleme {
            photos: vec![photo("affichee", 0.0, 2.0), photo("prec", -5.0, 2.0)],
            maillage: None,
        };
        probleme.photos[1].sd = Arc::new(Image {
            largeur: 8,
            hauteur: 4,
            rgba: vec![0; 3],
        });
        assert_eq!(
            calculer(probleme, Arc::new(AtomicBool::new(false))).and_then(Result::err),
            Some(Refus::DonneesIncompletes)
        );
    }

    pub(crate) fn retenu(avant: f64, apres: f64) -> Avancement {
        let recalee = VoisineRecalee {
            position: PointLocal {
                est: 0.0,
                nord: -5.0,
            },
            pose: pose(2.0, OrigineInclinaison::Raccords),
        };
        Avancement::Termine(Issue::Retenu(Arc::new(Recalage {
            affichee: pose(2.0, OrigineInclinaison::Raccords),
            voisines: vec![recalee],
            corrections: Vec::new(),
            ecart_avant: avant,
            ecart_apres: apres,
            mesures: 0,
            mesures_faites: 0,
            dispersion: 0.0,
            ecarts_restants: Vec::new(),
            deformations: Vec::new(),
            seule_voisine: None,
        })))
    }

    /// Recalage retenu avec une seule des voisines, l'autre gardant sa pose d'origine.
    pub(crate) fn retenu_sur_une_seule_voisine() -> Avancement {
        let retenu = retenu(0.0724, 0.0281);
        let recalage = retenu.recalage().expect("retenu").clone();
        Avancement::Termine(Issue::Retenu(Arc::new(Recalage {
            seule_voisine: Some(0),
            ..recalage
        })))
    }

    #[test]
    fn les_textes_de_la_ligne_raccords() {
        assert_eq!(
            Avancement::SansVoisine.texte(),
            "pas de photo voisine utilisable"
        );
        assert_eq!(Avancement::EnAttente.texte(), "calcul…");
        assert_eq!(Avancement::Calcul.texte(), "calcul…");
        assert_eq!(
            retenu(0.0724, 0.0281).texte(),
            "écart entre photos ramené de 7,2 à 2,8 cm"
        );
        let refus = Avancement::Termine(Issue::Refuse(Refus::EcartNonReduit {
            avant: 0.03,
            apres: 0.04,
        }));
        assert_eq!(
            refus.texte(),
            "non recalés : l'écart au bord ne baisse pas (3,0 cm avant, 4,0 cm après)"
        );
        assert!(refus.echoue());
        let deja = Avancement::Termine(Issue::Refuse(Refus::DejaBienCalees { ecart: 0.043 }));
        assert_eq!(
            deja.texte(),
            "déjà bien calés, écart de 4,3 cm entre photos"
        );
        assert!(deja.decide() && !deja.echoue());
    }

    #[test]
    fn seuls_les_etats_regles_decident_et_seul_le_retenu_remplace_les_poses() {
        assert!(Avancement::SansVoisine.decide());
        assert!(!Avancement::EnAttente.decide());
        assert!(!Avancement::Calcul.decide());
        let refuse = Avancement::Termine(refuse());
        assert!(refuse.decide() && refuse.recalage().is_none());
        assert!(Avancement::Termine(Issue::Interrompu).decide());
        let retenu = retenu(0.07, 0.03);
        assert!(retenu.decide());
        assert!(retenu.recalage().is_some());
    }
}
