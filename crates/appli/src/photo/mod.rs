// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photo affichée : sa fiche, la vue, et le chargement de ses images (SD d'abord, puis HD entière ou tuiles HD).

pub mod barre_lecture;
pub mod barre_photo;
pub mod capture;
pub mod carte_dates;
pub mod commandes_photo;
pub mod dates;
pub mod echecs;
pub mod etiquette_instance;
pub mod fichier_image;
pub mod lecteur;
pub mod lieu_photo;
pub mod memoire_images;
pub mod mouvement;
pub mod navigation_sol;
pub mod panorama;
pub mod photo_absente;
pub mod photo_gardee;
pub mod point_pr;
pub mod recherches;
pub mod reglage_image;
pub mod rendu_photo;
pub mod table_couches;
pub mod telechargement;
pub mod vignettes;
pub mod visionneuse;
pub mod voisines;
mod zone_lue;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use coeur::vue::{Vue, normaliser_angle};
use geo::geodesie::LonLat;
use services::panoramax::{Photo, Projection, Voisine};

use crate::photo::echecs::Echecs;
use crate::photo::rendu_photo::{
    COUCHES_MAX, COUCHES_SECOND, Envoi, FileEnvois, Grille, Image, Panneau, Parametres,
    ProjectionImage, base_en_attente, table_sans_envois_en_attente,
};
use crate::photo::table_couches::{ENTREES_MAX, TableCouches};
#[cfg(test)]
use crate::photo::telechargement::Cote;
use crate::photo::telechargement::{Contenu, Demande, Resultat, Telechargeur};
use coeur::dessus::projection::lignes_de_tuiles_du_sol;

/// Champ horizontal supposé d'une photo classique dont le champ est inconnu. Affichage seulement : aucune mesure ne
/// doit s'y fier.
const CHAMP_PLAN_DEFAUT_DEG: f64 = 70.0;
/// Champ vertical d'ouverture d'une photo à 360°.
pub(crate) const CHAMP_OUVERTURE_DEG: f64 = 70.0;
/// Plus grande dimension d'une image HD entière affichée.
const DIMENSION_HD_MAX: u32 = 8192;
/// Rapport largeur/hauteur de la zone d'affichage avant sa première image.
const RAPPORT_PAR_DEFAUT: f64 = 1.5;
/// Couleur hors de l'image d'une photo classique.
const FOND_NEUTRE: [f32; 3] = [0.12, 0.12, 0.12];

/// Direction regardée en repère absolu : à garder d'une photo à la suivante.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regard {
    /// Cap en radians depuis le nord vers l'est.
    pub cap: f64,
    pub tangage: f64,
    pub champ_vertical: f64,
}

impl Regard {
    /// Même tangage et même champ, mais face au cap de la photo `fiche` (sans cap : supposée vers le nord).
    pub fn face_au_cap(self, fiche: &Photo) -> Regard {
        Regard {
            cap: fiche.cap.unwrap_or(0.0).to_radians(),
            ..self
        }
    }

    /// Même tangage et même champ, mais dos au cap de la photo `fiche` : vers l'arrière du véhicule.
    pub fn dos_au_cap(self, fiche: &Photo) -> Regard {
        let face = self.face_au_cap(fiche);
        Regard {
            cap: face.cap + std::f64::consts::PI,
            ..face
        }
    }
}

/// Vrai si la vue, de lacet `lacet` (radians, relatif au cap de la photo), regarde vers l'arrière du véhicule : à plus
/// de 90° de son cap.
pub fn regarde_vers_l_arriere(lacet: f64) -> bool {
    normaliser_angle(lacet).abs() > std::f64::consts::FRAC_PI_2
}

/// Deux ouvertures plus rapprochées que ceci sont un défilement. La lecture à 1 photo par seconde n'en est pas un.
const ENCHAINEMENT: Duration = Duration::from_millis(900);
/// Élévation (degrés) sous laquelle le centre de la vue est sur le véhicule, dont le contour commence vers −25° à l'avant
/// et à l'arrière : valeur de départ, à ajuster à l'essai.
const REGARD_VERS_LE_VEHICULE_DEG: f64 = -25.0;
/// Pendant un défilement, la haute définition n'est demandée que si l'on reste ce temps sur la photo.
const ATTENTE_HD: Duration = Duration::from_millis(600);

/// Attente avant de demander la haute définition d'une photo ouverte `ecart` après la précédente : une photo seulement
/// traversée ne fait ni télécharger ni décoder ses tuiles.
pub fn attente_hd(ecart: Option<Duration>) -> Duration {
    match ecart {
        Some(ecart) if ecart < ENCHAINEMENT => ATTENTE_HD,
        _ => Duration::ZERO,
    }
}

/// Vrai si la dernière photo, ouverte à `derniere` et `ecart` après la précédente, fait partie d'un défilement encore en
/// cours.
pub fn defilement_en_cours(
    derniere: Option<Instant>,
    ecart: Option<Duration>,
    maintenant: Instant,
) -> bool {
    ecart.is_some_and(|ecart| ecart < ENCHAINEMENT)
        && derniere.is_some_and(|d| maintenant.saturating_duration_since(d) < ENCHAINEMENT)
}

/// Photo d'une autre séquence, proche de la photo ouverte.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoProche {
    pub id: String,
    pub position: LonLat,
    pub date: Option<String>,
    pub sequence: Option<String>,
    pub url_vignette: Option<String>,
    /// Ses voisines dans sa propre séquence.
    pub precedente: Option<Voisine>,
    pub suivante: Option<Voisine>,
}

/// Photos proches de la photo ouverte, rangées selon leur séquence ; vides tant que la recherche n'a pas répondu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alentours {
    /// Photos de la même séquence, sans la photo ouverte.
    pub meme_sequence: Vec<Voisine>,
    pub autres_sequences: Vec<PhotoProche>,
}

impl Alentours {
    /// Range les photos trouvées autour de `fiche` : `de_la_sequence` vient de la recherche dans sa séquence, `toutes`
    /// de la recherche toutes séquences. La même séquence réunit les photos de la séquence des deux listes, sans doublon
    /// ni `fiche` elle-même ; les autres séquences viennent de `toutes`.
    pub fn trier(fiche: &Photo, de_la_sequence: Vec<Photo>, toutes: Vec<Photo>) -> Self {
        let mut alentours = Self::default();
        let mut deja_vues = HashSet::from([fiche.id.clone()]);
        let meme_sequence =
            |photo: &Photo| fiche.sequence.is_some() && photo.sequence == fiche.sequence;
        let candidates = de_la_sequence
            .into_iter()
            .chain(toutes.iter().filter(|p| meme_sequence(p)).cloned());
        for photo in candidates {
            if deja_vues.insert(photo.id.clone()) {
                alentours.meme_sequence.push(Voisine {
                    id: photo.id,
                    position: photo.position,
                });
            }
        }
        let autres = toutes
            .into_iter()
            .filter(|p| p.id != fiche.id && !meme_sequence(p));
        for photo in autres {
            alentours.autres_sequences.push(PhotoProche {
                id: photo.id,
                position: photo.position,
                date: photo.date,
                sequence: photo.sequence,
                url_vignette: photo.url_vignette,
                precedente: photo.precedente,
                suivante: photo.suivante,
            });
        }
        alentours
    }
}

pub struct PhotoOuverte {
    pub fiche: Photo,
    /// Photos proches, pour la navigation au sol.
    pub alentours: Alentours,
    pub vue: Vue,
    /// Panneau qui l'affiche.
    panneau: Panneau,
    generation: u64,
    envois: FileEnvois,
    table: Option<TableCouches>,
    grille: Option<Grille>,
    limite_texture: u32,
    /// Image SD chargée avant l'ouverture, pas encore affichée.
    sd_prete: Option<Arc<Image>>,
    /// Image SD reçue, gardée pour reprendre la photo sans la retélécharger (pas la HD).
    sd_gardee: Option<Arc<Image>>,
    sd_recue: bool,
    hd_entiere_recue: bool,
    /// Vrai tant que des images HD restent à charger pour la vue courante.
    hd_manquante: bool,
    /// Aucune image HD n'est demandée avant cet instant (voir [`attente_hd`]).
    hd_pas_avant: Option<Instant>,
    /// Aucune image HD n'est demandée, même celles des voisines : une lecture rapide est en cours.
    hd_suspendue: bool,
    /// Largeur / hauteur de la zone d'affichage à la dernière image.
    rapport: f64,
    /// Rapport largeur/hauteur de l'image SD (photos classiques), connu à son arrivée.
    rapport_image: Option<f64>,
    /// Images HD qui n'ont pas pu se charger : la SD reste à leur place.
    echecs: Echecs<Contenu>,
    /// La vue du dessus est allumée : les tuiles HD du sol (moitié basse du panorama) sont demandées en plus de celles
    /// que la vue regarde.
    sol_demande: bool,
    /// Places du panorama dont les tuiles HD sont demandées même hors de la vue.
    places_en_plus: Vec<(f64, f64)>,
    /// Toutes les tuiles du sol ne tiennent pas dans la carte graphique avec celles que la vue regarde.
    sol_tronque: bool,
    /// Tuiles HD des photos voisines, demandées par la vue du dessus (« Véhicule masqué ») : à la suite des demandes de la
    /// photo, une seule liste par image.
    demandes_voisines: Vec<Demande>,
    /// Adresses des tuiles HD à garder en mémoire pour la photo d'après.
    adresses_d_avance: Vec<String>,
    /// Résultats des tuiles des voisines reçus, à remettre à la vue du dessus.
    resultats_voisines: Vec<Resultat>,
    /// Raison pour laquelle la photo ne peut pas être affichée.
    pub erreur: Option<String>,
}

