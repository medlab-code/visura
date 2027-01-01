// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos demandées et non encore reçues : photo à ouvrir, photos alentour, fiches de la séquence.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::{ApiPanoramax, Photo, distance_m};
use services::requeteur::PointPr;

use crate::filtres::FiltrePhotos;
use crate::photo::point_pr::{RAYON_POINT_PR_M, choisir_photo_au_point};
use crate::photo::voisines::{ChargementPhoto, Sens};
use crate::photo::{Alentours, PhotoOuverte};

/// Demi-côté du carré où l'on cherche les photos alentour, en mètres (valeur de départ, à ajuster à l'essai).
const RAYON_ALENTOURS_M: f64 = 25.0;
/// Nombre de photos demandées au plus pour un clic sur la carte.
const LIMITE_CLIC: usize = 50;
/// Nombre maximal de photos alentour demandées (valeur de départ, à ajuster à l'essai).
const LIMITE_ALENTOURS: usize = 200;
/// Demi-côté du carré où l'on cherche les photos de la séquence ouverte, en mètres (valeur de départ, à ajuster à
/// l'essai).
const RAYON_SEQUENCE_M: f64 = 80.0;
/// Nombre maximal de photos de la séquence demandées (valeur de départ, à ajuster à l'essai).
const LIMITE_SEQUENCE: usize = 100;
/// Nombre de fiches demandées d'un coup pour la séquence devant la photo (valeur de départ, à ajuster à l'essai).
const TAILLE_PAQUET: usize = 100;
/// Temps pendant lequel une photo doit rester affichée avant la recherche de ses alentours : une navigation rapide
/// n'en lance aucune (valeur de départ, à ajuster à l'essai).
const DELAI_ALENTOURS: Duration = Duration::from_millis(800);

/// Où chercher les photos : instance Panoramax et filtre de l'utilisateur.
pub struct Source {
    pub client: Arc<ClientWeb>,
    pub api: ApiPanoramax,
    pub criteres: FiltrePhotos,
}

impl Source {
    fn photos_autour(
        &self,
        position: LonLat,
        rayon_m: f64,
        sequence: Option<&str>,
        limite: usize,
    ) -> Result<Vec<Photo>, String> {
        self.criteres
            .photos_autour(&self.api, &self.client, position, rayon_m, sequence, limite)
    }
}

/// Photos trouvées autour d'une photo.
pub struct AlentoursTrouves {
    /// Numéro d'ouverture de cette photo.
    pub generation: u64,
    pub alentours: Alentours,
    /// Fiches complètes de sa séquence.
    pub fiches: Vec<Photo>,
}

#[derive(Default)]
pub struct Recherches {
    /// Photo cherchée par un clic sur la carte.
    pub photo: Option<Tache<Result<Option<Photo>, String>>>,
    /// La recherche en cours vient du requêteur (route, PR, distance) : la photo s'ouvre face à son cap.
    pub point_pr: bool,
    /// Position et indice éventuel d'un objet SIG vers lequel orienter la photo une fois trouvée.
    pub cible_sig: Option<(Option<usize>, LonLat)>,
    /// Photo demandée par son identifiant (identifiant, chargement).
    pub ouverture: Option<(String, ChargementPhoto)>,
    /// Cap de vision demandé par un favori (identifiant, degrés), à donner à sa photo quand elle s'ouvre.
    pub cap_demande: Option<(String, f64)>,
    /// Photos alentour de la photo ouverte, pour la navigation au sol.
    alentours: Option<Tache<AlentoursTrouves>>,
    /// Numéro de la dernière ouverture dont les alentours ont été cherchés : une recherche par photo ouverte.
    alentours_cherches: u64,
    /// Numéro d'ouverture de la photo affichée et instant où elle l'est devenue, pour différer la recherche alentour.
    alentours_affichee: Option<(u64, Instant)>,
    /// Paquet de fiches de la séquence demandé pour la navigation touche tenue : un seul à la fois.
    paquet: Option<Tache<Vec<Photo>>>,
    /// Identifiant de la photo pour laquelle un paquet a été demandé en dernier : une demande par photo de départ.
    paquet_demande_pour: Option<String>,
}

impl Recherches {
    /// Oublie les photos demandées et non encore reçues ; les alentours de la photo affichée seront cherchés à nouveau.
    pub fn abandonner(&mut self) {
        *self = Self::default();
    }

    /// Oublie la photo demandée par son identifiant, sauf si c'est `id`.
    pub fn abandonner_les_ouvertures_sauf(&mut self, id: &str) {
        self.ouverture.take_if(|(demandee, _)| demandee != id);
    }

    /// Vrai tant qu'une photo à ouvrir est attendue.
    pub fn photo_attendue(&self) -> bool {
        self.photo.is_some() || self.ouverture.is_some()
    }

