// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos voisines préparées à l'avance (fiche et image SD), pour passer à la photo suivante ou précédente sans attendre.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use eframe::egui::Context;
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::{ApiPanoramax, Photo, octets};

use crate::photo::rendu_photo::Image;
use crate::photo::telechargement::{Contenu, decoder};

/// Photo à ouvrir ; sans image SD, la visionneuse la télécharge elle-même.
pub struct PhotoPrete {
    pub fiche: Photo,
    pub sd: Option<Arc<Image>>,
}

pub type ChargementPhoto = Tache<Result<PhotoPrete, String>>;

/// Nombre maximal de fiches gardées (valeur de départ, à ajuster à l'essai).
const FICHES_MAX: usize = 300;

/// Fiches déjà rendues par la recherche de la séquence : les rouvrir n'appelle plus le serveur.
#[derive(Default)]
pub struct FichesConnues {
    fiches: HashMap<String, Photo>,
    ordre: VecDeque<String>,
}

impl FichesConnues {
    /// Garde `nouvelles` ; évince les plus anciennes lorsque la capacité maximale est atteinte.
    pub fn retenir(&mut self, nouvelles: Vec<Photo>) {
        for fiche in nouvelles {
            let id = fiche.id.clone();
            if self.fiches.insert(id.clone(), fiche).is_none() {
                self.ordre.push_back(id);
                while self.fiches.len() > FICHES_MAX {
                    if let Some(ancien) = self.ordre.pop_front() {
                        self.fiches.remove(&ancien);
                    } else {
                        break;
                    }
                }
            }
        }
    }

    pub fn trouver(&self, id: &str) -> Option<Photo> {
        self.fiches.get(id).cloned()
    }
}

/// La fiche déjà connue, sinon celle que rend `demander` (appel au serveur).
fn fiche_connue_ou_demandee(
    connue: Option<Photo>,
    demander: impl FnOnce() -> Result<Photo, String>,
) -> Result<Photo, String> {
    connue.map_or_else(demander, Ok)
}

/// Charge la fiche (sauf si `connue`) et l'image SD de la photo `id` (UUID entier) en tâche de fond.
pub fn charger(
    contexte: &Context,
    client: &Arc<ClientWeb>,
    api: &ApiPanoramax,
    id: &str,
    connue: Option<Photo>,
) -> ChargementPhoto {
    let (client, api, id) = (Arc::clone(client), api.clone(), id.to_owned());
    Tache::lancer(contexte, move || {
        let fiche = fiche_connue_ou_demandee(connue, || api.photo_par_id(&client, &id))?;
        let sd = octets(&client, &fiche.url_sd)
            .and_then(|octets| decoder(&octets, Contenu::Sd))
            .ok()
            .map(Arc::new);
        Ok(PhotoPrete { fiche, sd })
    })
}

/// État d'une voisine demandée par l'utilisateur.
pub enum Voisine {
    Prete(Box<PhotoPrete>),
    EnCours(ChargementPhoto),
}

/// Sens de la marche : celui de la dernière ouverture de la photo suivante ou précédente.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Sens {
    #[default]
    Avant,
    Arriere,
}

impl Sens {
    pub fn inverse(self) -> Self {
        match self {
            Self::Avant => Self::Arriere,
            Self::Arriere => Self::Avant,
        }
    }

    /// Ce qu'est la photo sans voisine dans ce sens.
    pub fn bout_de_sequence(self) -> &'static str {
        match self {
            Self::Avant => "Dernière photo de la séquence",
            Self::Arriere => "Première photo de la séquence",
        }
    }
}

/// Identifiant de la voisine de `photo` dans le sens `sens`.
pub(crate) fn voisine_dans_le_sens(photo: &Photo, sens: Sens) -> Option<&str> {
    let voisine = match sens {
        Sens::Avant => &photo.suivante,
        Sens::Arriere => &photo.precedente,
    };
    voisine.as_ref().map(|voisine| voisine.id.as_str())
}