impl PhotoOuverte {
    /// Donne l'image SD déjà chargée : elle s'affiche dès l'image suivante.
    pub fn avec_sd(mut self, sd: Option<Arc<Image>>) -> Self {
        self.sd_prete = sd;
        self
    }

    /// Ne demande aucune image HD avant `instant`.
    pub fn avec_hd_a_partir_de(mut self, instant: Instant) -> Self {
        self.hd_pas_avant = Some(instant);
        self
    }

    /// Suspend (ou reprend) toutes les demandes d'images HD ; celles en attente sont abandonnées.
    pub fn suspendre_la_hd(&mut self, suspendue: bool) {
        self.hd_suspendue = suspendue;
    }

    /// Temps qui reste avant de demander la haute définition ; `None` quand elle peut l'être.
    pub fn reste_avant_hd(&self, maintenant: Instant) -> Option<Duration> {
        let reste = self.hd_pas_avant?.checked_duration_since(maintenant)?;
        (!reste.is_zero()).then_some(reste)
    }

    /// Temps qui reste avant que les demandes d'images changent d'elles-mêmes : haute définition permise, ou nouvel
    /// essai d'une image en échec.
    pub fn reste_avant_une_demande(&self, maintenant: Instant) -> Option<Duration> {
        [
            self.reste_avant_hd(maintenant),
            self.echecs.reste(maintenant),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Ouvre une photo. `generation` est propre à cette ouverture ; `regard` est celui de la photo précédente.
    pub fn ouvrir(
        fiche: Photo,
        generation: u64,
        limite_texture: u32,
        regard: Option<Regard>,
    ) -> Self {
        Self::ouvrir_dans(
            Panneau::Principal,
            fiche,
            generation,
            limite_texture,
            regard,
        )
    }

    /// Ouvre la photo du second panneau : moins de couches de tuiles HD, sans regard à reprendre.
    pub fn ouvrir_dans_le_second_panneau(
        fiche: Photo,
        generation: u64,
        limite_texture: u32,
    ) -> Self {
        Self::ouvrir_dans(Panneau::Second, fiche, generation, limite_texture, None)
    }

    fn ouvrir_dans(
        panneau: Panneau,
        fiche: Photo,
        generation: u64,
        limite_texture: u32,
        regard: Option<Regard>,
    ) -> Self {
        let grille = grille_utilisable(&fiche, limite_texture);
        let couches_max = match panneau {
            Panneau::Principal => COUCHES_MAX,
            Panneau::Second => COUCHES_SECOND,
        };
        let couches = grille.map_or(0, |g| ((g.colonnes * g.lignes) as usize).min(couches_max));
        let table = grille.map(|g| TableCouches::new(g.colonnes, g.lignes, couches));
        let envois = vec![Envoi::NouvellePhoto { grille, couches }];
        let vue = match (fiche.projection, regard) {
            (Projection::Equirectangulaire, Some(regard)) => Vue {
                lacet: normaliser_angle(regard.cap - fiche.cap.unwrap_or(0.0).to_radians()),
                tangage: regard.tangage,
                champ_vertical: regard.champ_vertical,
                roulis: 0.0,
            },
            _ => Vue {
                lacet: 0.0,
                tangage: 0.0,
                champ_vertical: CHAMP_OUVERTURE_DEG.to_radians(),
                roulis: 0.0,
            },
        };
        Self {
            fiche,
            alentours: Alentours::default(),
            vue,
            panneau,
            generation,
            envois: Arc::new(Mutex::new(envois)),
            table,
            grille,
            limite_texture,
            sd_prete: None,
            sd_gardee: None,
            sd_recue: false,
            hd_entiere_recue: false,
            hd_manquante: false,
            hd_pas_avant: None,
            hd_suspendue: false,
            rapport: RAPPORT_PAR_DEFAUT,
            rapport_image: None,
            echecs: Echecs::default(),
            sol_demande: false,
            places_en_plus: Vec::new(),
            sol_tronque: false,
            demandes_voisines: Vec::new(),
            adresses_d_avance: Vec::new(),
            resultats_voisines: Vec::new(),
            erreur: None,
        }
    }

    /// Reprend la forme de l'écran de la photo remplacée : sans elle, le cône de la carte change de largeur le temps que
    /// la visionneuse dessine la nouvelle photo.
    pub fn avec_rapport_de(mut self, ancienne: Option<&Self>) -> Self {
        if let Some(ancienne) = ancienne {
            self.rapport = ancienne.rapport;
        }
        self
    }

    /// Demande (ou non) les tuiles HD du sol, que la vue du dessus lit : moitié basse du panorama, toutes les colonnes.
    pub fn demander_le_sol(&mut self, voulu: bool) {
        // Le sol vient d'être demandé : `hd_manquante`, calculé sans lui, ne vaut plus jusqu'au prochain `avancer`.
        if voulu && !self.sol_demande {
            self.hd_manquante = true;
        }
        self.sol_demande = voulu;
    }

    /// Demande les tuiles HD de ces places (0 à 1 en largeur et en hauteur du panorama), même hors de la vue : une couche
    /// de la photo les copie.
    pub fn demander_les_places(&mut self, places: &[(f64, f64)]) {
        if self.places_en_plus != places {
            // Comme pour le sol
            self.hd_manquante |= !places.is_empty();
            self.places_en_plus = places.to_vec();
        }
    }

    /// Remplace les demandes de tuiles HD des photos voisines (vue du dessus), de la plus à la moins urgente. Elles partent
    /// une fois la SD de la photo reçue, après ses tuiles visibles ou en alternance avec elles
    /// (`demandes_avec_les_voisines`) ; elles sont abandonnées avec elle si la photo change.
    /// Une liste vide les retire.
    pub fn definir_demandes_voisines(&mut self, demandes: Vec<Demande>) {
        self.demandes_voisines = demandes;
    }

    /// Remplace les adresses des tuiles HD à garder en mémoire pour la photo d'après : téléchargées une fois que plus rien
    /// ne manque à celle-ci.
    pub fn definir_adresses_d_avance(&mut self, adresses: Vec<String>) {
        self.adresses_d_avance = adresses;
    }

    /// Résultats des tuiles des voisines arrivés depuis le dernier appel : à remettre à la vue du dessus.
    pub fn prendre_resultats_voisines(&mut self) -> Vec<Resultat> {
        std::mem::take(&mut self.resultats_voisines)
    }

    /// Une fois le panorama de la photo dans la carte graphique (sa base y est), la table des tuiles HD qui y sont et le
    /// nombre d'images HD du sol (tuiles, ou image entière) ; `None` avant. C'est ce que lit la vue du dessus : une tuile du
    /// ciel, reçue en tournant la photo, ne compte pas, elle la ferait redessiner pour rien.
    pub fn panorama_pret(&self) -> Option<([i32; ENTREES_MAX], usize)> {
        if self.en_chargement() || self.erreur.is_some() {
            return None;
        }
        let file = self.envois.lock().unwrap_or_else(PoisonError::into_inner);
        if base_en_attente(&file) {
            return None;
        }
        let table = table_sans_envois_en_attente(&self.table(), &file);
        let (colonnes, lignes) =
            (self.fiche.grille.as_ref()).map_or((0, 0), |grille| (grille.colonnes, grille.lignes));
        let images_hd = tuiles_du_sol(colonnes, lignes)
            .filter(|(colonne, ligne)| {
                let couche = table.get((ligne * colonnes + colonne) as usize);
                couche.is_some_and(|&couche| couche >= 0)
            })
            .count()
            + usize::from(self.hd_entiere_recue);
        Some((table, images_hd))
    }

    /// Vrai quand toutes les tuiles du sol demandées par la vue du dessus sont dans la carte graphique (celles qui ont
    /// échoué ne sont plus attendues).
    pub fn sol_complet(&self) -> bool {
        self.sol_demande
            && !self.sol_tronque
            && self.sd_recue
            && !self.hd_manquante
            && !self.envois_en_attente()
    }

    pub fn panneau(&self) -> Panneau {
        self.panneau
    }

    /// Numéro de cette ouverture.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn envois(&self) -> FileEnvois {
        Arc::clone(&self.envois)
    }

    /// Vrai tant que des envois attendent d'être appliqués à la carte graphique (ils le sont par étapes) : la
    /// visionneuse doit alors redemander un dessin.
    pub fn envois_en_attente(&self) -> bool {
        !self
            .envois
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    /// Direction regardée, en repère absolu.
    pub fn regard(&self) -> Regard {
        Regard {
            cap: self.cap_regarde(),
            tangage: self.vue.tangage,
            champ_vertical: self.vue.champ_vertical,
        }
    }

    /// Cap du centre de la vue, en radians depuis le nord. Sans cap dans la fiche, la photo est supposée vers le nord.
    pub fn cap_regarde(&self) -> f64 {
        self.cap_photo() + self.vue.lacet
    }

    /// Cap du centre de la photo, en radians (0 si la fiche n'en donne pas).
    pub fn cap_photo(&self) -> f64 {
        self.fiche.cap.unwrap_or(0.0).to_radians()
    }

    /// Vrai si la séquence s'arrête à cette photo, dans un sens au moins.
    pub fn au_bout_de_la_sequence(&self) -> bool {
        self.fiche.precedente.is_none() || self.fiche.suivante.is_none()
    }

    /// Largeur / hauteur de la zone où la photo a été affichée.
    pub fn rapport(&self) -> f64 {
        self.rapport
    }

    /// Champ horizontal de la vue, en radians.
    pub fn champ_horizontal(&self) -> f64 {
        self.vue.champ_horizontal(self.rapport)
    }

    /// Vrai tant que l'image SD n'est pas là et qu'elle n'a pas échoué.
    pub fn en_chargement(&self) -> bool {
        !self.sd_recue && self.erreur.is_none()
    }

    /// Vrai tant que la haute définition est attendue.
    pub fn hd_en_cours(&self) -> bool {
        self.hd_manquante
    }

    fn champ_plan(&self) -> f64 {
        match self.fiche.projection {
            Projection::Plane {
                champ_horizontal: Some(champ),
            } => champ.to_radians(),
            _ => CHAMP_PLAN_DEFAUT_DEG.to_radians(),
        }
    }

    /// Projection de l'image pour le shader.
    pub fn projection(&self) -> ProjectionImage {
        match self.fiche.projection {
            Projection::Equirectangulaire => ProjectionImage::Equirectangulaire,
            Projection::Plane { .. } => ProjectionImage::Plane {
                champ_horizontal: self.champ_plan(),
            },
        }
    }

    pub fn est_a_360(&self) -> bool {
        self.fiche.projection == Projection::Equirectangulaire
    }

    pub fn parametres(&self, rapport: f64, taille_pixels: [f32; 2]) -> Parametres {
        Parametres {
            vehicule_masque: false,
            vue: self.vue,
            rapport,
            decentrage: [0.0, 0.0],
            taille_pixels,
            projection: self.projection(),
            fond: FOND_NEUTRE,
            reglage: [1.0, 1.0],
        }
    }

    /// Table des tuiles pour le shader.
    pub fn table(&self) -> [i32; ENTREES_MAX] {
        self.table
            .as_ref()
            .map_or([-1; ENTREES_MAX], TableCouches::uniforme)
    }

    /// Vrai si l'image HD entière peut s'afficher : photo sans tuiles utilisables, dimensions connues et acceptées
    /// par la carte graphique.
    fn hd_entiere_possible(&self) -> bool {
        let limite = DIMENSION_HD_MAX.min(self.limite_texture);
        self.table.is_none()
            && self.fiche.url_hd.is_some()
            && self
                .fiche
                .dimensions
                .is_some_and(|(largeur, hauteur)| largeur.max(hauteur) <= limite)
    }

    fn envoyer(&self, envoi: Envoi) {
        self.envois
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(envoi);
    }

    /// Prend les images arrivées. À faire en tête d'image, avant la vue du dessus : elle prend aussitôt les tuiles des
    /// voisines, sans attendre une image de plus.
    pub fn relever_les_images(&mut self, telechargeur: &Telechargeur) {
        for resultat in telechargeur.relever() {
            if resultat.generation == self.generation {
                self.recevoir(resultat, self.rapport);
            }
        }
    }

    /// Demande les images qui manquent pour la vue courante (`rapport` : largeur/hauteur de la zone d'affichage).
    pub fn demander_les_images(&mut self, telechargeur: &Telechargeur, rapport: f64) {
        self.rapport = rapport;
        if let Some(image) = self.sd_prete.take() {
            self.accepter(Contenu::Sd, image, rapport);
        }
        if self.erreur.is_some() {
            telechargeur.demander(self.generation, Vec::new());
            return;
        }
        let demandes = self.demandes_du_moment(rapport, Instant::now());
        telechargeur.demander(self.generation, demandes);
        if self.sd_recue && !self.hd_suspendue && !self.adresses_d_avance.is_empty() {
            telechargeur.garder_d_avance(std::mem::take(&mut self.adresses_d_avance));
        }
    }

    /// Les demandes à faire à l'instant `maintenant` : la SD tout de suite, le reste après l'attente de la HD,
    /// et rien d'autre si elle est suspendue. `hd_manquante` reste vrai pendant cette attente : la photo n'est pas complète.
    fn demandes_du_moment(&mut self, rapport: f64, maintenant: Instant) -> Vec<Demande> {
        self.echecs.relacher(maintenant);
        let demandes = self.demandes_avec_les_voisines(rapport);
        if self.sd_recue && (self.hd_suspendue || self.reste_avant_hd(maintenant).is_some()) {
            return Vec::new();
        }
        demandes
    }

    /// Toutes les demandes de cette image, en une seule liste : ce que la photo montre, les voisines (seulement une fois la
    /// SD reçue), puis le reste du sol, que seule la vue du dessus lit. Vue tournée vers le véhicule, les voisines
    /// alternent avec la photo : ce sont elles que l'on regarde. `hd_manquante` ne compte que les demandes de la photo :
    /// celles des voisines ne retardent pas sa « fin du HD ».
    fn demandes_avec_les_voisines(&mut self, rapport: f64) -> Vec<Demande> {
        let (visibles, reste_du_sol) = self.demandes_de_la_photo(rapport);
        self.hd_manquante = self.sd_recue && !(visibles.is_empty() && reste_du_sol.is_empty());
        if !self.sd_recue {
            return visibles;
        }
        let voisines = self.demandes_voisines.iter().cloned();
        let mut demandes = if self.vue.tangage < REGARD_VERS_LE_VEHICULE_DEG.to_radians() {
            alterner(visibles, voisines)
        } else {
            visibles.into_iter().chain(voisines).collect()
        };
        demandes.extend(reste_du_sol);
        demandes
    }

    /// Image SD reçue, ou donnée à l'ouverture et pas encore envoyée : à garder pour qu'une réouverture ne la retélécharge pas.
    pub fn sd_gardee(&self) -> Option<Arc<Image>> {
        let prete = || self.sd_prete.clone().filter(|image| image_valide(image));
        self.sd_gardee.clone().or_else(prete)
    }

    fn recevoir(&mut self, resultat: Resultat, rapport_ecran: f64) {
        if matches!(resultat.contenu, Contenu::TuileVoisine(..)) {
            self.resultats_voisines.push(resultat);
            return;
        }
        match resultat.image {
            Ok(image) => self.accepter(resultat.contenu, Arc::new(image), rapport_ecran),
            Err(raison) => self.echec(resultat.contenu, raison),
        }
    }

    fn accepter(&mut self, contenu: Contenu, image: Arc<Image>, rapport_ecran: f64) {
        if !image_valide(&image) {
            self.echec(contenu, "image vide".to_owned());
            return;
        }
        match contenu {
            Contenu::Sd => {
                self.sd_gardee = Some(Arc::clone(&image));
                self.sd_recue = true;
                self.rapport_image = Some(f64::from(image.largeur) / f64::from(image.hauteur));
                if !self.hd_entiere_recue {
                    self.envoyer(Envoi::Base(Arc::clone(&image)));
                }
                if let (Some(rapport_image), false) = (self.rapport_image, self.est_a_360()) {
                    // Photo classique : on l'ouvre avec l'image entière visible.
                    self.vue = Vue::cadrer_plan(self.champ_plan(), rapport_image, rapport_ecran);
                }
            }
            Contenu::HdEntiere => {
                self.hd_entiere_recue = true;
                self.envoyer(Envoi::Base(image));
            }
            // Les tuiles des voisines vont à la vue du dessus (`recevoir`), jamais ici.
            Contenu::TuileVoisine(..) => {}
            Contenu::Tuile(colonne, ligne) => {
                let (Some(table), Some(grille)) = (&mut self.table, self.grille) else {
                    return;
                };
                if image.largeur > grille.largeur_tuile || image.hauteur > grille.hauteur_tuile {
                    self.echecs.abandonner(contenu);
                    return;
                }
                let couche = table.attribuer((colonne, ligne));
                self.envoyer(Envoi::Tuile { couche, image });
            }
        }
    }

    fn echec(&mut self, contenu: Contenu, raison: String) {
        if contenu == Contenu::Sd {
            self.erreur = Some(format!("Cette photo ne peut pas être chargée : {raison}."));
        } else {
            self.echecs.noter(contenu, Instant::now());
        }
    }

    /// Toutes les images de la photo à télécharger.
    #[cfg(test)]
    fn demandes(&mut self, rapport: f64) -> Vec<Demande> {
        let (mut demandes, reste_du_sol) = self.demandes_de_la_photo(rapport);
        demandes.extend(reste_du_sol);
        demandes
    }

    /// Images de la photo à télécharger, de la plus urgente à la moins urgente : ce que la vue montre, puis le reste du
    /// sol si la vue du dessus le demande.
    fn demandes_de_la_photo(&mut self, rapport: f64) -> (Vec<Demande>, Vec<Demande>) {
        if !self.sd_recue {
            let sd = Demande {
                contenu: Contenu::Sd,
                url: self.fiche.url_sd.clone(),
            };
            return (vec![sd], Vec::new());
        }
        let mut demandes = Vec::new();
        let mut reste_du_sol = Vec::new();
        if let (Some(table), Some(grille)) = (&mut self.table, &self.fiche.grille) {
            let mut visibles = self
                .vue
                .tuiles_visibles(rapport, grille.colonnes, grille.lignes);
            for &place in &self.places_en_plus {
                let tuile = tuile_de(place, grille.colonnes, grille.lignes);
                if !visibles.contains(&tuile) {
                    visibles.push(tuile);
                }
            }
            let nombre_visibles = visibles.len();
            if self.sol_demande {
                for tuile in tuiles_du_sol(grille.colonnes, grille.lignes) {
                    if !visibles[..nombre_visibles].contains(&tuile) {
                        visibles.push(tuile);
                    }
                }
            }
            // Ce que la vue montre passe avant le sol, dont la fin (sous le véhicule) est sacrifiée.
            self.sol_tronque = self.sol_demande && visibles.len() > table.capacite();
            visibles.truncate(table.capacite());
            table.marquer_visibles(&visibles);
            for (rang, (c, l)) in visibles.into_iter().enumerate() {
                let contenu = Contenu::Tuile(c, l);
                if table.contient((c, l)) || self.echecs.ecarte(&contenu) {
                    continue;
                }
                let liste = if rang < nombre_visibles {
                    &mut demandes
                } else {
                    &mut reste_du_sol
                };
                liste.push(Demande {
                    contenu,
                    url: grille.url(c, l),
                });
            }
        } else if self.hd_entiere_possible()
            && !self.hd_entiere_recue
            && !self.echecs.ecarte(&Contenu::HdEntiere)
            && let Some(url) = &self.fiche.url_hd
        {
            demandes.push(Demande {
                contenu: Contenu::HdEntiere,
                url: url.clone(),
            });
        }
        (demandes, reste_du_sol)
    }
}

/// Une demande de `premieres`, une de `secondes`, et ainsi de suite ; la fin de la plus longue suit.
fn alterner(premieres: Vec<Demande>, secondes: impl Iterator<Item = Demande>) -> Vec<Demande> {
    let mut secondes = secondes.fuse();
    let mut demandes = Vec::new();
    for premiere in premieres {
        demandes.push(premiere);
        demandes.extend(secondes.next());
    }
    demandes.extend(secondes);
    demandes
}

/// Tuile (colonne, ligne) d'une place du panorama, qui boucle en largeur.
fn tuile_de((x, y): (f64, f64), colonnes: u32, lignes: u32) -> (u32, u32) {
    let rang = |part: f64, nombre: u32| ((part * f64::from(nombre)) as u32).min(nombre - 1);
    (rang(x.rem_euclid(1.0), colonnes), rang(y, lignes))
}

/// Tuiles (colonne, ligne) du sol vu d'une caméra basse : les lignes de la moitié basse du panorama sous −7°, toutes les
/// colonnes.
fn tuiles_du_sol(colonnes: u32, lignes: u32) -> impl Iterator<Item = (u32, u32)> {
    lignes_de_tuiles_du_sol(lignes).flat_map(move |ligne| (0..colonnes).map(move |c| (c, ligne)))
}

pub fn image_valide(image: &Image) -> bool {
    image.largeur > 0
        && image.hauteur > 0
        && image.rgba.len() == 4 * image.largeur as usize * image.hauteur as usize
}

/// Grille de tuiles que la carte graphique et le shader acceptent ; sinon la photo reste en SD (ou en HD entière).
pub fn grille_utilisable(fiche: &Photo, limite_texture: u32) -> Option<Grille> {
    let g = fiche.grille.as_ref()?;
    let utilisable = fiche.projection == Projection::Equirectangulaire
        && g.colonnes * g.lignes <= ENTREES_MAX as u32
        && g.largeur_tuile.max(g.hauteur_tuile) <= limite_texture;
    utilisable.then_some(Grille {
        largeur_tuile: g.largeur_tuile,
        hauteur_tuile: g.hauteur_tuile,
        colonnes: g.colonnes,
        lignes: g.lignes,
    })
}

/// Fiches de photo pour les essais.
#[cfg(test)]
pub mod essais {
    use geo::geodesie::LonLat;
    use services::panoramax::{GrilleTuiles, Photo, Projection};

    use super::{PhotoOuverte, Regard};

    pub fn fiche(projection: Projection, cap: Option<f64>) -> Photo {
        Photo {
            id: "00000000-0000-0000-0000-000000000001".to_owned(),
            sequence: None,
            position: LonLat {
                lon: 5.04,
                lat: 47.32,
            },
            cap,
            date: None,
            producteur: None,
            compte: None,
            fournisseurs: Vec::new(),
            appareil: None,
            precision_horizontale: None,
            cap_precis: None,
            precision_declaree: None,
            correction_differentielle: false,
            altitude_ellipsoidale: None,
            licence: None,
            projection,
            dimensions: None,
            url_sd: "http://127.0.0.1:9/sd.jpg".to_owned(),
            url_hd: Some("http://127.0.0.1:9/hd.jpg".to_owned()),
            url_vignette: None,
            grille: None,
            precedente: None,
            suivante: None,
            rang: None,
            site: None,
        }
    }

    /// Fiche à 360° découpée en 8 × 4 tuiles de 720 pixels.
    pub fn fiche_a_360(cap: Option<f64>) -> Photo {
        Photo {
            grille: Some(GrilleTuiles {
                gabarit: "http://127.0.0.1:9/{TileCol}_{TileRow}.jpg".to_owned(),
                largeur_tuile: 720,
                hauteur_tuile: 720,
                colonnes: 8,
                lignes: 4,
            }),
            dimensions: Some((5760, 2880)),
            ..fiche(Projection::Equirectangulaire, cap)
        }
    }

    /// Photo à 360° dont l'image SD est arrivée : elle réagit aux gestes.
    pub fn photo_prete_pour_essai(cap: Option<f64>) -> PhotoOuverte {
        PhotoOuverte {
            sd_recue: true,
            ..photo_pour_essai(cap)
        }
    }

    /// Photo prête dont toutes les images sont déjà sur la carte graphique.
    pub fn photo_affichee_pour_essai(cap: Option<f64>) -> PhotoOuverte {
        PhotoOuverte {
            envois: super::FileEnvois::default(),
            ..photo_prete_pour_essai(cap)
        }
    }

    /// Photo à 360° ouverte, de cap donné, sans réseau.
    pub fn photo_pour_essai(cap: Option<f64>) -> PhotoOuverte {
        PhotoOuverte::ouvrir(fiche_a_360(cap), 1, 2048, None::<Regard>)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use eframe::egui_wgpu::wgpu;
    use services::panoramax::photo_par_id;
    use services::{Application, ClientWeb};

    use super::*;
    use crate::photo::rendu_photo::RenduPhoto;
    use crate::photo::rendu_photo::hors_ecran::{peripherique_avec, rendre};

    const LARGEUR: u32 = 1280;
    const HAUTEUR: u32 = 720;

    fn photo_de_test(id: &str) -> (Arc<ClientWeb>, Photo) {
        let client = Arc::new(ClientWeb::new(
            Application {
                dossier_cache: "visura-essai",
                agent: "Visura-essai",
            },
            None,
        ));
        let fiche = photo_par_id(&client, id).expect("photo Panoramax");
        (client, fiche)
    }

    fn ecrire_ppm(nom: &str, pixels: &[[u8; 4]]) -> PathBuf {
        let mut octets = format!("P6\n{LARGEUR} {HAUTEUR}\n255\n").into_bytes();
        octets.extend(pixels.iter().flat_map(|p| [p[0], p[1], p[2]]));
        let chemin = std::env::temp_dir().join(nom);
        std::fs::write(&chemin, octets).expect("écriture de l'image");
        chemin
    }

    /// Fait avancer le chargement jusqu'à `fini`, au plus 3 minutes.
    fn attendre(
        photo: &mut PhotoOuverte,
        telechargeur: &Telechargeur,
        fini: impl Fn(&PhotoOuverte) -> bool,
    ) {
        let limite = Instant::now() + Duration::from_secs(180);
        loop {
            photo.relever_les_images(telechargeur);
            photo.demander_les_images(telechargeur, f64::from(LARGEUR) / f64::from(HAUTEUR));
            if fini(photo) || photo.erreur.is_some() {
                return;
            }
            assert!(Instant::now() < limite, "chargement trop long");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn rendre_photo(
        peripherique: &(wgpu::Device, wgpu::Queue),
        rendu: &mut RenduPhoto,
        photo: &PhotoOuverte,
    ) -> Vec<[u8; 4]> {
        let envois = std::mem::take(&mut *photo.envois().lock().expect("file des envois"));
        let parametres = photo.parametres(
            f64::from(LARGEUR) / f64::from(HAUTEUR),
            [LARGEUR as f32, HAUTEUR as f32],
        );
        rendre(peripherique, rendu, envois, &parametres, &photo.table())
    }

    fn difference_moyenne(a: &[[u8; 4]], b: &[[u8; 4]]) -> f64 {
        let somme: u64 = a
            .iter()
            .zip(b)
            .flat_map(|(p, q)| (0..3).map(move |i| u64::from(p[i].abs_diff(q[i]))))
            .sum();
        somme as f64 / (3 * a.len()) as f64
    }

    #[test]
    #[ignore = "réseau : télécharge une photo à 360° de Côte-d'Or (Panoramax) et écrit des images dans le dossier temporaire"]
    fn photo_360_reelle_avec_tuiles_hd() {
        let Some(peripherique) = peripherique_avec(wgpu::Limits::downlevel_webgl2_defaults())
        else {
            println!("aucun adaptateur graphique : essai non exécuté");
            return;
        };
        let (client, fiche) = photo_de_test("db88d363-469a-4dcf-85f6-7090a1ac9215");
        assert_eq!(fiche.projection, Projection::Equirectangulaire);
        let mut rendu = RenduPhoto::new(&peripherique.0, wgpu::TextureFormat::Rgba8Unorm);
        let limite = peripherique.0.limits().max_texture_dimension_2d;
        let telechargeur = Telechargeur::new(client, eframe::egui::Context::default());
        let mut photo = PhotoOuverte::ouvrir(fiche, 1, limite, None);
        // Vers l'avant, à 60° de champ : d'abord la SD seule, puis avec les tuiles HD.
        photo.vue.champ_vertical = 60.0_f64.to_radians();
        attendre(&mut photo, &telechargeur, |p| !p.en_chargement());
        assert!(photo.erreur.is_none(), "{:?}", photo.erreur);
        let sd = rendre_photo(&peripherique, &mut rendu, &photo);
        println!("{}", ecrire_ppm("visura-360-avant-sd.ppm", &sd).display());
        attendre(&mut photo, &telechargeur, |p| !p.hd_en_cours());
        let hd = rendre_photo(&peripherique, &mut rendu, &photo);
        println!("{}", ecrire_ppm("visura-360-avant-hd.ppm", &hd).display());
        let ecart = difference_moyenne(&sd, &hd);
        println!("écart moyen SD / HD : {ecart:.2} sur 255");
        // Mêmes contenus, seule la netteté change : un décalage de tuiles donnerait un écart bien plus grand.
        assert!(ecart < 12.0, "écart moyen SD / HD : {ecart}");
        // Vers l'arrière (couture à ±180°) et vers le haut, tangage de 50°.
        for (nom, lacet, tangage) in [
            ("arriere", 180.0_f64, 0.0_f64),
            ("haut", 90.0, 50.0),
            ("droite", 90.0, 0.0),
        ] {
            photo.vue.lacet = lacet.to_radians();
            photo.vue.tangage = tangage.to_radians();
            attendre(&mut photo, &telechargeur, |p| !p.hd_en_cours());
            let pixels = rendre_photo(&peripherique, &mut rendu, &photo);
            println!(
                "{}",
                ecrire_ppm(&format!("visura-360-{nom}-hd.ppm"), &pixels).display()
            );
        }
    }

    #[test]
    #[ignore = "réseau : télécharge deux photos classiques de Côte-d'Or (Panoramax) et écrit des images dans le dossier temporaire"]
    fn photos_classiques_reelles() {
        let Some(peripherique) = peripherique_avec(wgpu::Limits::default()) else {
            println!("aucun adaptateur graphique : essai non exécuté");
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, wgpu::TextureFormat::Rgba8Unorm);
        let limite = peripherique.0.limits().max_texture_dimension_2d;
        for (nom, id) in [
            ("samsung", "6637b725-7437-4441-8aa8-7a4bc2b250a9"),
            ("gopro", "d7df9c7d-57e6-46c2-af06-c08d580211b2"),
        ] {
            let (client, fiche) = photo_de_test(id);
            assert!(matches!(fiche.projection, Projection::Plane { .. }));
            let telechargeur = Telechargeur::new(client, eframe::egui::Context::default());
            let mut photo = PhotoOuverte::ouvrir(fiche, 1, limite, None);
            attendre(&mut photo, &telechargeur, |p| !p.en_chargement());
            let sd = rendre_photo(&peripherique, &mut rendu, &photo);
            println!(
                "{}",
                ecrire_ppm(&format!("visura-classique-{nom}-sd.ppm"), &sd).display()
            );
            attendre(&mut photo, &telechargeur, |p| !p.hd_en_cours());
            let hd = rendre_photo(&peripherique, &mut rendu, &photo);
            println!(
                "{}",
                ecrire_ppm(&format!("visura-classique-{nom}-hd.ppm"), &hd).display()
            );
            println!(
                "{nom} : écart moyen SD / HD {:.2}",
                difference_moyenne(&sd, &hd)
            );
        }
    }

    fn image_unie(largeur: u32, hauteur: u32) -> Image {
        Image {
            largeur,
            hauteur,
            rgba: vec![128; 4 * (largeur * hauteur) as usize],
        }
    }

    fn resultat(contenu: Contenu, image: Image) -> Resultat {
        Resultat {
            generation: 1,
            contenu,
            image: Ok(image),
        }
    }

    fn envois_en_attente(photo: &PhotoOuverte) -> Vec<Envoi> {
        std::mem::take(&mut *photo.envois().lock().expect("file des envois"))
    }

    #[test]
    fn la_photo_suivante_garde_le_champ_du_cone_des_l_ouverture() {
        let mut avant = PhotoOuverte::ouvrir(essais::fiche_a_360(Some(0.0)), 1, 2048, None);
        avant.rapport = 2.4;
        let regard = Some(avant.regard());
        let apres = PhotoOuverte::ouvrir(essais::fiche_a_360(Some(10.0)), 2, 2048, regard)
            .avec_rapport_de(Some(&avant));
        assert!((apres.champ_horizontal() - avant.champ_horizontal()).abs() < 1e-9);
    }

    #[test]
    fn la_photo_suivante_garde_le_cap_regarde() {
        let mut avant = essais::photo_pour_essai(Some(90.0));
        avant.vue.lacet = 30.0_f64.to_radians();
        avant.vue.tangage = 10.0_f64.to_radians();
        avant.vue.champ_vertical = 50.0_f64.to_radians();
        assert!((avant.regard().cap - 120.0_f64.to_radians()).abs() < 1e-12);
        // Nouvelle photo à 360° de cap 100° : on regarde toujours vers 120°, soit 20° à droite de son centre.
        let apres = PhotoOuverte::ouvrir(
            essais::fiche_a_360(Some(100.0)),
            2,
            2048,
            Some(avant.regard()),
        );
        assert!((apres.vue.lacet - 20.0_f64.to_radians()).abs() < 1e-12);
        assert!((apres.vue.tangage - 10.0_f64.to_radians()).abs() < 1e-12);
        assert!((apres.vue.champ_vertical - 50.0_f64.to_radians()).abs() < 1e-12);
        // Sans cap dans la fiche : supposée vers le nord.
        let sans_cap =
            PhotoOuverte::ouvrir(essais::fiche_a_360(None), 3, 2048, Some(avant.regard()));
        assert!((sans_cap.vue.lacet - 120.0_f64.to_radians()).abs() < 1e-12);
        // Le cap est ramené dans ]-180°, 180°] : 350° regardé depuis une photo de cap 10° est à -20°.
        let regard = Regard {
            cap: 350.0_f64.to_radians(),
            tangage: 0.0,
            champ_vertical: 1.0,
        };
        let proche = PhotoOuverte::ouvrir(essais::fiche_a_360(Some(10.0)), 4, 2048, Some(regard));
        assert!((proche.vue.lacet + 20.0_f64.to_radians()).abs() < 1e-12);
    }

    #[test]
    fn l_arriere_du_vehicule_est_a_plus_de_90_degres_du_cap() {
        assert!(!regarde_vers_l_arriere(0.0));
        assert!(!regarde_vers_l_arriere(80.0_f64.to_radians()));
        assert!(!regarde_vers_l_arriere(-80.0_f64.to_radians()));
        assert!(regarde_vers_l_arriere(100.0_f64.to_radians()));
        assert!(regarde_vers_l_arriere(-170.0_f64.to_radians()));
        assert!(regarde_vers_l_arriere(190.0_f64.to_radians()));
        assert!(!regarde_vers_l_arriere(350.0_f64.to_radians()));
    }

    #[test]
    fn dos_au_cap_ouvre_la_photo_a_360_vers_l_arriere() {
        let regard = Regard {
            cap: 2.0,
            tangage: 0.2,
            champ_vertical: 0.9,
        };
        let fiche = essais::fiche_a_360(Some(70.0));
        let photo = PhotoOuverte::ouvrir(fiche.clone(), 1, 2048, Some(regard.dos_au_cap(&fiche)));
        assert!((normaliser_angle(photo.vue.lacet).abs() - std::f64::consts::PI).abs() < 1e-9);
        assert!((photo.vue.tangage - 0.2).abs() < 1e-12);
    }

    #[test]
    fn face_au_cap_ouvre_la_photo_a_360_de_face_en_gardant_tangage_et_champ() {
        let regard = Regard {
            cap: 2.0,
            tangage: 0.2,
            champ_vertical: 0.9,
        };
        let fiche = essais::fiche_a_360(Some(70.0));
        let face = regard.face_au_cap(&fiche);
        assert_eq!((face.tangage, face.champ_vertical), (0.2, 0.9));
        let photo = PhotoOuverte::ouvrir(fiche, 1, 2048, Some(face));
        assert!(photo.vue.lacet.abs() < 1e-12);
        assert!((photo.vue.tangage - 0.2).abs() < 1e-12);
        assert!((photo.vue.champ_vertical - 0.9).abs() < 1e-12);
    }

    #[test]
    fn une_photo_classique_s_ouvre_entiere_et_sans_garder_le_cap() {
        let regard = Regard {
            cap: 1.0,
            tangage: 0.5,
            champ_vertical: 0.4,
        };
        let fiche = essais::fiche(
            Projection::Plane {
                champ_horizontal: Some(60.0),
            },
            Some(0.0),
        );
        let mut photo = PhotoOuverte::ouvrir(fiche, 1, 2048, Some(regard));
        assert_eq!((photo.vue.lacet, photo.vue.tangage), (0.0, 0.0));
        assert!(photo.en_chargement());
        photo.recevoir(resultat(Contenu::Sd, image_unie(40, 30)), 2.0);
        assert!(!photo.en_chargement());
        let attendu = Vue::cadrer_plan(60.0_f64.to_radians(), 40.0 / 30.0, 2.0);
        assert_eq!(photo.vue, attendu);
        assert!(matches!(
            envois_en_attente(&photo).as_slice(),
            [Envoi::NouvellePhoto { grille: None, .. }, Envoi::Base(_)]
        ));
    }

    #[test]
    fn le_champ_d_une_photo_classique_inconnu_vaut_70_degres() {
        let photo = PhotoOuverte::ouvrir(
            essais::fiche(
                Projection::Plane {
                    champ_horizontal: None,
                },
                None,
            ),
            1,
            2048,
            None,
        );
        assert_eq!(
            photo.projection(),
            ProjectionImage::Plane {
                champ_horizontal: 70.0_f64.to_radians()
            }
        );
    }

    #[test]
    fn une_photo_a_trop_de_tuiles_pour_la_table_n_a_pas_d_image_hd_du_sol() {
        let mut photo = essais::photo_prete_pour_essai(Some(0.0));
        let grille = photo.fiche.grille.as_mut().expect("grille");
        (grille.colonnes, grille.lignes) = (32, 16);
        envois_en_attente(&photo);
        assert_eq!(photo.panorama_pret().map(|(_, images)| images), Some(0));
    }

    #[test]
    fn seules_les_tuiles_du_sol_font_redessiner_la_vue_du_dessus() {
        let mut photo = essais::photo_prete_pour_essai(Some(0.0));
        let mut images_hd_apres = |ligne| {
            photo.recevoir(
                resultat(Contenu::Tuile(1, ligne), image_unie(720, 720)),
                1.5,
            );
            envois_en_attente(&photo);
            photo.panorama_pret().expect("panorama prêt").1
        };
        // Grille de 8 colonnes sur 4 lignes : le sol commence à la ligne 2
        assert_eq!(images_hd_apres(1), 0);
        assert_eq!(images_hd_apres(2), 1);
    }

    #[test]
    fn la_vue_du_dessus_demande_les_tuiles_du_sol_en_plus() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        let est_au_sol = |d: &Demande| matches!(d.contenu, Contenu::Tuile(_, ligne) if ligne >= 3);
        let seules = photo.demandes(1.5);
        // Grille de 8 colonnes sur 4 lignes : la vue regarde l'horizon, loin des lignes basses
        let au_sol = |demandes: &[Demande]| demandes.iter().filter(|d| est_au_sol(d)).count();
        assert!(au_sol(&seules) < 8, "{}", au_sol(&seules));
        photo.demander_le_sol(true);
        // Tout juste demandé, le sol n'est pas complet, même avant le prochain `avancer`
        assert!(!photo.sol_complet());
        let avec = photo.demandes(1.5);
        // Lignes 2 et 3 du sol, toutes les colonnes : 16 tuiles, chacune une fois
        for colonne in 0..8 {
            for ligne in 2..4 {
                let n = avec
                    .iter()
                    .filter(|d| d.contenu == Contenu::Tuile(colonne, ligne))
                    .count();
                assert_eq!(n, 1, "tuile ({colonne}, {ligne})");
            }
        }
        photo.demander_le_sol(false);
        assert!(au_sol(&photo.demandes(1.5)) < 8);
    }

    #[test]
    fn les_tuiles_des_places_copiees_sont_demandees_hors_de_la_vue() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        // Grille de 8 colonnes sur 4 lignes ; derrière la caméra, de part et d'autre de la couture
        let derriere = [Contenu::Tuile(0, 1), Contenu::Tuile(7, 1)];
        let combien = |photo: &mut PhotoOuverte| {
            let demandes = photo.demandes(1.5);
            let fois = |c: &Contenu| demandes.iter().filter(|d| d.contenu == *c).count();
            derriere.each_ref().map(fois)
        };
        assert_eq!(combien(&mut photo), [0, 0]);
        photo.demander_les_places(&[(0.01, 0.4), (1.02, 0.4), (-0.02, 0.4)]);
        assert_eq!(combien(&mut photo), [1, 1]);
        photo.demander_les_places(&[]);
        assert_eq!(combien(&mut photo), [0, 0]);
    }

    fn demande_voisine(cote: Cote, colonne: u32, ligne: u32) -> Demande {
        Demande {
            contenu: Contenu::TuileVoisine(cote, colonne, ligne),
            url: format!("http://127.0.0.1:9/v{colonne}_{ligne}.jpg"),
        }
    }

    #[test]
    fn les_demandes_des_voisines_suivent_celles_de_la_photo_en_une_seule_liste() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        let voisines = vec![
            demande_voisine(Cote::Precedente, 3, 3),
            demande_voisine(Cote::Suivante, 4, 3),
        ];
        photo.definir_demandes_voisines(voisines.clone());
        // Avant la SD : seulement la SD, les voisines attendent
        let avant = photo.demandes_avec_les_voisines(1.5);
        assert_eq!(avant.len(), 1);
        assert_eq!(avant[0].contenu, Contenu::Sd);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        let toutes = photo.demandes_avec_les_voisines(1.5);
        let propres = photo.demandes(1.5);
        assert!(!propres.is_empty());
        assert_eq!(
            toutes[..propres.len()],
            propres[..],
            "celles de la photo d'abord"
        );
        assert_eq!(
            toutes[propres.len()..],
            voisines[..],
            "celles des voisines ensuite, dans l'ordre"
        );
        assert!(photo.hd_en_cours());
        // Une liste vide les retire
        photo.definir_demandes_voisines(Vec::new());
        assert_eq!(photo.demandes_avec_les_voisines(1.5), propres);
    }

    #[test]
    fn les_voisines_passent_avant_le_sol_que_la_photo_ne_montre_pas() {
        let mut photo = essais::photo_prete_pour_essai(Some(0.0));
        let visibles = photo.demandes(1.5);
        photo.demander_le_sol(true);
        let voisine = demande_voisine(Cote::Suivante, 4, 3);
        photo.definir_demandes_voisines(vec![voisine.clone()]);
        let toutes = photo.demandes_avec_les_voisines(1.5);
        assert_eq!(toutes[..visibles.len()], visibles[..]);
        assert_eq!(toutes[visibles.len()], voisine);
        assert!(toutes.len() > visibles.len() + 1, "le reste du sol suit");
    }

    #[test]
    fn vue_vers_le_vehicule_les_voisines_alternent_avec_la_photo() {
        let mut photo = essais::photo_prete_pour_essai(Some(0.0));
        photo.vue.tangage = -60.0_f64.to_radians();
        let voisines = [
            demande_voisine(Cote::Precedente, 3, 3),
            demande_voisine(Cote::Suivante, 4, 3),
        ];
        photo.definir_demandes_voisines(voisines.to_vec());
        let propres = photo.demandes(1.5);
        assert!(propres.len() > 2);
        let toutes = photo.demandes_avec_les_voisines(1.5);
        assert_eq!(toutes.len(), propres.len() + 2, "aucune perdue");
        assert_eq!([&toutes[0], &toutes[2]], [&propres[0], &propres[1]]);
        assert_eq!([&toutes[1], &toutes[3]], [&voisines[0], &voisines[1]]);
        assert_eq!(toutes[4..], propres[2..]);
    }

    #[test]
    fn un_defilement_finit_quand_on_reste_sur_une_photo() {
        let ouverte = Instant::now();
        let en_cours = |ecart_ms, depuis_ms| {
            defilement_en_cours(
                Some(ouverte),
                Some(Duration::from_millis(ecart_ms)),
                ouverte + Duration::from_millis(depuis_ms),
            )
        };
        assert!(en_cours(100, 100));
        assert!(!en_cours(100, 1000), "arrêté");
        assert!(!en_cours(2000, 100), "photos regardées une à une");
        assert!(!defilement_en_cours(Some(ouverte), None, ouverte));
    }

    #[test]
    fn la_hd_attend_pendant_un_defilement_mais_pas_la_sd() {
        let debut = Instant::now();
        let mut photo = essais::photo_pour_essai(Some(0.0)).avec_hd_a_partir_de(debut + ATTENTE_HD);
        assert_eq!(photo.demandes_du_moment(1.5, debut)[0].contenu, Contenu::Sd);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        assert!(photo.demandes_du_moment(1.5, debut).is_empty());
        assert!(photo.hd_en_cours(), "la photo n'est pas complète");
        assert_eq!(photo.reste_avant_hd(debut), Some(ATTENTE_HD));
        let apres = debut + ATTENTE_HD;
        assert_eq!(photo.reste_avant_hd(apres), None);
        assert!(!photo.demandes_du_moment(1.5, apres).is_empty());
    }

    #[test]
    fn la_hd_suspendue_n_est_jamais_demandee_ni_celle_des_voisines() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        photo.definir_demandes_voisines(vec![demande_voisine(Cote::Suivante, 1, 3)]);
        photo.suspendre_la_hd(true);
        let debut = Instant::now();
        assert_eq!(photo.demandes_du_moment(1.5, debut)[0].contenu, Contenu::Sd);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        let bien_plus_tard = debut + Duration::from_secs(10);
        assert!(photo.demandes_du_moment(1.5, bien_plus_tard).is_empty());
        assert!(photo.hd_en_cours());
        photo.suspendre_la_hd(false);
        assert!(!photo.demandes_du_moment(1.5, bien_plus_tard).is_empty());
    }

    #[test]
    fn seules_les_photos_enchainees_font_attendre_la_hd() {
        assert_eq!(attente_hd(None), Duration::ZERO, "première photo");
        assert_eq!(attente_hd(Some(Duration::from_millis(300))), ATTENTE_HD);
        assert_eq!(attente_hd(Some(Duration::from_secs(1))), Duration::ZERO);
    }

    #[test]
    fn les_demandes_des_voisines_ne_comptent_pas_dans_la_fin_du_hd_de_la_photo() {
        // Photo à 360° sans tuiles ni HD entière : rien à charger pour elle-même
        let fiche = essais::fiche(Projection::Equirectangulaire, Some(0.0));
        let mut photo = PhotoOuverte::ouvrir(fiche, 1, 2048, None);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        photo.definir_demandes_voisines(vec![demande_voisine(Cote::Suivante, 1, 3)]);
        let demandes = photo.demandes_avec_les_voisines(1.5);
        assert_eq!(demandes.len(), 1);
        assert!(!photo.hd_en_cours(), "la photo a tout ce qu'il lui faut");
    }

    #[test]
    fn une_tuile_en_echec_est_redemandee_une_fois() {
        let mut photo = essais::photo_prete_pour_essai(Some(0.0));
        let maintenant = Instant::now();
        let avant = photo.demandes_du_moment(1.5, maintenant);
        let tuile = avant.first().expect("une tuile visible").contenu;
        let demandee = |photo: &mut PhotoOuverte, a: Instant| {
            let demandes = photo.demandes_du_moment(1.5, a);
            demandes.iter().any(|d| d.contenu == tuile)
        };
        photo.recevoir(
            Resultat {
                generation: 1,
                contenu: tuile,
                image: Err("délai dépassé".to_owned()),
            },
            1.5,
        );
        assert!(!demandee(&mut photo, maintenant), "pas aussitôt");
        let plus_tard = Instant::now() + Duration::from_secs(10);
        assert!(demandee(&mut photo, plus_tard));
    }

    #[test]
    fn le_resultat_d_une_tuile_de_voisine_est_remis_a_la_vue_du_dessus() {
        let mut photo = essais::photo_prete_pour_essai(Some(0.0));
        let tuile = Contenu::TuileVoisine(Cote::Suivante, 2, 3);
        photo.recevoir(resultat(tuile, image_unie(720, 720)), 1.5);
        photo.recevoir(
            Resultat {
                generation: 1,
                contenu: Contenu::TuileVoisine(Cote::Precedente, 5, 2),
                image: Err("injoignable".to_owned()),
            },
            1.5,
        );
        assert!(photo.echecs.vide(), "ce n'est pas un échec de la photo");
        assert_eq!(
            envois_en_attente(&photo).len(),
            1,
            "seulement NouvellePhoto"
        );
        let remis = photo.prendre_resultats_voisines();
        assert_eq!(remis.len(), 2);
        assert_eq!(remis[0].contenu, tuile);
        assert!(photo.prendre_resultats_voisines().is_empty());
    }

    #[test]
    fn les_tuiles_sont_demandees_du_centre_vers_les_bords_et_une_fois() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        // Avant la SD : seulement la SD.
        let demandes = photo.demandes(1.5);
        assert_eq!(demandes.len(), 1);
        assert_eq!(demandes[0].contenu, Contenu::Sd);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        let demandes = photo.demandes(1.5);
        assert!(demandes.len() > 1);
        let Contenu::Tuile(colonne, ligne) = demandes[0].contenu else {
            panic!("une tuile d'abord : {:?}", demandes[0].contenu);
        };
        // La vue regarde le centre de la photo : jonction des colonnes 3 et 4, des lignes 1 et 2.
        assert!([3, 4].contains(&colonne) && [1, 2].contains(&ligne));
        assert_eq!(
            demandes[0].url,
            format!("http://127.0.0.1:9/{colonne}_{ligne}.jpg")
        );
        // Une fois reçue, la tuile n'est plus demandée ; une tuile en échec non plus.
        photo.recevoir(
            resultat(Contenu::Tuile(colonne, ligne), image_unie(720, 720)),
            1.5,
        );
        let autre = photo.demandes(1.5);
        assert!(
            !autre
                .iter()
                .any(|d| d.contenu == Contenu::Tuile(colonne, ligne))
        );
        let Contenu::Tuile(c2, l2) = autre[0].contenu else {
            panic!("une tuile d'abord");
        };
        photo.recevoir(
            Resultat {
                generation: 1,
                contenu: Contenu::Tuile(c2, l2),
                image: Err("panne".to_owned()),
            },
            1.5,
        );
        assert!(
            !photo
                .demandes(1.5)
                .iter()
                .any(|d| d.contenu == Contenu::Tuile(c2, l2))
        );
        assert!(
            photo.erreur.is_none(),
            "une tuile manquante n'empêche pas d'afficher la photo"
        );
    }