    /// Cherche la photo la plus proche de `position` ; la dernière demande l'emporte.
    pub fn chercher_photo(
        &mut self,
        contexte: &Context,
        source: Source,
        position: LonLat,
        rayon_m: f64,
    ) {
        self.photo = Some(Tache::lancer(contexte, move || {
            let sequence = source.criteres.sequence.as_deref();
            let photos = source.photos_autour(position, rayon_m, sequence, LIMITE_CLIC)?;
            Ok(photos.into_iter().min_by(|a, b| {
                distance_m(position, a.position).total_cmp(&distance_m(position, b.position))
            }))
        }));
        self.point_pr = false;
        self.cible_sig = None;
        self.ouverture = None;
    }

    /// Cherche la photo à ouvrir pour un point localisé par le requêteur ; la dernière demande l'emporte.
    pub fn chercher_photo_au_point(&mut self, contexte: &Context, source: Source, point: PointPr) {
        self.photo = Some(Tache::lancer(contexte, move || {
            let sequence = source.criteres.sequence.as_deref();
            let photos = source.photos_autour(
                point.position,
                RAYON_POINT_PR_M,
                sequence,
                LIMITE_ALENTOURS,
            )?;
            Ok(
                choisir_photo_au_point(&photos, point.position, point.cap_pr_croissants_deg)
                    .cloned(),
            )
        }));
        self.point_pr = true;
        self.cible_sig = None;
        self.ouverture = None;
    }

    /// Vrai si les fiches de la séquence autour de `courante` peuvent être demandées. Une seule demande à la fois, et une
    /// seule par photo de départ : l'API n'est jamais rappelée en boucle.
    pub fn paquet_a_demander(&self, courante: &Photo) -> bool {
        courante.sequence.is_some()
            && self.paquet.is_none()
            && self.paquet_demande_pour.as_deref() != Some(&courante.id)
    }

    /// Demande les fiches de la séquence autour de `depart` : les photos suivantes ou précédentes selon le sens,
    /// en un seul appel ; en marche arrière, la recherche autour de la photo si cet appel ne donne pas la précédente.
    pub fn demander_paquet(
        &mut self,
        contexte: &Context,
        source: Source,
        sens: Sens,
        depart: Photo,
    ) {
        self.paquet_demande_pour = Some(depart.id.clone());
        self.paquet = Some(Tache::lancer(contexte, move || {
            // Un échec est ignoré : les fiches manquantes se demandent une à une, comme sans paquet.
            fiches_de_la_sequence(&source, sens, &depart).unwrap_or_default()
        }));
    }

    pub fn relever_paquet(&mut self) -> Option<Vec<Photo>> {
        let fiches = self.paquet.as_mut()?.relever();
        self.paquet.take_if(|tache| !tache.en_cours());
        fiches
    }

    /// Vrai une fois par photo ouverte, quand elle est affichée depuis [`DELAI_ALENTOURS`].
    pub fn alentours_a_chercher(&mut self, contexte: &Context, photo: &PhotoOuverte) -> bool {
        let generation = photo.generation();
        if photo.en_chargement() || generation == self.alentours_cherches {
            return false;
        }
        let depuis = match self.alentours_affichee {
            Some((numero, instant)) if numero == generation => instant,
            _ => {
                let maintenant = Instant::now();
                self.alentours_affichee = Some((generation, maintenant));
                maintenant
            }
        };
        if let Some(reste) = reste_avant_recherche(depuis, Instant::now()) {
            contexte.request_repaint_after(reste);
            return false;
        }
        true
    }

    /// Cherche les photos proches (même séquence ou non) ; remplace la recherche précédente, dont le résultat est ignoré.
    pub fn chercher_alentours(&mut self, contexte: &Context, source: Source, photo: &PhotoOuverte) {
        let (generation, fiche) = (photo.generation(), photo.fiche.clone());
        self.alentours_cherches = generation;
        self.alentours = Some(Tache::lancer(contexte, move || {
            // Chaque recherche peut échouer sans gêner l'autre : une erreur donne une liste vide.
            let autour = |rayon_m, sequence, limite| {
                source
                    .photos_autour(fiche.position, rayon_m, sequence, limite)
                    .unwrap_or_default()
            };
            let fiches = fiche
                .sequence
                .as_deref()
                .map(|sequence| autour(RAYON_SEQUENCE_M, Some(sequence), LIMITE_SEQUENCE))
                .unwrap_or_default();
            let filtre = source.criteres.sequence.as_deref();
            let toutes = autour(RAYON_ALENTOURS_M, filtre, LIMITE_ALENTOURS);
            AlentoursTrouves {
                generation,
                alentours: Alentours::trier(&fiche, fiches.clone(), toutes),
                fiches,
            }
        }));
    }

    pub fn relever_alentours(&mut self) -> Option<AlentoursTrouves> {
        let trouves = self.alentours.as_mut()?.relever();
        self.alentours.take_if(|tache| !tache.en_cours());
        trouves
    }
}