/// Nombre de photos préparées devant la photo courante, dans le sens de la marche (valeur de départ, à ajuster à l'essai) ;
/// aussi le plus grand saut du lecteur.
pub const PHOTOS_DEVANT: usize = 3;

/// Nombre maximal de chargements de voisines en même temps (valeur de départ, à ajuster à l'essai).
const CHARGEMENTS_MAX: usize = 8;

/// Ce qui est préparé devant la photo courante.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Avance {
    /// Photos chargées avec leur image SD.
    pub photos: usize,
    /// Fiches connues : s'il en manque une, un paquet est à demander. Au moins autant que de photos.
    pub fiches: usize,
}

impl Avance {
    /// Photos regardées une à une.
    pub const NORMALE: Self = Self {
        photos: PHOTOS_DEVANT,
        fiches: PHOTOS_DEVANT,
    };
    /// Lecture rapide ou touche tenue. À 25 photos par seconde, les photos couvrent une image reçue en 0,5 s et les
    /// fiches plus de 2 s : une demande refusée par le serveur, puis reprise, ne bloque pas le défilement (essais du
    /// 30/12/2026). Une image SD pèse 8 Mo en mémoire, une fiche presque rien.
    pub const DEFILEMENT: Self = Self {
        photos: 12,
        fiches: 60,
    };
}

/// Photos à préparer, et photo devant dont la fiche manque.
#[derive(Debug, PartialEq)]
pub struct APreparer {
    /// Identifiants dans l'ordre de préparation : devant 1, derrière 1, devant 2, devant 3…
    pub ids: Vec<String>,
    /// Première photo de la chaîne devant dont la fiche est inconnue : un paquet de fiches est à demander.
    pub fiche_manquante: Option<String>,
}

/// Photos devant `courante` dans le sens `sens`, au plus `longueur`, en suivant les liens des fiches que
/// `chercher_fiche` connaît ; la chaîne s'arrête sur une fiche inconnue, signalée en second.
pub fn chaine_devant(
    courante: &Photo,
    sens: Sens,
    longueur: usize,
    chercher_fiche: &mut impl FnMut(&str) -> Option<Photo>,
) -> (Vec<String>, Option<String>) {
    let mut devant = Vec::new();
    let mut prochaine = voisine_dans_le_sens(courante, sens).map(str::to_owned);
    while let Some(id) = prochaine.take() {
        if devant.len() == longueur || id == courante.id || devant.contains(&id) {
            break;
        }
        match chercher_fiche(&id) {
            Some(fiche) => prochaine = voisine_dans_le_sens(&fiche, sens).map(str::to_owned),
            None => {
                devant.push(id.clone());
                return (devant, Some(id));
            }
        }
        devant.push(id);
    }
    (devant, None)
}

/// Photos à préparer autour de `courante`, avec la fiche manquante de la chaîne devant. `chercher_fiche` rend la fiche
/// d'une photo si elle est connue. Sans doublon ni la photo courante.
pub fn photos_a_preparer(
    courante: &Photo,
    sens: Sens,
    avance: Avance,
    mut chercher_fiche: impl FnMut(&str) -> Option<Photo>,
) -> APreparer {
    let (mut devant, fiche_manquante) =
        chaine_devant(courante, sens, avance.fiches, &mut chercher_fiche);
    devant.truncate(avance.photos);
    let derriere = voisine_dans_le_sens(courante, sens.inverse());
    let ordre = devant
        .first()
        .map(String::as_str)
        .into_iter()
        .chain(derriere)
        .chain(devant.iter().skip(1).map(String::as_str));
    let mut ids: Vec<String> = Vec::new();
    for id in ordre {
        if id != courante.id && !ids.iter().any(|present| present == id) {
            ids.push(id.to_owned());
        }
    }
    APreparer {
        ids,
        fiche_manquante,
    }
}

/// État d'un chargement gardé : le résultat d'un chargement fini n'est pas perdu.
enum Etat {
    EnCours(ChargementPhoto),
    Prete(Box<PhotoPrete>),
    Echec,
}

