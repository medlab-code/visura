// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lieu de la photo ouverte (route, PR, commune…), cherché en tâche de fond quand la photo reste affichée assez
//! longtemps : une navigation rapide ou la lecture d'une séquence ne lancent aucune requête.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use interface::tache::Tache;
use services::ClientWeb;
use services::lieu::{Lieu, decrire_lieu};
use services::panoramax::Photo;

use crate::photo::fichier_image;

/// Temps pendant lequel une photo doit rester affichée avant la recherche de son lieu (valeur de départ, à ajuster à
/// l'essai).
const ATTENTE_LIEU: Duration = Duration::from_secs(1);
/// Nombre de photos dont le lieu est gardé en mémoire ; au-delà, la plus ancienne entrée non courante est retirée.
const LIEUX_GARDES_MAX: usize = 200;

#[derive(Debug, PartialEq)]
enum Decision {
    Demander,
    /// Pas encore : temps qu'il reste avant la demande.
    Attendre(Duration),
    Rien,
}

/// Faut-il demander le lieu de la photo affichée depuis `depuis` ? Non si la séquence est en lecture, si ce lieu est
/// déjà demandé ou si une autre demande est en cours (une seule à la fois).
fn decision(
    depuis: Instant,
    maintenant: Instant,
    lecture_en_cours: bool,
    deja_demandee: bool,
    demande_en_cours: bool,
) -> Decision {
    if lecture_en_cours || deja_demandee || demande_en_cours {
        return Decision::Rien;
    }
    match ATTENTE_LIEU.checked_sub(maintenant.saturating_duration_since(depuis)) {
        Some(reste) if !reste.is_zero() => Decision::Attendre(reste),
        _ => Decision::Demander,
    }
}

/// Lieu demandé ou connu d'une photo.
#[derive(Debug, Default)]
struct LieuConnu {
    /// Étiquette (`None` si la recherche a échoué ou n'a rien trouvé, ou si elle est en cours).
    etiquette: Option<String>,
    /// Numéro de route (« D974 »), s'il est connu.
    voie: Option<String>,
    /// Nom donné aux images enregistrées de la photo.
    nom_de_fichier: Option<String>,
    /// Aucune requête n'a échoué : l'étiquette est définitive.
    complet: bool,
    /// Déjà redemandé une fois parce qu'incomplet.
    redemande: bool,
}

/// Un lieu incomplet (requête échouée : serveur saturé, délai dépassé) est redemandé une seule fois, quand on revient
/// sur sa photo.
fn a_redemander(connu: &LieuConnu) -> bool {
    !connu.complet && !connu.redemande
}

/// Lieu trouvé pour une photo, avec l'identifiant de celle-ci ; vide et incomplet si la recherche a échoué.
type LieuTrouve = (String, Lieu);

pub struct LieuxPhoto {
    client: Arc<ClientWeb>,
    /// Photo affichée et instant où elle l'est devenue.
    affichee: Option<(String, Instant)>,
    /// Photos dont le lieu est demandé ou connu.
    etiquettes: HashMap<String, LieuConnu>,
    /// Ordre d'arrivée des clés dans `etiquettes`, pour l'éviction FIFO au plafond.
    ordre: VecDeque<String>,
    /// Photo revenue à l'écran dont le lieu incomplet est à redemander.
    a_redemander: Option<String>,
    en_cours: Option<Tache<LieuTrouve>>,
}

impl LieuxPhoto {
    pub fn new(client: Arc<ClientWeb>) -> Self {
        Self {
            client,
            affichee: None,
            etiquettes: HashMap::new(),
            ordre: VecDeque::new(),
            a_redemander: None,
            en_cours: None,
        }
    }

    /// Étiquette de la photo d'identifiant `id`, si elle est connue.
    pub fn etiquette(&self, id: &str) -> Option<&str> {
        self.etiquettes.get(id)?.etiquette.as_deref()
    }

    /// Numéro de route de la photo d'identifiant `id`, s'il est connu.
    pub fn voie(&self, id: &str) -> Option<&str> {
        self.etiquettes.get(id)?.voie.as_deref()
    }

    /// Nom donné aux images enregistrées de la photo d'identifiant `id`, si son lieu est connu.
    pub fn nom_de_fichier(&self, id: &str) -> Option<&str> {
        self.etiquettes.get(id)?.nom_de_fichier.as_deref()
    }

