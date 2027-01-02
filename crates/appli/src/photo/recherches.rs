// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos demandées et non encore reçues : photo à ouvrir, photos alentour, fiches de la séquence.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::{ApiPanoramax, Photo, carre_autour, distance_m};
use services::requeteur::PointPr;

use crate::filtres::FiltrePhotos;
use crate::photo::point_pr::{RAYON_POINT_PR_M, choisir_photo_au_point};
use crate::photo::voisines::{ChargementPhoto, Sens};
use crate::photo::zone_lue::{LIMITE_ZONE, RAYON_ZONE_M, ZoneLue};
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

    fn lire_la_zone(&self, centre: LonLat) -> Result<ZoneLue, String> {
        let sequence = self.criteres.sequence.as_deref();
        let recues =
            self.api
                .photos_autour(&self.client, centre, RAYON_ZONE_M, sequence, LIMITE_ZONE)?;
        Ok(ZoneLue::nouvelle(
            centre,
            recues,
            &self.criteres,
            Instant::now(),
        ))
    }
}

/// Photos trouvées autour d'une photo.
pub struct AlentoursTrouves {
    /// Numéro d'ouverture de cette photo.
    pub generation: u64,
    pub alentours: Alentours,
    /// Fiches complètes de sa séquence.
    pub fiches: Vec<Photo>,
    /// Zone qui a servi, à garder pour la photo suivante.
    zone: Option<Arc<ZoneLue>>,
}

/// Photos autour d'une photo : celles de sa séquence, puis toutes, plus près.
struct PhotosAlentour {
    de_la_sequence: Vec<Photo>,
    toutes: Vec<Photo>,
    zone: Option<Arc<ZoneLue>>,
}