    #[test]
    fn une_tuile_plus_grande_que_la_grille_est_refusee() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        envois_en_attente(&photo);
        photo.recevoir(resultat(Contenu::Tuile(3, 1), image_unie(721, 720)), 1.5);
        assert!(envois_en_attente(&photo).is_empty());
        assert!(
            !photo
                .demandes(1.5)
                .iter()
                .any(|d| d.contenu == Contenu::Tuile(3, 1))
        );
        // Une tuile de bord plus petite est acceptée.
        photo.recevoir(resultat(Contenu::Tuile(3, 2), image_unie(720, 100)), 1.5);
        assert!(matches!(
            envois_en_attente(&photo).as_slice(),
            [Envoi::Tuile { .. }]
        ));
    }

    #[test]
    fn la_table_des_tuiles_passe_au_shader() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        photo.recevoir(resultat(Contenu::Tuile(3, 1), image_unie(720, 720)), 1.5);
        let table = photo.table();
        assert_eq!(table[8 + 3], 0);
        assert_eq!(table.iter().filter(|&&c| c >= 0).count(), 1);
    }

    #[test]
    fn une_sd_en_erreur_arrete_le_chargement_avec_un_message() {
        let mut photo = essais::photo_pour_essai(Some(0.0));
        photo.recevoir(
            Resultat {
                generation: 1,
                contenu: Contenu::Sd,
                image: Err("Panoramax est injoignable".to_owned()),
            },
            1.5,
        );
        assert!(!photo.en_chargement());
        let message = photo.erreur.expect("message d'erreur");
        assert!(
            message.starts_with("Cette photo ne peut pas être chargée")
                && message.contains("injoignable")
        );
    }

    #[test]
    fn la_hd_entiere_exige_des_dimensions_connues_et_acceptees() {
        let plane = |dimensions, limite| {
            let mut fiche = essais::fiche(
                Projection::Plane {
                    champ_horizontal: Some(90.0),
                },
                None,
            );
            fiche.dimensions = dimensions;
            let mut photo = PhotoOuverte::ouvrir(fiche, 1, limite, None);
            photo.recevoir(resultat(Contenu::Sd, image_unie(40, 30)), 1.5);
            photo
                .demandes(1.5)
                .iter()
                .any(|d| d.contenu == Contenu::HdEntiere)
        };
        assert!(plane(Some((5184, 3888)), 8192));
        assert!(
            !plane(Some((5184, 3888)), 2048),
            "plus grande que la carte graphique"
        );
        assert!(!plane(Some((47600, 23800)), 16384), "au-delà de 8192");
        assert!(!plane(None, 8192), "dimensions inconnues");
    }

    #[test]
    fn une_grille_trop_grande_reste_en_sd() {
        let mut fiche = essais::fiche_a_360(None);
        if let Some(grille) = &mut fiche.grille {
            grille.colonnes = 16;
            grille.lignes = 9; // 144 tuiles : plus que la table du shader
        }
        let mut photo = PhotoOuverte::ouvrir(fiche, 1, 2048, None);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.5);
        assert!(
            photo
                .demandes(1.5)
                .iter()
                .all(|d| !matches!(d.contenu, Contenu::Tuile(..)))
        );
        assert!(matches!(
            envois_en_attente(&photo)[0],
            Envoi::NouvellePhoto { grille: None, .. }
        ));
    }

    #[test]
    fn les_alentours_separent_la_sequence_des_autres_sans_la_photo_ouverte() {
        let fiche_de = |id: &str, sequence: &str| Photo {
            id: id.to_owned(),
            sequence: Some(sequence.to_owned()),
            ..essais::fiche(Projection::Equirectangulaire, None)
        };
        let ouverte = fiche_de("1", "a");
        let de_la_sequence = vec![fiche_de("1", "a"), fiche_de("2", "a"), fiche_de("4", "a")];
        // « 2 » est dans les deux listes : comptée une fois.
        let toutes = vec![fiche_de("1", "a"), fiche_de("2", "a"), fiche_de("3", "b")];
        let alentours = Alentours::trier(&ouverte, de_la_sequence, toutes);
        let ids = |liste: &[Voisine]| liste.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&alentours.meme_sequence), ["2", "4"]);
        let autres: Vec<&str> = alentours
            .autres_sequences
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(autres, ["3"]);
    }

    #[test]
    fn ce_que_la_vue_montre_passe_avant_le_sol_qui_ne_tient_pas_en_entier() {
        let mut fiche = essais::fiche_a_360(None);
        let grille = fiche.grille.as_mut().expect("grille");
        // 128 tuiles, dont 64 de sol : plus que COUCHES_MAX (80)
        (grille.colonnes, grille.lignes) = (16, 8);
        let mut photo = PhotoOuverte::ouvrir(fiche, 1, 2048, None);
        photo.recevoir(resultat(Contenu::Sd, image_unie(64, 32)), 1.8);
        photo.demander_le_sol(true);
        // Regard à l'horizon : tout tient. Regard relevé : 28 tuiles visibles sont au-dessus du sol.
        for (tangage, tout_tient) in [(0.0_f64, true), (20.0, false)] {
            photo.vue.tangage = tangage.to_radians();
            photo.vue.champ_vertical = 100.0_f64.to_radians();
            let visibles = photo.vue.tuiles_visibles(1.8, 16, 8);
            let demandes = photo.demandes(1.8);
            assert!(demandes.len() <= COUCHES_MAX);
            for (c, l) in visibles {
                assert!(
                    demandes.iter().any(|d| d.contenu == Contenu::Tuile(c, l)),
                    "tangage {tangage} : tuile visible ({c}, {l}) non demandée"
                );
            }
            assert_eq!(!photo.sol_tronque, tout_tient, "tangage {tangage}");
        }
        // Plus rien à recevoir, mais le sol n'est pas entier.
        photo.hd_manquante = false;
        photo.envois.lock().expect("envois").clear();
        assert!(!photo.sol_complet());
        photo.sol_tronque = false;
        assert!(photo.sol_complet());
    }

    #[test]
    fn deux_photos_sans_sequence_ne_sont_pas_regroupees() {
        let fiche_sans = |id: &str| Photo {
            id: id.to_owned(),
            sequence: None,
            ..essais::fiche(Projection::Equirectangulaire, None)
        };
        let ouverte = fiche_sans("1");
        let toutes = vec![fiche_sans("1"), fiche_sans("2")];
        let alentours = Alentours::trier(&ouverte, Vec::new(), toutes);
        assert!(alentours.meme_sequence.is_empty());
        let autres = alentours.autres_sequences.iter();
        assert_eq!(autres.map(|p| p.id.as_str()).collect::<Vec<_>>(), ["2"]);
    }
}