    /// Le nom des images de la photo `id` peut encore arriver : son lieu n'est pas demandé, ou se cherche.
    pub fn en_attente(&self, id: &str) -> bool {
        self.etiquettes.get(id).is_none_or(|connu| {
            self.en_cours.is_some() && !connu.complet && connu.nom_de_fichier.is_none()
        })
    }

    /// Relève le lieu arrivé et lance la recherche de celui de `fiche` (la photo affichée, `None` si aucune ou en
    /// chargement) quand il est temps.
    pub fn avancer(&mut self, contexte: &Context, fiche: Option<&Photo>, lecture_en_cours: bool) {
        self.relever();
        let Some(fiche) = fiche else {
            self.affichee = None;
            return;
        };
        let maintenant = Instant::now();
        let depuis = match &self.affichee {
            Some((id, instant)) if *id == fiche.id => *instant,
            _ => {
                self.affichee = Some((fiche.id.clone(), maintenant));
                self.a_redemander = self
                    .etiquettes
                    .get(&fiche.id)
                    .filter(|connu| a_redemander(connu))
                    .map(|_| fiche.id.clone());
                maintenant
            }
        };
        // Revenue pendant la première demande, la photo peut avoir reçu entre-temps un lieu complet.
        let deja_demandee = self.etiquettes.get(&fiche.id).is_some_and(|connu| {
            connu.complet || self.a_redemander.as_deref() != Some(fiche.id.as_str())
        });
        let choix = decision(
            depuis,
            maintenant,
            lecture_en_cours,
            deja_demandee,
            self.en_cours.is_some(),
        );
        match choix {
            Decision::Demander => self.demander(contexte, fiche),
            Decision::Attendre(reste) => contexte.request_repaint_after(reste),
            Decision::Rien => {}
        }
    }

    fn relever(&mut self) {
        let Some(tache) = &mut self.en_cours else {
            return;
        };
        let Some((id, lieu)) = tache.relever() else {
            // Fil mort sans résultat : plus rien à attendre.
            if !tache.en_cours() {
                self.en_cours = None;
            }
            return;
        };
        self.en_cours = None;
        let connu = self.etiquettes.entry(id).or_default();
        // Un nouvel essai qui échoue tout à fait ne retire pas l'étiquette partielle déjà affichée.
        if let Some(etiquette) = lieu.texte() {
            connu.etiquette = Some(etiquette);
        }
        if let Some(nom) = fichier_image::nom_du_lieu(&lieu) {
            connu.nom_de_fichier = Some(nom);
        }
        connu.complet = lieu.complet;
        if lieu.voie.is_some() {
            connu.voie = lieu.voie;
        }
    }

    fn demander(&mut self, contexte: &Context, fiche: &Photo) {
        if !self.etiquettes.contains_key(&fiche.id) {
            while self.etiquettes.len() >= LIEUX_GARDES_MAX {
                let Some(ancienne) = self.ordre.pop_front() else {
                    break;
                };
                if ancienne != fiche.id {
                    self.etiquettes.remove(&ancienne);
                }
            }
            self.ordre.push_back(fiche.id.clone());
        }
        // Marquée tout de suite : un échec ne relance la demande qu'une fois, au retour sur la photo.
        let redemande = self.a_redemander.take().is_some();
        self.etiquettes
            .entry(fiche.id.clone())
            .or_default()
            .redemande |= redemande;
        let client = Arc::clone(&self.client);
        let (id, position, cap) = (fiche.id.clone(), fiche.position, fiche.cap_de_mesure());
        let sequence = fiche.sequence.clone();
        self.en_cours = Some(Tache::lancer(contexte, move || {
            let lieu = decrire_lieu(
                &client,
                position.lon,
                position.lat,
                cap,
                sequence.as_deref(),
            );
            (id, lieu.unwrap_or_default())
        }));
    }
}

#[cfg(test)]
mod tests {
    use services::Application;

    use super::*;

    #[test]
    fn la_demande_attend_que_la_photo_soit_affichee_assez_longtemps() {
        let debut = Instant::now();
        assert_eq!(
            decision(debut, debut, false, false, false),
            Decision::Attendre(ATTENTE_LIEU)
        );
        let a_mi_temps = debut + ATTENTE_LIEU / 2;
        assert_eq!(
            decision(debut, a_mi_temps, false, false, false),
            Decision::Attendre(ATTENTE_LIEU / 2)
        );
        assert_eq!(
            decision(debut, debut + ATTENTE_LIEU, false, false, false),
            Decision::Demander
        );
    }