impl Etat {
    /// Relève le résultat d'un chargement fini.
    fn relever(&mut self) {
        let Self::EnCours(tache) = self else { return };
        match tache.relever() {
            Some(Ok(photo)) => *self = Self::Prete(Box::new(photo)),
            Some(Err(_)) => *self = Self::Echec,
            None if !tache.en_cours() => *self = Self::Echec,
            None => {}
        }
    }
}

#[derive(Default)]
pub struct Voisines {
    chargements: Vec<(String, Etat)>,
}

impl Voisines {
    /// Prépare les photos `ids` (lancées dans cet ordre, `CHARGEMENTS_MAX` en même temps au plus) et oublie les
    /// autres. `lancer` démarre le chargement d'une photo.
    pub fn preparer(&mut self, ids: &[&str], lancer: impl Fn(&str) -> ChargementPhoto) {
        self.chargements
            .retain(|(id, _)| ids.contains(&id.as_str()));
        let mut en_cours = 0;
        for (_, etat) in &mut self.chargements {
            etat.relever();
            en_cours += usize::from(matches!(etat, Etat::EnCours(_)));
        }
        for &id in ids {
            if self.chargements.iter().any(|(present, _)| present == id) {
                continue;
            }
            if en_cours == CHARGEMENTS_MAX {
                break;
            }
            en_cours += 1;
            self.chargements
                .push((id.to_owned(), Etat::EnCours(lancer(id))));
        }
    }

    /// Garde la photo `id` déjà chargée (celle qu'on vient de quitter) comme voisine prête ; remplace un échec
    /// précédent, sans effet si `id` est déjà en cours ou prête.
    pub fn garder(&mut self, id: &str, photo: PhotoPrete) {
        match self
            .chargements
            .iter_mut()
            .find(|(present, _)| present == id)
        {
            Some((_, etat @ Etat::Echec)) => *etat = Etat::Prete(Box::new(photo)),
            Some(_) => {}
            None => self
                .chargements
                .push((id.to_owned(), Etat::Prete(Box::new(photo)))),
        }
    }

    /// La voisine `id` est préparée et son chargement est fini (réussi).
    pub fn est_prete(&mut self, id: &str) -> bool {
        self.fiche(id).is_some()
    }

    /// Fiche de la voisine `id` si elle est prête, sans la retirer.
    pub fn fiche(&mut self, id: &str) -> Option<&Photo> {
        self.prete(id).map(|photo| &photo.fiche)
    }

    /// Fiche et image SD de la voisine `id` si elle est prête, sans la retirer (la vue du dessus s'en sert sans nouvelle
    /// requête).
    pub fn prete(&mut self, id: &str) -> Option<&PhotoPrete> {
        let (_, etat) = self
            .chargements
            .iter_mut()
            .find(|(present, _)| present == id)?;
        etat.relever();
        match etat {
            Etat::Prete(photo) => Some(photo),
            _ => None,
        }
    }

    /// Le chargement de la voisine `id` est en cours ou n'a pas été lancé : elle peut encore arriver.
    pub fn peut_arriver(&mut self, id: &str) -> bool {
        let Some((_, etat)) = self
            .chargements
            .iter_mut()
            .find(|(present, _)| present == id)
        else {
            return true;
        };
        etat.relever();
        !matches!(etat, Etat::Echec)
    }

    /// Rang de la photo à ouvrir touche tenue, parmi les photos `devant` : la première déjà prête, pour ne pas attendre
    /// une voisine qui tarde. Si aucune ne peut plus arriver, la voisine immédiate, à redemander ; sinon rien encore.
    pub fn rang_a_defiler(&mut self, devant: &[String]) -> Option<usize> {
        if let Some(rang) = devant.iter().position(|id| self.est_prete(id)) {
            return Some(rang);
        }
        devant.iter().all(|id| !self.peut_arriver(id)).then_some(0)
    }