fn fiches_de_la_sequence(
    source: &Source,
    sens: Sens,
    depart: &Photo,
) -> Result<Vec<Photo>, String> {
    let Some(sequence) = &depart.sequence else {
        return Ok(Vec::new());
    };
    match sens {
        Sens::Avant => {
            source
                .api
                .photos_suivantes_de_la_sequence(&source.client, depart, TAILLE_PAQUET)
        }
        Sens::Arriere => {
            let precedentes = source
                .api
                .photos_precedentes_de_la_sequence(&source.client, depart, TAILLE_PAQUET)
                .unwrap_or_default();
            let voisine = depart.precedente.as_ref();
            if voisine.is_some_and(|v| precedentes.iter().any(|p| p.id == v.id)) {
                return Ok(precedentes);
            }
            source.photos_autour(
                depart.position,
                RAYON_SEQUENCE_M,
                Some(sequence),
                LIMITE_SEQUENCE,
            )
        }
    }
}

/// Temps qu'il reste à attendre avant de chercher les alentours d'une photo affichée depuis `depuis` ; `None` si
/// le délai est écoulé.
fn reste_avant_recherche(depuis: Instant, maintenant: Instant) -> Option<Duration> {
    DELAI_ALENTOURS
        .checked_sub(maintenant.saturating_duration_since(depuis))
        .filter(|reste| !reste.is_zero())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::essais::{photo_pour_essai, photo_prete_pour_essai};

    #[test]
    fn la_recherche_alentour_attend_que_la_photo_soit_affichee_depuis_un_moment() {
        let debut = Instant::now();
        assert_eq!(reste_avant_recherche(debut, debut), Some(DELAI_ALENTOURS));
        assert!(reste_avant_recherche(debut, debut + DELAI_ALENTOURS / 2).is_some());
        assert_eq!(reste_avant_recherche(debut, debut + DELAI_ALENTOURS), None);
    }

    #[test]
    fn les_alentours_sont_cherches_une_fois_par_photo_affichee() {
        let contexte = Context::default();
        let photo = photo_prete_pour_essai(None);
        let depuis_longtemps = Instant::now().checked_sub(DELAI_ALENTOURS * 2);
        let mut recherches = Recherches::default();
        assert!(!recherches.alentours_a_chercher(&contexte, &photo));
        recherches.alentours_affichee = depuis_longtemps.map(|t| (photo.generation(), t));
        assert!(!recherches.alentours_a_chercher(&contexte, &photo_pour_essai(None)));
        assert!(recherches.alentours_a_chercher(&contexte, &photo));
        recherches.alentours_cherches = photo.generation();
        assert!(!recherches.alentours_a_chercher(&contexte, &photo));
    }

    #[test]
    fn l_ouverture_d_une_autre_photo_s_abandonne() {
        let mut recherches = Recherches::default();
        for (gardee, attendu) in [("a", true), ("b", false)] {
            let chargement = Tache::lancer(&Context::default(), || Err("essai".to_owned()));
            recherches.ouverture = Some(("a".to_owned(), chargement));
            recherches.abandonner_les_ouvertures_sauf(gardee);
            assert_eq!(recherches.ouverture.is_some(), attendu);
        }
    }

    #[test]
    fn un_paquet_interrompu_n_empeche_pas_le_suivant() {
        let mut recherches = Recherches {
            paquet: Some(Tache::lancer(&Context::default(), || panic!("essai"))),
            ..Recherches::default()
        };
        let limite = Instant::now() + Duration::from_secs(5);
        while recherches.paquet.is_some() && Instant::now() < limite {
            assert!(recherches.relever_paquet().is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(recherches.paquet.is_none());
    }

    /// Source qu'aucune requête ne peut joindre.
    fn source_injoignable() -> Source {
        let application = services::Application {
            dossier_cache: "visura-essais",
            agent: "visura-essais",
        };
        Source {
            client: Arc::new(ClientWeb::new(application, None)),
            api: ApiPanoramax::depuis_site(Some("https://127.0.0.1:9")),
            criteres: FiltrePhotos::default(),
        }
    }

    #[test]
    fn une_nouvelle_recherche_oublie_l_objet_sig_vise() {
        let contexte = Context::default();
        let position = LonLat {
            lon: 5.04,
            lat: 47.32,
        };
        let point = PointPr {
            position,
            cap_pr_croissants_deg: Some(0.0),
        };
        let mut recherches = Recherches {
            cible_sig: Some((Some(0), position)),
            ..Recherches::default()
        };
        recherches.chercher_photo_au_point(&contexte, source_injoignable(), point);
        assert_eq!(recherches.cible_sig, None);
        assert!(recherches.point_pr);

        recherches.cible_sig = Some((Some(0), position));
        recherches.chercher_photo(&contexte, source_injoignable(), position, 30.0);
        assert_eq!(recherches.cible_sig, None);
        assert!(!recherches.point_pr);
    }

    #[test]
    fn un_seul_paquet_par_photo_de_depart() {
        let mut depart = photo_pour_essai(None).fiche;
        let mut recherches = Recherches::default();
        assert!(!recherches.paquet_a_demander(&depart), "sans séquence");
        depart.sequence = Some("séquence".to_owned());
        assert!(recherches.paquet_a_demander(&depart));
        recherches.paquet_demande_pour = Some(depart.id.clone());
        assert!(!recherches.paquet_a_demander(&depart));
        recherches.abandonner();
        assert!(recherches.paquet_a_demander(&depart));
    }
}