/// Photos autour de `fiche`, tirées de la zone `connue` si elle suffit, sinon d'une nouvelle (`lire_la_zone`). Là où les
/// photos sont trop nombreuses pour une zone, `demander(rayon, séquence, limite)` les demande au plus juste. Une lecture
/// qui échoue ne donne rien : la photo suivante la retentera.
fn photos_alentour(
    fiche: &Photo,
    filtre: Option<&str>,
    connue: Option<Arc<ZoneLue>>,
    lire_la_zone: impl FnOnce() -> Result<ZoneLue, String>,
    demander: impl Fn(f64, Option<&str>, usize) -> Vec<Photo>,
) -> PhotosAlentour {
    let besoin = carre_autour(fiche.position, RAYON_SEQUENCE_M);
    let zone = connue
        .filter(|zone| zone.couvre(besoin, Instant::now()))
        .or_else(|| lire_la_zone().ok().map(Arc::new));
    let chercher = |rayon_m, sequence, limite| match &zone {
        Some(zone) => zone
            .photos_dans(carre_autour(fiche.position, rayon_m), sequence)
            .unwrap_or_else(|| demander(rayon_m, sequence, limite)),
        None => Vec::new(),
    };
    let sequence = fiche.sequence.as_deref();
    PhotosAlentour {
        de_la_sequence: sequence.map_or_else(Vec::new, |sequence| {
            chercher(RAYON_SEQUENCE_M, Some(sequence), LIMITE_SEQUENCE)
        }),
        toutes: chercher(RAYON_ALENTOURS_M, filtre, LIMITE_ALENTOURS),
        zone,
    }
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
    /// Dernière zone lue, où les alentours des photos suivantes se cherchent sans rien demander.
    zone: Option<Arc<ZoneLue>>,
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

    /// Vrai une fois par photo ouverte, quand elle est affichée depuis [`DELAI_ALENTOURS`] ; sans attendre au bout d'une
    /// séquence, où les alentours disent par où continuer.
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
        if !photo.au_bout_de_la_sequence()
            && let Some(reste) = reste_avant_recherche(depuis, Instant::now())
        {
            contexte.request_repaint_after(reste);
            return false;
        }
        true
    }

    /// Cherche les photos proches (même séquence ou non) ; remplace la recherche précédente, dont le résultat est ignoré.
    pub fn chercher_alentours(&mut self, contexte: &Context, source: Source, photo: &PhotoOuverte) {
        let (generation, fiche) = (photo.generation(), photo.fiche.clone());
        self.alentours_cherches = generation;
        let connue = self.zone.clone();
        self.alentours = Some(Tache::lancer(contexte, move || {
            let trouvees = photos_alentour(
                &fiche,
                source.criteres.sequence.as_deref(),
                connue,
                || source.lire_la_zone(fiche.position),
                // Chaque recherche peut échouer sans gêner l'autre : une erreur donne une liste vide.
                |rayon_m, sequence, limite| {
                    source
                        .photos_autour(fiche.position, rayon_m, sequence, limite)
                        .unwrap_or_default()
                },
            );
            let fiches = trouvees.de_la_sequence;
            AlentoursTrouves {
                generation,
                alentours: Alentours::trier(&fiche, fiches.clone(), trouvees.toutes),
                fiches,
                zone: trouvees.zone,
            }
        }));
    }

    pub fn relever_alentours(&mut self) -> Option<AlentoursTrouves> {
        let trouves = self.alentours.as_mut()?.relever();
        self.alentours.take_if(|tache| !tache.en_cours());
        if let Some(trouves) = &trouves {
            self.zone.clone_from(&trouves.zone);
        }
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
    use std::cell::Cell;

    use services::panoramax::Voisine;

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
        let mut photo = photo_prete_pour_essai(None);
        let voisine = Some(Voisine {
            id: "voisine".to_owned(),
            position: photo.fiche.position,
        });
        photo.fiche.precedente = voisine.clone();
        photo.fiche.suivante = voisine;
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
    fn au_bout_d_une_sequence_les_alentours_se_cherchent_sans_attendre() {
        let photo = photo_prete_pour_essai(None);
        assert!(Recherches::default().alentours_a_chercher(&Context::default(), &photo));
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

    /// Serveur d'essai : une route de 90 photos tous les 5 m, et le compte de ses lectures.
    struct Route {
        photos: Vec<Photo>,
        zones: Cell<usize>,
        exactes: Cell<usize>,
    }

    impl Route {
        fn nouvelle() -> Self {
            let modele = photo_pour_essai(None).fiche;
            let photos = (0..90)
                .map(|rang| Photo {
                    id: format!("photo {rang}"),
                    position: LonLat {
                        lon: 5.04,
                        lat: 47.32 + f64::from(rang) * 5.0 / 111_320.0,
                    },
                    sequence: Some(if rang % 3 == 0 { "autre" } else { "route" }.to_owned()),
                    ..modele.clone()
                })
                .collect();
            Self {
                photos,
                zones: Cell::new(0),
                exactes: Cell::new(0),
            }
        }

        fn autour(&self, centre: LonLat, rayon_m: f64, sequence: Option<&str>) -> Vec<Photo> {
            let carre = carre_autour(centre, rayon_m);
            let voulue = |p: &&Photo| {
                carre.contient(p.position)
                    && sequence.is_none_or(|s| p.sequence.as_deref() == Some(s))
            };
            self.photos.iter().filter(voulue).cloned().collect()
        }

        /// Alentours de la photo `rang` ; `pleine` : le serveur a trop de photos pour une zone.
        fn alentours(
            &self,
            rang: usize,
            connue: Option<Arc<ZoneLue>>,
            pleine: bool,
        ) -> PhotosAlentour {
            let fiche = &self.photos[rang];
            photos_alentour(
                fiche,
                None,
                connue,
                || {
                    self.zones.set(self.zones.get() + 1);
                    let recues = if pleine {
                        vec![fiche.clone(); LIMITE_ZONE]
                    } else {
                        self.autour(fiche.position, RAYON_ZONE_M, None)
                    };
                    let criteres = FiltrePhotos::default();
                    Ok(ZoneLue::nouvelle(
                        fiche.position,
                        recues,
                        &criteres,
                        Instant::now(),
                    ))
                },
                |rayon_m, sequence, _| {
                    self.exactes.set(self.exactes.get() + 1);
                    self.autour(fiche.position, rayon_m, sequence)
                },
            )
        }

        /// Avance de photo en photo, en vérifiant que chaque réponse est celle de la demande directe.
        fn parcourir(&self, pleine: bool) {
            let mut zone = None;
            for (rang, fiche) in self.photos.iter().enumerate() {
                let trouvees = self.alentours(rang, zone.take(), pleine);
                let ids =
                    |photos: &[Photo]| photos.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
                let attendues =
                    |rayon_m, sequence| ids(&self.autour(fiche.position, rayon_m, sequence));
                let sequence = fiche.sequence.as_deref();
                assert_eq!(
                    ids(&trouvees.de_la_sequence),
                    attendues(RAYON_SEQUENCE_M, sequence)
                );
                assert_eq!(ids(&trouvees.toutes), attendues(RAYON_ALENTOURS_M, None));
                zone = trouvees.zone;
            }
        }
    }

    #[test]
    fn avancer_sur_une_route_trouve_les_memes_photos_en_quelques_lectures() {
        let route = Route::nouvelle();
        route.parcourir(false);
        assert_eq!(route.exactes.get(), 0);
        assert!(route.zones.get() <= 7, "{} lectures", route.zones.get());
    }

    #[test]
    fn la_ou_les_photos_sont_trop_nombreuses_elles_se_demandent_au_plus_juste() {
        let route = Route::nouvelle();
        route.parcourir(true);
        assert_eq!(route.exactes.get(), 2 * route.photos.len());
        // La zone pleine est gardée : elle n'est pas redemandée à chaque photo
        assert!(route.zones.get() <= 7, "{} lectures", route.zones.get());
    }

    #[test]
    fn une_zone_illisible_ne_donne_rien_et_n_insiste_pas() {
        let fiche = photo_pour_essai(None).fiche;
        let trouvees = photos_alentour(
            &fiche,
            None,
            None,
            || Err("essai".to_owned()),
            |_, _, _| panic!("aucune autre demande"),
        );
        assert!(trouvees.toutes.is_empty() && trouvees.zone.is_none());
    }

    #[test]
    fn un_changement_de_filtre_oublie_la_zone() {
        let route = Route::nouvelle();
        let mut recherches = Recherches {
            zone: route.alentours(0, None, false).zone,
            ..Recherches::default()
        };
        assert!(recherches.zone.is_some());
        recherches.abandonner();
        assert!(recherches.zone.is_none());
    }
}