    /// Retire la photo `id` ; `None` si elle n'a pas été préparée ou si son chargement a échoué.
    pub fn prendre(&mut self, id: &str) -> Option<Voisine> {
        let rang = self
            .chargements
            .iter()
            .position(|(present, _)| present == id)?;
        let (_, mut etat) = self.chargements.swap_remove(rang);
        etat.relever();
        match etat {
            Etat::Prete(photo) => Some(Voisine::Prete(photo)),
            Etat::EnCours(tache) => Some(Voisine::EnCours(tache)),
            Etat::Echec => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::photo::essais::fiche_a_360;

    fn tache(resultat: Result<PhotoPrete, String>) -> ChargementPhoto {
        let tache = Tache::lancer(&Context::default(), move || resultat);
        std::thread::sleep(std::time::Duration::from_millis(50));
        tache
    }

    #[test]
    fn touche_tenue_une_photo_qui_tarde_est_sautee() {
        // Chaque nom dit l'état de la photo.
        let (feu_vert, attente) = std::sync::mpsc::channel::<()>();
        let attente = RefCell::new(Some(attente));
        let lancer = |id: &str| match id {
            "prête" => tache(Ok(PhotoPrete {
                fiche: fiche_a_360(None),
                sd: None,
            })),
            "en retard" => {
                let attente = attente.take().expect("une seule photo en retard");
                Tache::lancer(&Context::default(), move || {
                    attente.recv().ok();
                    Err("essai".to_owned())
                })
            }
            _ => tache(Err("essai".to_owned())),
        };
        let mut voisines = Voisines::default();
        voisines.preparer(&["en retard", "échec", "prête"], lancer);
        let mut rang = |noms: &[&str]| {
            let devant: Vec<String> = noms.iter().map(|nom| (*nom).to_owned()).collect();
            voisines.rang_a_defiler(&devant)
        };
        assert_eq!(rang(&["en retard", "prête"]), Some(1));
        assert_eq!(rang(&["échec", "prête"]), Some(1));
        assert_eq!(rang(&["prête", "en retard"]), Some(0));
        assert_eq!(rang(&["en retard", "échec"]), None, "elle peut arriver");
        assert_eq!(rang(&["pas encore demandée"]), None);
        assert_eq!(rang(&["échec"]), Some(0), "à redemander");
        drop(feu_vert);
    }

    #[test]
    fn chaque_voisine_est_chargee_une_fois_puis_rendue() {
        let lances = RefCell::new(Vec::new());
        let lancer = |id: &str| {
            lances.borrow_mut().push(id.to_owned());
            tache(Ok(PhotoPrete {
                fiche: fiche_a_360(None),
                sd: None,
            }))
        };
        let mut voisines = Voisines::default();
        voisines.preparer(&["a", "b"], lancer);
        voisines.preparer(&["a", "b"], lancer);
        voisines.preparer(&["b", "c"], lancer);
        assert_eq!(*lances.borrow(), ["a", "b", "c"]);
        assert!(voisines.prendre("a").is_none(), "oubliée");
        assert!(matches!(voisines.prendre("b"), Some(Voisine::Prete(_))));
        assert!(voisines.prendre("b").is_none(), "déjà prise");
    }

    #[test]
    fn une_fiche_connue_n_est_pas_demandee() {
        let connue = fiche_connue_ou_demandee(Some(fiche_a_360(None)), || {
            panic!("la fiche connue ne doit pas être demandée")
        });
        assert!(connue.is_ok());
        let demandee = fiche_connue_ou_demandee(None, || Err("demandée".to_owned()));
        assert_eq!(demandee.err().as_deref(), Some("demandée"));
    }

    #[test]
    fn la_memoire_des_fiches_est_videe_quand_elle_deborde() {
        let fiche = |id: usize| Photo {
            id: id.to_string(),
            ..fiche_a_360(None)
        };
        let mut connues = FichesConnues::default();
        connues.retenir((0..FICHES_MAX).map(fiche).collect());
        assert!(connues.trouver("0").is_some());
        connues.retenir(vec![fiche(FICHES_MAX)]);
        assert!(connues.trouver("0").is_none(), "la plus ancienne évincée");
        assert!(connues.trouver("1").is_some(), "les autres conservées");
        assert!(connues.trouver(&FICHES_MAX.to_string()).is_some());
    }

    fn fiche_liee(id: &str, precedente: Option<&str>, suivante: Option<&str>) -> Photo {
        let voisine = |id: &str| {
            Some(services::panoramax::Voisine {
                id: id.to_owned(),
                position: geo::geodesie::LonLat {
                    lon: 5.0,
                    lat: 47.0,
                },
            })
        };
        Photo {
            id: id.to_owned(),
            precedente: precedente.and_then(voisine),
            suivante: suivante.and_then(voisine),
            ..fiche_a_360(None)
        }
    }

    /// Séquence de photos liées entre elles, dans l'ordre des `noms`.
    fn sequence(noms: &[&str]) -> Vec<Photo> {
        (0..noms.len())
            .map(|i| {
                let precedente = i.checked_sub(1).map(|j| noms[j]);
                fiche_liee(noms[i], precedente, noms.get(i + 1).copied())
            })
            .collect()
    }

    /// Photos à préparer autour de `photos[courante]`, quand seules les `connues` premières fiches sont connues.
    fn preparer(photos: &[Photo], courante: usize, sens: Sens, connues: usize) -> APreparer {
        photos_a_preparer(&photos[courante], sens, Avance::NORMALE, |id| {
            photos[..connues].iter().find(|p| p.id == id).cloned()
        })
    }

    #[test]
    fn en_marche_avant_trois_photos_devant_et_une_derriere() {
        let photos = sequence(&["a", "b", "c", "d", "e", "f"]);
        let resultat = preparer(&photos, 2, Sens::Avant, 6);
        assert_eq!(resultat.ids, ["d", "b", "e", "f"]);
        assert_eq!(resultat.fiche_manquante, None);
    }

    #[test]
    fn un_defilement_demande_les_fiches_avant_d_en_manquer() {
        let noms: Vec<String> = (0..80).map(|i| format!("p{i}")).collect();
        let noms: Vec<&str> = noms.iter().map(String::as_str).collect();
        let photos = sequence(&noms);
        let preparer = |connues: usize| {
            photos_a_preparer(&photos[0], Sens::Avant, Avance::DEFILEMENT, |id| {
                photos[..connues].iter().find(|p| p.id == id).cloned()
            })
        };
        let resultat = preparer(80);
        assert_eq!(resultat.ids, noms[1..=Avance::DEFILEMENT.photos]);
        assert_eq!(resultat.fiche_manquante, None);
        // Cinquante fiches d'avance, soit 2 s à 25 photos par seconde : le paquet suivant est déjà demandé.
        let resultat = preparer(51);
        assert_eq!(resultat.ids, noms[1..=Avance::DEFILEMENT.photos]);
        assert_eq!(resultat.fiche_manquante.as_deref(), Some("p51"));
    }

    #[test]
    fn en_marche_arriere_la_chaine_suit_les_precedentes() {
        let photos = sequence(&["a", "b", "c", "d", "e", "f"]);
        let resultat = preparer(&photos, 4, Sens::Arriere, 6);
        assert_eq!(resultat.ids, ["d", "f", "c", "b"]);
        assert_eq!(resultat.fiche_manquante, None);
    }

    #[test]
    fn une_chaine_coupee_signale_la_premiere_fiche_manquante() {
        let photos = sequence(&["a", "b", "c", "d", "e", "f"]);
        // Fiches connues : a, b, c ; la courante est b, d'où c connue et d manquante.
        let resultat = preparer(&photos, 1, Sens::Avant, 3);
        assert_eq!(resultat.ids, ["c", "a", "d"]);
        assert_eq!(resultat.fiche_manquante.as_deref(), Some("d"));
        // Aucune fiche connue hors la courante : la voisine immédiate manque.
        let resultat = preparer(&photos, 0, Sens::Avant, 1);
        assert_eq!(resultat.ids, ["b"]);
        assert_eq!(resultat.fiche_manquante.as_deref(), Some("b"));
    }

    #[test]
    fn en_fin_de_sequence_il_ne_reste_que_ce_qui_existe() {
        let photos = sequence(&["a", "b", "c"]);
        let resultat = preparer(&photos, 1, Sens::Avant, 3);
        assert_eq!(resultat.ids, ["c", "a"]);
        assert_eq!(resultat.fiche_manquante, None);
        let seule = sequence(&["a"]);
        let resultat = preparer(&seule, 0, Sens::Avant, 1);
        assert!(resultat.ids.is_empty());
        assert_eq!(resultat.fiche_manquante, None);
    }

    #[test]
    fn une_boucle_de_liens_ne_donne_ni_doublon_ni_la_courante() {
        let a = fiche_liee("a", Some("b"), Some("b"));
        let b = fiche_liee("b", Some("a"), Some("a"));
        let resultat = photos_a_preparer(&a, Sens::Avant, Avance::NORMALE, |id| {
            (id == "b").then(|| b.clone())
        });
        assert_eq!(resultat.ids, ["b"]);
    }

    #[test]
    fn une_photo_gardee_se_reprend_prete() {
        let mut voisines = Voisines::default();
        voisines.garder(
            "a",
            PhotoPrete {
                fiche: fiche_liee("a", None, Some("b")),
                sd: None,
            },
        );
        voisines.preparer(&["a"], |_| panic!("la photo gardée ne se recharge pas"));
        assert!(matches!(voisines.prendre("a"), Some(Voisine::Prete(_))));
    }

    #[test]
    fn une_photo_gardee_hors_de_la_liste_est_oubliee() {
        let mut voisines = Voisines::default();
        voisines.garder(
            "a",
            PhotoPrete {
                fiche: fiche_liee("a", None, None),
                sd: None,
            },
        );
        voisines.preparer(&["b"], |_| tache(Err("panne".to_owned())));
        assert!(voisines.prendre("a").is_none());
    }

    #[test]
    fn pas_plus_de_chargements_en_cours_que_le_maximum() {
        let lances = RefCell::new(Vec::new());
        let mut voisines = Voisines::default();
        let ids = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        voisines.preparer(&ids, |id| {
            lances.borrow_mut().push(id.to_owned());
            // Jamais fini pendant l'essai.
            Tache::lancer(&Context::default(), || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                Err("lent".to_owned())
            })
        });
        assert_eq!(lances.borrow().len(), CHARGEMENTS_MAX);
        assert_eq!(*lances.borrow(), ids[..CHARGEMENTS_MAX]);
    }

    #[test]
    fn la_fiche_d_une_voisine_prete_se_lit_sans_la_retirer() {
        let mut voisines = Voisines::default();
        voisines.preparer(&["a"], |_| {
            tache(Ok(PhotoPrete {
                fiche: fiche_liee("a", None, Some("b")),
                sd: None,
            }))
        });
        assert_eq!(voisines.fiche("a").map(|f| f.id.as_str()), Some("a"));
        assert_eq!(voisines.fiche("a").map(|f| f.id.as_str()), Some("a"));
        assert!(matches!(voisines.prendre("a"), Some(Voisine::Prete(_))));
        assert!(voisines.fiche("a").is_none());
    }

    #[test]
    fn un_echec_laisse_la_place_a_un_nouveau_chargement() {
        let mut voisines = Voisines::default();
        voisines.preparer(&["a"], |_| tache(Err("panne".to_owned())));
        assert!(voisines.prendre("a").is_none());
    }

    #[test]
    fn garder_remplace_un_echec_par_une_photo_prete() {
        let mut voisines = Voisines::default();
        voisines.preparer(&["a"], |_| tache(Err("panne".to_owned())));
        assert!(!voisines.est_prete("a"));
        voisines.garder(
            "a",
            PhotoPrete {
                fiche: fiche_liee("a", None, Some("b")),
                sd: None,
            },
        );
        assert!(voisines.est_prete("a"));
        assert!(matches!(voisines.prendre("a"), Some(Voisine::Prete(_))));
    }
}