    #[test]
    fn rien_n_est_demande_pendant_la_lecture_ni_deux_fois_ni_en_double() {
        let debut = Instant::now();
        let tard = debut + 10 * ATTENTE_LIEU;
        assert_eq!(decision(debut, tard, true, false, false), Decision::Rien);
        assert_eq!(decision(debut, tard, false, true, false), Decision::Rien);
        assert_eq!(decision(debut, tard, false, false, true), Decision::Rien);
    }

    #[test]
    fn une_etiquette_arrivee_reste_liee_a_sa_photo() {
        let application = Application {
            dossier_cache: "visura-essai",
            agent: "Visura-essai",
        };
        let mut lieux = LieuxPhoto::new(Arc::new(ClientWeb::new(application, None)));
        let connu = |etiquette: Option<&str>| LieuConnu {
            etiquette: etiquette.map(str::to_owned),
            ..LieuConnu::default()
        };
        lieux.etiquettes.insert("a".into(), connu(Some("D16")));
        lieux.etiquettes.insert("b".into(), connu(None));
        assert_eq!(lieux.etiquette("a"), Some("D16"));
        assert_eq!(lieux.etiquette("b"), None);
        assert_eq!(lieux.etiquette("c"), None);
    }

    #[test]
    fn un_lieu_incomplet_est_redemande_une_seule_fois() {
        let complet = LieuConnu {
            complet: true,
            ..LieuConnu::default()
        };
        assert!(!a_redemander(&complet));
        let incomplet = LieuConnu::default();
        assert!(a_redemander(&incomplet));
        let deja_redemande = LieuConnu {
            redemande: true,
            ..LieuConnu::default()
        };
        assert!(!a_redemander(&deja_redemande));
    }

    #[test]
    fn un_echec_apres_le_retour_sur_la_photo_laisse_le_nouvel_essai() {
        let application = Application {
            dossier_cache: "visura-essai",
            agent: "Visura-essai",
        };
        let mut lieux = LieuxPhoto::new(Arc::new(ClientWeb::new(application, None)));
        let contexte = Context::default();
        lieux.a_redemander = Some("a".into());
        lieux.en_cours = Some(Tache::lancer(&contexte, || {
            ("a".into(), services::lieu::Lieu::default())
        }));
        let limite = Instant::now() + Duration::from_secs(5);
        while lieux.en_cours.is_some() && Instant::now() < limite {
            lieux.relever();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(lieux.en_cours.is_none());
        assert_eq!(lieux.a_redemander.as_deref(), Some("a"));
    }

    #[test]
    fn le_vidage_au_plafond_preserve_l_entree_courante() {
        let application = Application {
            dossier_cache: "visura-essai",
            agent: "Visura-essai",
        };
        let mut lieux = LieuxPhoto::new(Arc::new(ClientWeb::new(application, None)));
        for i in 0..LIEUX_GARDES_MAX {
            let cle = format!("p{i}");
            lieux.ordre.push_back(cle.clone());
            lieux.etiquettes.insert(
                cle,
                LieuConnu {
                    etiquette: Some(format!("L{i}")),
                    ..LieuConnu::default()
                },
            );
        }
        let fiche = Photo {
            id: "p0".into(),
            ..crate::photo::essais::fiche(services::panoramax::Projection::Equirectangulaire, None)
        };
        lieux.demander(&Context::default(), &fiche);
        assert_eq!(lieux.etiquette("p0"), Some("L0"));
        assert_eq!(lieux.etiquettes.len(), LIEUX_GARDES_MAX);

        let nouvelle = Photo {
            id: "p_nouvelle".into(),
            ..crate::photo::essais::fiche(services::panoramax::Projection::Equirectangulaire, None)
        };
        lieux.demander(&Context::default(), &nouvelle);
        assert_eq!(lieux.etiquettes.len(), LIEUX_GARDES_MAX);
        assert!(lieux.etiquette("p0").is_none());
        assert_eq!(lieux.etiquette("p1"), Some("L1"));
        assert!(lieux.etiquettes.contains_key("p_nouvelle"));
    }
}
