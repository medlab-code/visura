// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visura : photo Panoramax (360° ou classique), carte IGN avec le filaire Panoramax et boîte d'informations.

// Sous Windows, pas de fenêtre de console en version optimisée.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod a_propos;
mod accueil;
mod barre_lecture;
mod barre_onglets;
mod barre_outils_carte;
mod barre_photo;
mod barre_sombre;
mod boite_infos;
mod cadastre_carte;
mod capture;
mod carte;
mod carte_dates;
mod chrono;
mod commandes_photo;
mod confirmation_sig;
mod couches_fixes;
mod dates;
mod dessin_hauteur;
mod dessin_largeur;
mod dessin_mesures_carte;
mod disposition;
mod espace_carte;
mod export_dessus;
mod favoris;
mod fenetre_carte;
mod fiche;
mod fiche_sig;
mod filaire;
mod filtres;
mod historique;
mod horloge;
mod icones;
mod lecteur;
mod lectures;
mod lieu_photo;
mod ligne_de_mesure;
mod loupe;
mod menu_carte;
mod mesure_carte;
mod mesure_hauteur;
mod mesure_largeur;
mod mouvement;
mod navigation_sol;
mod onglet_favoris;
mod onglet_filtres;
mod panneau_hauteur;
mod panneau_largeur;
mod panneau_sig;
mod panorama;
mod parcelle_visee;
mod photo;
#[cfg(test)]
mod planche;
#[cfg(test)]
mod planche_barres;
mod point_pr;
mod preparation;
mod profil;
mod raccords_dessus;
mod reglage_dessus;
mod reglage_image;
mod remplissage;
mod rendu_dessus;
mod rendu_photo;
mod selecteur_fond;
mod services_reseau;
mod sig;
mod sig_gestes;
mod table_couches;
mod teinte;
mod telechargement;
mod territoire;
mod trace_filaire;
mod tuiles_vectorielles;
mod valeur_mesuree;
mod vignettes;
mod visionneuse;
mod voisines;
mod voisines_dessus;
mod vue_dessus;

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use boite_infos::{Boite, Onglet, ReponseBoite};
use coeur::dessus::cadre::DEMI_LONG;
use eframe::egui::{
    Align2, Area, CentralPanel, Color32, Context, Frame, Id, Key, Label, Margin, Modifiers, Order,
    Panel, Popup, Rect, RichText, Ui, Vec2, ViewportCommand,
};
use geo::geodesie::LonLat;
use interface::requeteur::RequeteurGeo;
use interface::tache::Tache;
use interface::theme;
use services::cache::{dossier_cache, emplacement_cache, limiter_taille, vider_dossier};
use services::fichier::ecrire_atomique;
use services::panoramax::{Photo, distance_m};
use services::requeteur::PointPr;
use services::{Application, ClientWeb};

use capture::Capture;
use carte::{ActionCarte, Carte, Fond};
use chrono::{Chrono, FinImage};
use disposition::{CLE_DISPOSITION, Disposition};
use espace_carte::CarteAffichee;
use export_dessus::ExportDessus;
use favoris::{AjoutFavori, Favoris, FichierFavoris};
use fenetre_carte::{CLE_FORMAT, FenetreCarte, Format};
use fiche_sig::{ActionFiches, ContexteFiches, SessionFichesSig};
use filtres::Filtres;
use lecteur::{Commande, Lecteur, choisir_pas};
use lieu_photo::LieuxPhoto;
use mesure_carte::{Clic, Issue, Outil, OutilsCarte};
use mesure_hauteur::{SessionHauteur, hauteur_camera};
use mouvement::{Dosage, Mouvement};
use panneau_sig::ActionSig;
use parcelle_visee::{ParcelleVisee, PhotoRegardee};
use photo::{Alentours, CHAMP_OUVERTURE_DEG, PhotoOuverte, Regard};
use point_pr::{RAYON_POINT_PR_M, choisir_photo_au_point};
use profil::{CLE_PROFIL, PhotoDuProfil, Preferences, ProfilEnTravers};
use reglage_dessus::{CLE_REGLAGES_DESSUS, Reglages};
use reglage_image::{CLE_CONTRASTE, CLE_LUMINOSITE, ReglageImage};
use rendu_dessus::RenduDessus;
use rendu_photo::RenduPhoto;
use rfd::FileDialog;
use services_reseau::VerificationServices;
use sig::{ActionSensible, SessionSig};
use telechargement::Telechargeur;
use territoire::{MESSAGE_HORS_TERRITOIRE, Territoire};
use vignettes::Vignettes;
use visionneuse::{ActionVisionneuse, ClavierDeLaCarte, Interrupteurs, Outils};
use voisines::{
    ChargementPhoto, FichesConnues, PhotoPrete, Sens, Voisine, Voisines, chaine_devant,
    photos_a_preparer,
};
use vue_dessus::{VueAffichee, VueDuDessus};

/// Identité de Visura pour les services web : dossier du cache disque et agent HTTP.
const APPLICATION: Application = Application {
    dossier_cache: "visura",
    agent: concat!("Visura/", env!("CARGO_PKG_VERSION")),
};

/// Part de la largeur de la fenêtre donnée à la colonne de droite à l'ouverture.
const PART_COLONNE: f32 = 0.25;
const LARGEUR_MIN_COLONNE: f32 = 280.0;
/// Part de la hauteur de la colonne donnée à la boîte d'informations à l'ouverture (valeur de départ, à
/// ajuster à l'essai).
const PART_BOITE: f32 = 0.3;
/// Hauteur minimale de la boîte d'informations dépliée, en points (valeur de départ, à ajuster à l'essai).
const HAUTEUR_MIN_BOITE: f32 = 180.0;
/// Hauteur laissée à la carte (ou à la photo, vues échangées) au minimum quand on agrandit la boîte, en points (valeur de départ, à ajuster à l'essai).
const HAUTEUR_MIN_VUE: f32 = 200.0;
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
/// Temps pendant lequel une photo doit rester affichée avant la recherche de ses alentours : une navigation rapide
/// n'en lance aucune (valeur de départ, à ajuster à l'essai).
/// Nombre de fiches demandées d'un coup pour la séquence devant la photo (valeur de départ, à ajuster à l'essai).
const TAILLE_PAQUET: usize = 50;
const DELAI_ALENTOURS: Duration = Duration::from_millis(800);
const DUREE_MESSAGE_CACHE: Duration = Duration::from_secs(4);

/// Photos trouvées autour d'une photo : numéro d'ouverture de cette photo, alentours, et fiches complètes de sa séquence.
type RechercheAlentours = Tache<(u64, Alentours, Vec<Photo>)>;

/// Temps qu'il reste à attendre avant de chercher les alentours d'une photo affichée depuis `depuis` ; `None` si
/// le délai est écoulé.
fn reste_avant_recherche(depuis: Instant, maintenant: Instant) -> Option<Duration> {
    DELAI_ALENTOURS
        .checked_sub(maintenant.saturating_duration_since(depuis))
        .filter(|reste| !reste.is_zero())
}

struct Visura {
    client: Arc<ClientWeb>,
    carte: Carte,
    fond: Fond,
    territoire: Territoire,
    telechargeur: Telechargeur,
    /// Vignettes des autres passages, pour la carte des dates.
    vignettes: Vignettes,
    requeteur: RequeteurGeo,
    /// Lieu des photos (route, PR, commune), cherché quand une photo reste affichée.
    lieux: LieuxPhoto,
    photo: Option<PhotoOuverte>,
    /// Photo ouverte à la fin de la séance précédente, à rouvrir à la première image.
    a_rouvrir: Option<String>,
    /// Mesures de hauteur et leurs lectures.
    hauteur: SessionHauteur,
    /// Outil de mesure de la carte (longueur, surface) et tracé en cours ; les mesures faites sont dans `hauteur.mesures`.
    outils_carte: OutilsCarte,
    /// Mouvement de la vue (élan, rotation animée, zoom), gardé d'une photo à l'autre.
    mouvement: Mouvement,
    /// La photo occupe toute la fenêtre : ni carte, ni barre flottante.
    plein_ecran: bool,
    /// Fermeture demandée en plein écran : Visura repasse d'abord en fenêtre, puis se ferme.
    fermer_hors_plein_ecran: bool,
    /// Commandes de la photo dépliées (sinon, seule la boussole) : préférence gardée d'une séance à l'autre.
    commandes_depliees: bool,
    /// Place de la carte et de la photo : préférence gardée d'une séance à l'autre.
    disposition: Disposition,
    fenetre_carte: FenetreCarte,
    /// Boîte d'informations, en bas de la colonne.
    boite: Boite,
    /// Instance Panoramax et filtres des photos, gardés d'une séance à l'autre (sauf la séquence).
    filtres: Filtres,
    /// Photos favorites, gardées d'une séance à l'autre, nommées d'après leur lieu.
    favoris: Favoris,
    /// Ajout d'un favori en cours : la photo à ajouter et la recherche de son lieu.
    ajout_favori: Option<AjoutFavori>,
    /// Export ou import des favoris en cours : la fenêtre de fichier, sur un fil de fond.
    fichier_favoris: Option<Tache<Result<FichierFavoris, String>>>,
    /// Cap de vision demandé par un favori (identifiant, degrés), à donner à sa photo quand elle s'ouvre.
    cap_demande: Option<(String, f64)>,
    /// Luminosité et contraste de la photo : préférences gardées d'une séance à l'autre.
    reglage: ReglageImage,
    capture: Capture,
    /// Interrupteur « Suivre le cap » : chaque nouvelle photo s'ouvre face à son cap, au lieu de garder la direction absolue regardée.
    suivre_le_cap: bool,
    /// Numéro de la dernière photo ouverte : sépare les téléchargements d'une photo de ceux de la précédente.
    generation: u64,
    /// Plus grande dimension de texture de la carte graphique.
    limite_texture: u32,
    /// Vue du dessus de la photo : état et rendu (la texture est posée sur la carte).
    vue_dessus: VueDuDessus,
    rendu_dessus: RenduDessus,
    /// Profil en travers de la photo : fenêtre flottante et tracé sur la carte.
    profil: ProfilEnTravers,
    /// Photo cherchée par un clic sur la carte.
    recherche: Option<Tache<Result<Option<Photo>, String>>>,
    /// La recherche en cours vient du requêteur (route, PR, distance) : la photo s'ouvre face à son cap.
    recherche_point_pr: bool,
    /// Position et indice éventuel d'un objet SIG vers lequel orienter la photo une fois trouvée.
    cible_sig: Option<(Option<usize>, LonLat)>,
    /// Couche vectorielle SIG importée.
    sig: SessionSig,
    /// Parcelle cadastrale regardée par la photo.
    parcelle_visee: ParcelleVisee,
    /// Affiche son numéro dans la photo, quand le cadastre est affiché sur la carte.
    numero_de_parcelle: bool,
    /// Fiches PDF des objets SIG.
    fiches_sig: SessionFichesSig,
    /// Dernier rectangle occupé par la photo dans la fenêtre principale.
    derniere_zone_photo: Option<Rect>,
    /// Photo voisine demandée par son identifiant (identifiant, chargement).
    ouverture: Option<(String, ChargementPhoto)>,
    /// Photos précédente et suivante, préparées à l'avance.
    voisines: Voisines,
    /// Sens de la marche : celui de la dernière ouverture de la photo suivante ou précédente.
    sens: Sens,
    /// Lecture de la séquence, en cours ou en pause ; `None` si elle est arrêtée.
    lecteur: Option<Lecteur>,
    /// Vrai sur l'image courante quand une saisie de texte, une modale ou un popup bloque les raccourcis photo.
    clavier_photo_bloque: bool,
    /// Photos alentour de la photo ouverte (numéro d'ouverture, résultat), pour la navigation au sol.
    recherche_alentours: Option<RechercheAlentours>,
    /// Numéro de la dernière ouverture dont les alentours ont été cherchés : une recherche par photo ouverte.
    alentours_cherches: u64,
    /// Numéro d'ouverture de la photo affichée et instant où elle l'est devenue, pour différer la recherche alentour.
    alentours_affichee: Option<(u64, Instant)>,
    /// Fiches rendues par les recherches de séquence, pour ne pas les redemander au serveur.
    fiches_connues: FichesConnues,
    /// Paquet de fiches de la séquence demandé pour la navigation touche tenue : un seul à la fois.
    paquet: Option<Tache<Vec<Photo>>>,
    /// Identifiant de la photo pour laquelle un paquet a été demandé en dernier : une demande par photo de départ.
    paquet_demande_pour: Option<String>,
    /// Dernier refus ou dernière erreur, affiché au-dessus de la photo.
    message: Option<String>,
    /// Écran d'accueil affiché tant que l'utilisateur n'a pas cliqué sur « J'ai compris ».
    accueil_ouvert: bool,
    a_propos: bool,
    services: VerificationServices,
    vidage_cache: Option<Tache<Result<(), String>>>,
    /// Export de la vue du dessus en GeoTIFF.
    export_dessus: ExportDessus,
    message_cache: Option<(String, Instant)>,
    /// Chronomètre, présent seulement si `VISURA_CHRONO` est défini et non vide.
    chrono: Option<Chrono>,
}

/// Dossiers du cache disque : données des services et tuiles de la carte.
fn dossiers_du_cache() -> impl Iterator<Item = std::path::PathBuf> {
    ["donnees", "tuiles"]
        .into_iter()
        .filter_map(|nom| emplacement_cache(APPLICATION, nom))
}

impl Visura {
    fn new(creation: &eframe::CreationContext<'_>) -> Self {
        let contexte = &creation.egui_ctx;
        theme::appliquer(contexte);
        egui_extras::install_image_loaders(contexte);
        let rendu = creation
            .wgpu_render_state
            .as_ref()
            .expect("eframe est compilé avec le rendu wgpu");
        let limite_texture = rendu.device.limits().max_texture_dimension_2d;
        let rendu_photo = RenduPhoto::new(&rendu.device, rendu.target_format);
        let rendu_dessus = RenduDessus::new(
            &rendu.device,
            rendu_photo.disposition_panorama(),
            teinte::adaptateur_sait_la_teinte(&rendu.adapter),
            &rendu.queue,
        );
        rendu
            .renderer
            .write()
            .callback_resources
            .insert(rendu_photo);
        let (client, _) = ClientWeb::avec_cache_defaut(APPLICATION);
        let client = Arc::new(client);
        std::thread::spawn(|| {
            dossiers_du_cache().for_each(|dossier| limiter_taille(&dossier, TAILLE_MAX_CACHE));
        });
        let mut vue_dessus = VueDuDessus::default();
        if let Some(texte) = creation
            .storage
            .and_then(|stockage| stockage.get_string(CLE_REGLAGES_DESSUS))
        {
            vue_dessus.reglages = Reglages::lire(&texte);
        }
        let mut services = VerificationServices::new();
        services.lancer(contexte, &client);
        let mut filtres = creation
            .storage
            .and_then(|stockage| stockage.get_string(CLE_FILTRES))
            .map_or_else(Filtres::par_defaut, |texte| Filtres::lire(&texte));
        filtres.lancer_chargement_instances(contexte, &client);
        let mut boite = Boite::new(
            creation
                .storage
                .and_then(|s| s.get_string(CLE_ONGLET))
                .map_or(Onglet::Informations, |chaine| {
                    Onglet::depuis_chaine(&chaine)
                }),
            creation
                .storage
                .and_then(|s| s.get_string(CLE_BOITE_REPLIEE))
                .is_some_and(|valeur| valeur == "1"),
        );
        boite.initialiser_filtres(&filtres);
        let mut carte = Carte::new(
            contexte,
            Arc::clone(&client),
            filtres.api(),
            filtres.criteres.clone(),
        );
        carte.afficher_filaire = creation
            .storage
            .and_then(|stockage| stockage.get_string(CLE_AFFICHER_FILAIRE))
            .is_none_or(|valeur| valeur != "0");
        let preference = |cle: &str| {
            creation
                .storage
                .and_then(|stockage| stockage.get_string(cle))
        };
        carte.afficher_cadastre =
            preference(CLE_AFFICHER_CADASTRE).is_some_and(|valeur| valeur == "1");
        let numero_de_parcelle =
            preference(CLE_NUMERO_DE_PARCELLE).is_none_or(|valeur| valeur != "0");
        Self {
            carte,
            fond: Fond::default(),
            numero_de_parcelle,
            parcelle_visee: ParcelleVisee::new(Arc::clone(&client)),
            territoire: Territoire::new(Arc::clone(&client)),
            telechargeur: Telechargeur::new(Arc::clone(&client), contexte.clone()),
            vignettes: Vignettes::new(Arc::clone(&client)),
            requeteur: RequeteurGeo::new(Arc::clone(&client)),
            lieux: LieuxPhoto::new(Arc::clone(&client)),
            photo: None,
            a_rouvrir: creation
                .storage
                .and_then(|stockage| stockage.get_string(CLE_DERNIERE_PHOTO))
                .filter(|id| !id.is_empty()),
            hauteur: SessionHauteur::default(),
            outils_carte: OutilsCarte::default(),
            mouvement: Mouvement::default(),
            plein_ecran: false,
            fermer_hors_plein_ecran: false,
            disposition: creation
                .storage
                .and_then(|s| s.get_string(CLE_DISPOSITION))
                .map_or(Disposition::default(), |chaine| {
                    Disposition::depuis_chaine(&chaine)
                }),
            fenetre_carte: FenetreCarte::new(
                creation
                    .storage
                    .and_then(|s| s.get_string(CLE_FORMAT))
                    .and_then(|texte| Format::lire(&texte))
                    .unwrap_or_default(),
            ),
            boite,
            filtres,
            commandes_depliees: creation
                .storage
                .and_then(|stockage| stockage.get_string(CLE_COMMANDES_DEPLIEES))
                .is_none_or(|valeur| valeur != "0"),
            favoris: creation
                .storage
                .and_then(|stockage| stockage.get_string(CLE_FAVORIS))
                .map_or(Favoris::default(), |texte| Favoris::lire(&texte)),
            ajout_favori: None,
            fichier_favoris: None,
            cap_demande: None,
            reglage: ReglageImage::lu(
                creation
                    .storage
                    .and_then(|s| s.get_string(CLE_LUMINOSITE))
                    .as_deref(),
                creation
                    .storage
                    .and_then(|s| s.get_string(CLE_CONTRASTE))
                    .as_deref(),
            ),
            capture: Capture::default(),
            suivre_le_cap: creation
                .storage
                .and_then(|stockage| stockage.get_string(CLE_SUIVRE_LE_CAP))
                .is_none_or(|valeur| valeur != "0"),
            generation: 0,
            limite_texture,
            vue_dessus,
            rendu_dessus,
            profil: ProfilEnTravers::new(
                creation
                    .storage
                    .and_then(|s| s.get_string(CLE_PROFIL))
                    .map_or(Preferences::default(), |texte| Preferences::lire(&texte)),
            ),
            recherche: None,
            recherche_point_pr: false,
            cible_sig: None,
            sig: {
                let mut sig = SessionSig::default();
                if let Some(texte) = creation
                    .storage
                    .and_then(|stockage| stockage.get_string(CLE_SIG))
                    && let Some(chemin) = chemin_couche_sig()
                {
                    sig.restaurer_depuis_session(&texte, &chemin);
                }
                sig
            },
            fiches_sig: SessionFichesSig::default(),
            derniere_zone_photo: None,
            ouverture: None,
            voisines: Voisines::default(),
            sens: Sens::default(),
            lecteur: None,
            clavier_photo_bloque: false,
            recherche_alentours: None,
            alentours_cherches: 0,
            alentours_affichee: None,
            fiches_connues: FichesConnues::default(),
            paquet: None,
            paquet_demande_pour: None,
            message: None,
            accueil_ouvert: true,
            a_propos: false,
            services,
            vidage_cache: None,
            export_dessus: ExportDessus::default(),
            message_cache: None,
            chrono: std::env::var_os("VISURA_CHRONO")
                .is_some_and(|v| !v.is_empty())
                .then(chrono_enregistre),
            client,
        }
    }

    fn chercher_photo(&mut self, contexte: &Context, position: LonLat, rayon_m: f64) {
        let (client, api, criteres) = (
            Arc::clone(&self.client),
            self.filtres.api(),
            self.filtres.criteres.clone(),
        );
        self.recherche = Some(Tache::lancer(contexte, move || {
            let sequence = criteres.sequence.as_deref();
            let photos =
                criteres.photos_autour(&api, &client, position, rayon_m, sequence, LIMITE_CLIC)?;
            Ok(photos.into_iter().min_by(|a, b| {
                distance_m(position, a.position).total_cmp(&distance_m(position, b.position))
            }))
        }));
        self.recherche_point_pr = false;
        self.cible_sig = None;
        // La dernière demande l'emporte : le résultat de l'autre est ignoré.
        self.ouverture = None;
        // Une autre photo demandée par l'utilisateur arrête la lecture.
        self.lecteur = None;
        if let Some(chrono) = &mut self.chrono {
            chrono.demander_ouverture(PRECHARGEE_A_DEMANDER);
        }
        self.message = None;
    }

    /// Cherche la photo à ouvrir pour un point localisé par le requêteur ; la dernière demande l'emporte.
    fn chercher_photo_au_point(&mut self, contexte: &Context, point: PointPr) {
        let (client, api, criteres) = (
            Arc::clone(&self.client),
            self.filtres.api(),
            self.filtres.criteres.clone(),
        );
        self.recherche = Some(Tache::lancer(contexte, move || {
            let photos = criteres.photos_autour(
                &api,
                &client,
                point.position,
                RAYON_POINT_PR_M,
                criteres.sequence.as_deref(),
                LIMITE_ALENTOURS,
            )?;
            Ok(
                choisir_photo_au_point(&photos, point.position, point.cap_pr_croissants_deg)
                    .cloned(),
            )
        }));
        self.recherche_point_pr = true;
        self.ouverture = None;
        self.lecteur = None;
        if let Some(chrono) = &mut self.chrono {
            chrono.demander_ouverture(PRECHARGEE_A_DEMANDER);
        }
        self.message = None;
    }

    /// Ouvre la photo `id`, tout de suite si elle a été préparée.
    fn ouvrir_par_id(&mut self, contexte: &Context, id: &str) {
        // Un nouvel appui pendant le chargement de cette même photo ne le relance pas.
        if self
            .ouverture
            .as_ref()
            .is_some_and(|(en_cours, _)| en_cours == id)
        {
            return;
        }
        self.recherche = None;
        self.ouverture = None;
        self.message = None;
        let voisine = self.voisines.prendre(id);
        if let Some(chrono) = &mut self.chrono {
            chrono.demander_ouverture(match voisine {
                Some(Voisine::Prete(_)) => 1,
                Some(Voisine::EnCours(_)) => 0,
                None => PRECHARGEE_A_DEMANDER,
            });
        }
        match voisine {
            Some(Voisine::Prete(photo)) => self.ouvrir_photo(*photo),
            Some(Voisine::EnCours(chargement)) => {
                self.ouverture = Some((id.to_owned(), chargement))
            }
            None => {
                let connue = self.fiches_connues.trouver(id);
                let api = self.filtres.api();
                let chargement = voisines::charger(contexte, &self.client, &api, id, connue);
                self.ouverture = Some((id.to_owned(), chargement));
            }
        }
    }

    /// Retient le sens de la marche quand `id` est la suivante ou la précédente de la photo affichée ; vrai dans ce cas.
    fn noter_sens(&mut self, id: &str) -> bool {
        let Some(photo) = &self.photo else {
            return false;
        };
        let est = |voisine: &Option<services::panoramax::Voisine>| {
            voisine.as_ref().is_some_and(|voisine| voisine.id == id)
        };
        if est(&photo.fiche.suivante) {
            self.sens = Sens::Avant;
        } else if est(&photo.fiche.precedente) {
            self.sens = Sens::Arriere;
        } else {
            return false;
        }
        true
    }

    /// Ouverture demandée par l'utilisateur. Une voisine immédiate (flèches, boutons) change seulement le sens de la
    /// lecture et compte comme un pas ; toute autre photo arrête la lecture. `cap_demande` : cap de vision demandé par
    /// un favori (degrés) ; sa photo s'ouvrira tournée vers lui.
    fn aller_a(&mut self, contexte: &Context, id: &str, cap_demande: Option<f64>) {
        self.cap_demande = cap_demande.map(|cap| (id.to_owned(), cap));
        let voisine = self.noter_sens(id);
        match &mut self.lecteur {
            Some(lecteur) if voisine => {
                lecteur.sens = self.sens;
                lecteur.marquer_pas(Instant::now());
            }
            _ => self.lecteur = None,
        }
        self.ouvrir_par_id(contexte, id);
    }

    /// Exécute une commande de la barre de lecture ou du bouton ⏯.
    fn commander_lecteur(&mut self, commande: Commande) {
        match (commande, &mut self.lecteur) {
            (Commande::Lecture, Some(lecteur)) => lecteur.basculer_pause(Instant::now()),
            (Commande::Lecture, None) => {
                if let Some(photo) = &self.photo {
                    let a_devant = match self.sens {
                        Sens::Avant => photo.fiche.suivante.is_some(),
                        Sens::Arriere => photo.fiche.precedente.is_some(),
                    };
                    let a_oppose = match self.sens {
                        Sens::Avant => photo.fiche.precedente.is_some(),
                        Sens::Arriere => photo.fiche.suivante.is_some(),
                    };
                    if !a_devant && a_oppose {
                        self.sens = match self.sens {
                            Sens::Avant => Sens::Arriere,
                            Sens::Arriere => Sens::Avant,
                        };
                    }
                }
                self.lecteur = Some(Lecteur::nouveau(self.sens, Instant::now()));
            }
            (Commande::Sens(sens), lecteur) => {
                lecteur
                    .get_or_insert_with(|| Lecteur::nouveau(sens, Instant::now()))
                    .lire_dans_le_sens(sens, Instant::now());
                self.sens = sens;
            }
            (Commande::ChoisirVitesse(vitesse), Some(lecteur)) => lecteur.choisir_vitesse(vitesse),
            (Commande::Arreter, _) => self.lecteur = None,
            (Commande::Vitesse, _) | (Commande::ChoisirVitesse(_), None) => {}
        }
    }

    /// Suit l'état réel de la fenêtre (plein écran rouvert par eframe, ou quitté par le gestionnaire de fenêtres). Une
    /// fermeture en plein écran (Alt+F4) repasse d'abord en fenêtre : eframe retient l'état de la fenêtre à la
    /// fermeture, et Visura se rouvre ainsi en fenêtre, avec sa barre de titre.
    fn suivre_plein_ecran(&mut self, contexte: &Context) {
        let (reel, fermeture) =
            contexte.input(|i| (i.viewport().fullscreen, i.viewport().close_requested()));
        if let Some(reel) = reel {
            self.plein_ecran = reel;
        }
        if fermeture && reel == Some(true) {
            contexte.send_viewport_cmd(ViewportCommand::CancelClose);
            contexte.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            self.fermer_hors_plein_ecran = true;
        } else if self.fermer_hors_plein_ecran && reel != Some(true) {
            contexte.send_viewport_cmd(ViewportCommand::Close);
        } else if self.fermer_hors_plein_ecran {
            contexte.request_repaint();
        }
    }

    /// Fait avancer la lecture : quand l'intervalle est écoulé, ouvre la plus lointaine des photos devant (trois au plus,
    /// autant que d'intervalles dus) qui est déjà prête, par le même chemin que la flèche (`ouvrir_par_id`) ; le sens
    /// est déjà celui du lecteur, donc rien à noter. Aucun pas pendant une ouverture ni tant que l'image SD manque.
    /// Arrête la lecture en fin de séquence.
    fn avancer_lecteur(&mut self, contexte: &Context) {
        let Some(mut lecteur) = self.lecteur else {
            return;
        };
        let Some(photo) = &self.photo else {
            self.lecteur = None;
            return;
        };
        if self.ouverture.is_some() || self.recherche.is_some() || photo.en_chargement() {
            return;
        }
        let courante = photo.fiche.clone();
        let (devant, _) = chaine_devant(&courante, lecteur.sens, &mut |id| {
            self.voisines
                .fiche(id)
                .cloned()
                .or_else(|| self.fiches_connues.trouver(id))
        });
        if devant.is_empty() {
            self.lecteur = None;
            return;
        }
        let pretes: Vec<bool> = devant
            .iter()
            .map(|id| self.voisines.est_prete(id))
            .collect();
        let maintenant = Instant::now();
        let dus = lecteur.intervalles_dus(maintenant);
        let attente_s = lecteur.attente(maintenant).as_secs_f64();
        if let Some(rang) = choisir_pas(dus, &pretes, attente_s) {
            lecteur.marquer_pas(maintenant);
            self.lecteur = Some(lecteur);
            self.ouvrir_par_id(contexte, &devant[rang]);
            // Le pas a lieu après le dessin : sans nouvelle image demandée, la photo ouverte n'est montrée qu'au
            // prochain événement (souris, tuile reçue), parfois des secondes plus tard.
            contexte.request_repaint();
        } else if let Some(reste) = lecteur.avant_prochain_pas(maintenant) {
            contexte.request_repaint_after(reste.max(ATTENTE_IMAGE));
        }
    }

    /// Prépare les photos voisines, et celle à deux pas dans le sens de la marche, une fois la photo courante affichée.
    fn preparer_voisines(&mut self, contexte: &Context) {
        // Pendant une ouverture, la photo affichée va être remplacée : préparer ses voisines relancerait celle qu'on ouvre.
        if self.ouverture.is_some() {
            return;
        }
        let Some(courante) = self
            .photo
            .as_ref()
            .filter(|photo| !photo.en_chargement())
            .map(|photo| photo.fiche.clone())
        else {
            return;
        };
        let a_preparer = photos_a_preparer(&courante, self.sens, |id| {
            self.voisines
                .fiche(id)
                .cloned()
                .or_else(|| self.fiches_connues.trouver(id))
        });
        let ids: Vec<&str> = a_preparer.ids.iter().map(String::as_str).collect();
        let api = self.filtres.api();
        self.voisines.preparer(&ids, |id| {
            let connue = self.fiches_connues.trouver(id);
            voisines::charger(contexte, &self.client, &api, id, connue)
        });
        if a_preparer.fiche_manquante.is_some() {
            self.demander_paquet(contexte, &courante);
        }
    }

    /// Demande en tâche de fond les fiches de la séquence autour de `courante` : les photos suivantes en marche avant
    /// (un seul appel), la recherche de la séquence en marche arrière. Une seule demande à la fois, et une seule par
    /// photo de départ : l'API n'est jamais rappelée en boucle.
    fn demander_paquet(&mut self, contexte: &Context, courante: &Photo) {
        let Some(sequence) = courante.sequence.clone() else {
            return;
        };
        if self.paquet.is_some() || self.paquet_demande_pour.as_deref() == Some(&courante.id) {
            return;
        }
        let (client, api, criteres, sens, depart) = (
            Arc::clone(&self.client),
            self.filtres.api(),
            self.filtres.criteres.clone(),
            self.sens,
            courante.clone(),
        );
        self.paquet_demande_pour = Some(courante.id.clone());
        self.paquet = Some(Tache::lancer(contexte, move || {
            let fiches = match (sens, &depart.date) {
                (Sens::Avant, Some(date)) => {
                    api.photos_suivantes_de_la_sequence(&client, &sequence, date, TAILLE_PAQUET)
                }
                (Sens::Avant, None) => Ok(Vec::new()),
                (Sens::Arriere, _) => criteres.photos_autour(
                    &api,
                    &client,
                    depart.position,
                    RAYON_SEQUENCE_M,
                    Some(&sequence),
                    LIMITE_SEQUENCE,
                ),
            };
            // Un échec est ignoré : les fiches manquantes se demandent une à une, comme sans paquet.
            fiches.unwrap_or_default()
        }));
    }

    /// Garde les fiches du paquet arrivé.
    fn relever_paquet(&mut self) {
        let Some(tache) = &mut self.paquet else {
            return;
        };
        if let Some(fiches) = tache.relever() {
            self.paquet = None;
            self.fiches_connues.retenir(fiches);
        }
    }

    /// Cherche une fois, quand la photo ouverte est affichée depuis `DELAI_ALENTOURS`, les photos proches (même
    /// séquence ou non).
    fn chercher_alentours(&mut self, contexte: &Context) {
        let Some(photo) = self.photo.as_ref().filter(|photo| {
            !photo.en_chargement() && photo.generation() != self.alentours_cherches
        }) else {
            return;
        };
        let (generation, fiche) = (photo.generation(), photo.fiche.clone());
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
            return;
        }
        self.alentours_cherches = generation;
        let (client, api, criteres) = (
            Arc::clone(&self.client),
            self.filtres.api(),
            self.filtres.criteres.clone(),
        );
        // Une nouvelle recherche remplace la précédente, dont le résultat est alors ignoré.
        self.recherche_alentours = Some(Tache::lancer(contexte, move || {
            // Chaque recherche peut échouer sans gêner l'autre : une erreur donne une liste vide.
            let autour = |rayon_m, sequence, voulues| {
                criteres
                    .photos_autour(&api, &client, fiche.position, rayon_m, sequence, voulues)
                    .unwrap_or_default()
            };
            let de_la_sequence = fiche
                .sequence
                .as_deref()
                .map(|sequence| autour(RAYON_SEQUENCE_M, Some(sequence), LIMITE_SEQUENCE))
                .unwrap_or_default();
            let toutes = autour(
                RAYON_ALENTOURS_M,
                criteres.sequence.as_deref(),
                LIMITE_ALENTOURS,
            );
            let alentours = Alentours::trier(&fiche, de_la_sequence.clone(), toutes);
            (generation, alentours, de_la_sequence)
        }));
    }

    /// Garde les photos alentour trouvées, si la photo ouverte est toujours celle pour laquelle on les cherchait ; si
    /// les deux recherches ont échoué, elles sont vides et la navigation se limite à la photo précédente et à la
    /// suivante.
    fn relever_alentours(&mut self) {
        let Some(tache) = &mut self.recherche_alentours else {
            return;
        };
        let Some((generation, alentours, fiches)) = tache.relever() else {
            return;
        };
        self.recherche_alentours = None;
        self.fiches_connues.retenir(fiches);
        if let Some(photo) = &mut self.photo
            && photo.generation() == generation
        {
            photo.alentours = alentours;
        }
    }

    /// Relève les résultats des recherches de photo.
    fn relever_photos(&mut self) {
        if let Some(tache) = &mut self.recherche
            && let Some(resultat) = tache.relever()
        {
            self.recherche = None;
            let face_au_cap = std::mem::take(&mut self.recherche_point_pr);
            match resultat {
                Ok(Some(fiche)) => {
                    let mut vue_sig = None;
                    if let Some((idx_opt, cible)) = self.cible_sig.take() {
                        if let Some(idx) = idx_opt
                            && let Some(c) = self.sig.couche()
                            && let Some(obj) = c.couche.objets.get(idx)
                        {
                            let dirs = coeur::sig::projection::directions_objet(
                                obj,
                                &fiche.id,
                                fiche.position,
                                fiche.cap_de_mesure().unwrap_or(0.0),
                                hauteur_camera(&self.hauteur.preparations, &fiche),
                                self.hauteur.preparations.calage(),
                                &c.altitudes_sol,
                            );
                            let rapport = self
                                .derniere_zone_photo
                                .map_or(1.5, |z| f64::from(z.width() / z.height().max(1.0)));
                            vue_sig = coeur::sig::projection::cadrer_directions(&dirs, rapport);
                        }
                        if vue_sig.is_none() {
                            let cap = coeur::vue::azimut(fiche.position, cible).to_degrees();
                            self.cap_demande = Some((fiche.id.clone(), cap));
                        }
                    }
                    self.ouvrir_photo_selon(
                        PhotoPrete { fiche, sd: None },
                        if face_au_cap || self.suivre_le_cap {
                            Orientation::FaceAuCap
                        } else {
                            Orientation::Garder
                        },
                    );
                    if let (Some(vue), Some(photo)) = (vue_sig, &mut self.photo) {
                        photo.vue = vue;
                    }
                }
                Ok(None) if face_au_cap => {
                    self.message = Some("Aucune photo à moins de 30 m de ce point.".to_owned());
                }
                Ok(None) => {
                    self.message = Some(if self.filtres.criteres.est_actif() {
                        format!(
                            "Aucune photo à cet endroit avec le filtre ({}).",
                            self.filtres.criteres.resume()
                        )
                    } else {
                        "Aucune photo à cet endroit : cliquez sur une ligne orange.".to_owned()
                    });
                }
                Err(erreur) => self.message = Some(erreur),
            }
        }
        if let Some((_, tache)) = &mut self.ouverture
            && let Some(resultat) = tache.relever()
        {
            self.ouverture = None;
            match resultat {
                Ok(photo) => self.ouvrir_photo(photo),
                Err(erreur) => {
                    self.lecteur = None;
                    self.message = Some(erreur);
                }
            }
        }
    }

    /// Lance l'ajout de la photo affichée aux favoris : la recherche de son lieu part sur un fil de fond, le nom
    /// automatique (« hameau – commune – voie – PR ») en attendra le résultat. Sans effet sans photo, si elle est
    /// déjà favorite ou si un ajout est déjà en cours.
    fn ajouter_le_favori(&mut self, contexte: &Context) {
        let Some(photo) = self.photo.as_ref() else {
            return;
        };
        if self.favoris.contient(&photo.fiche.id)
            || self.ajout_favori.is_some()
            || photo.en_chargement()
        {
            return;
        }
        // Cap regardé gardé seulement si la fiche connaît l'azimut de la photo, comme dans web-measures.
        let cap_vision = photo
            .fiche
            .cap
            .is_some()
            .then(|| favoris::cap_de_la_vision(photo.cap_regarde()));
        self.ajout_favori = Some(AjoutFavori::lancer(
            contexte,
            Arc::clone(&self.client),
            &photo.fiche,
            cap_vision,
        ));
    }

    /// Releve l'ajout de favori en cours : le favori prend son nom automatique (repli sur la date de prise de vue
    /// si la recherche du lieu a échoué).
    fn relever_l_ajout_de_favori(&mut self) {
        let Some(ajout) = &mut self.ajout_favori else {
            return;
        };
        let Some(resultat) = ajout.relever() else {
            if !ajout.en_cours() {
                // Le fil a paniqué avant de répondre : plus rien à attendre.
                self.ajout_favori = None;
            }
            return;
        };
        let ajout = self.ajout_favori.take().expect("ajout relevé ci-dessus");
        let lieu = resultat.ok();
        self.favoris.ajouter(ajout.en_favori(lieu.as_ref()));
    }

    /// Ouvre la fenêtre « Enregistrer sous » et écrit les favoris en JSON, sur un fil de fond ; le résultat
    /// s'affiche dans l'onglet « Favoris ».
    fn exporter_les_favoris(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.fichier_favoris.is_some() {
            return;
        }
        let texte = self.favoris.en_fichier();
        let dialogue = FileDialog::new()
            .set_title("Exporter les favoris")
            .set_file_name("favoris.json")
            .add_filter("Favoris JSON", &["json"])
            .set_parent(cadre);
        self.fichier_favoris = Some(Tache::lancer(contexte, move || {
            let Some(chemin) = dialogue.save_file() else {
                return Ok(FichierFavoris::Annule);
            };
            ecrire_atomique(&chemin, texte.as_bytes())?;
            Ok(FichierFavoris::Exporte(chemin.display().to_string()))
        }));
    }

    /// Ouvre la fenêtre « Ouvrir » et lit un fichier de favoris (export de Visura ou de web-measures), sur un fil
    /// de fond ; les favoris ajoutés et le résultat s'affichent dans l'onglet « Favoris ».
    fn importer_des_favoris(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.fichier_favoris.is_some() {
            return;
        }
        let dialogue = FileDialog::new()
            .set_title("Importer des favoris")
            .add_filter("Favoris JSON", &["json"])
            .set_parent(cadre);
        self.fichier_favoris = Some(Tache::lancer(contexte, move || {
            let Some(chemin) = dialogue.pick_file() else {
                return Ok(FichierFavoris::Annule);
            };
            let texte = fs::read_to_string(&chemin)
                .map_err(|erreur| format!("lecture impossible : {erreur}"))?;
            Ok(FichierFavoris::Importe(texte))
        }));
    }

    /// Releve l'opération de fichier des favoris : importe le texte lu ou affiche le chemin écrit.
    fn relever_le_fichier_des_favoris(&mut self) {
        let Some(tache) = &mut self.fichier_favoris else {
            return;
        };
        let Some(resultat) = tache.relever() else {
            if !tache.en_cours() {
                // Le fil a paniqué avant de répondre : plus rien à attendre.
                self.fichier_favoris = None;
            }
            return;
        };
        self.fichier_favoris = None;
        let message = match resultat {
            Ok(FichierFavoris::Annule) => return,
            Ok(FichierFavoris::Exporte(chemin)) => format!("Favoris enregistrés : {chemin}"),
            Ok(FichierFavoris::Importe(texte)) => match self.favoris.importer(&texte) {
                Ok(0) => "Favoris importés : rien de nouveau.".to_owned(),
                Ok(1) => "1 favori importé.".to_owned(),
                Ok(nombre) => format!("{nombre} favoris importés."),
                Err(erreur) => erreur,
            },
            Err(erreur) => erreur,
        };
        self.boite.noter_le_message_de_favoris(message);
    }

    /// Affiche la photo, sauf hors de la Côte-d'Or : l'ancienne reste alors à l'écran. La direction absolue regardée est gardée, sauf si « Suivre le cap » est allumé : la photo s'ouvre alors face à son cap (tangage et zoom gardés).
    /// Quand on regarde vers l'arrière du véhicule (clic au sol derrière, demi-tour), « Suivre le cap » ouvre la photo
    /// dos à son cap : la vue suit la route vers l'arrière au lieu de se retourner vers l'avant.
    fn ouvrir_photo(&mut self, prete: PhotoPrete) {
        let vers_l_arriere = self
            .photo
            .as_ref()
            .is_some_and(|photo| photo::regarde_vers_l_arriere(photo.vue.lacet));
        let orientation = match (self.suivre_le_cap, vers_l_arriere) {
            (false, _) => Orientation::Garder,
            (true, false) => Orientation::FaceAuCap,
            (true, true) => Orientation::DosAuCap,
        };
        self.ouvrir_photo_selon(prete, orientation);
    }

    /// Comme `ouvrir_photo`, avec le choix de l'orientation de la nouvelle photo.
    fn ouvrir_photo_selon(
        &mut self,
        PhotoPrete { fiche, sd }: PhotoPrete,
        orientation: Orientation,
    ) {
        if !self.territoire.contient(fiche.position) {
            self.lecteur = None;
            self.message = Some(MESSAGE_HORS_TERRITOIRE.to_owned());
            return;
        }
        self.filtres.noter_producteur_photo(&fiche);
        self.generation += 1;
        let regard = self.photo.as_ref().map(PhotoOuverte::regard);
        let regard = regard.map(|regard| match orientation {
            Orientation::Garder => regard,
            Orientation::FaceAuCap => regard.face_au_cap(&fiche),
            Orientation::DosAuCap => regard.dos_au_cap(&fiche),
        });
        // Une photo demandée par un favori avec cap s'ouvre tournée vers lui, vue de niveau ; la demande est
        // consommée quelle que soit la photo ouverte, pour ne pas resservir plus tard.
        let cap_demande = self.cap_demande.take();
        let regard = match &cap_demande {
            Some((id_attendue, cap)) if *id_attendue == fiche.id => Some(Regard {
                cap: cap.to_radians(),
                tangage: 0.0,
                champ_vertical: regard
                    .map_or(CHAMP_OUVERTURE_DEG.to_radians(), |r| r.champ_vertical),
            }),
            _ => regard,
        };
        let ancien_lacet = self.photo.as_ref().map(|photo| photo.vue.lacet);
        self.carte.suivre(fiche.position);
        self.garder_photo_quittee();
        let photo =
            PhotoOuverte::ouvrir(fiche, self.generation, self.limite_texture, regard).avec_sd(sd);
        if let Some(ancien_lacet) = ancien_lacet {
            self.mouvement
                .changer_de_photo(photo.vue.lacet - ancien_lacet);
        }
        self.photo = Some(photo);
        self.message = None;
        if let Some(chrono) = &mut self.chrono {
            chrono.photo_ouverte(self.generation);
            if self.vue_dessus.allumee {
                chrono.dessus_depart();
            }
        }
    }

    /// Remet la photo affichée, avec sa SD, parmi les voisines prêtes : si elle est encore à préparer, elle n'est pas
    /// retéléchargée.
    fn garder_photo_quittee(&mut self) {
        if let Some(ancienne) = &self.photo
            && !ancienne.en_chargement()
        {
            let fiche = ancienne.fiche.clone();
            let sd = ancienne.sd_gardee();
            let id = fiche.id.clone();
            self.voisines.garder(&id, PhotoPrete { fiche, sd });
        }
    }

    fn lancer_vidage_cache(&mut self, contexte: &Context) {
        self.message_cache = None;
        self.vidage_cache = Some(Tache::lancer(contexte, move || {
            // Même un cache désactivé, faute de place, se vide : c'est justement là que c'est utile.
            dossiers_du_cache().try_for_each(|dossier| vider_dossier(&dossier))
        }));
    }

    fn relever_vidage_cache(&mut self, contexte: &Context) {
        if let Some(tache) = &mut self.vidage_cache
            && let Some(resultat) = tache.relever()
        {
            self.vidage_cache = None;
            let texte = match resultat {
                Ok(()) => {
                    self.carte.reinitialiser_tuiles(contexte);
                    if self.client.cache().is_some() {
                        "Cache vidé".to_owned()
                    } else {
                        "Cache vidé ; il resservira au prochain démarrage".to_owned()
                    }
                }
                Err(erreur) => erreur,
            };
            self.message_cache = Some((texte, Instant::now()));
        }
        if let Some((_, quand)) = &self.message_cache {
            let ecoule = quand.elapsed();
            if ecoule >= DUREE_MESSAGE_CACHE {
                self.message_cache = None;
            } else {
                contexte.request_repaint_after(DUREE_MESSAGE_CACHE - ecoule);
            }
        }
    }

    /// Allume ou éteint la vue du dessus. Allumée : la boîte s'ouvre sur son onglet et la carte se centre sur la photo, au
    /// zoom où les 30 m de la vue tiennent dans la carte.
    fn basculer_la_vue_du_dessus(&mut self) {
        self.vue_dessus.basculer();
        if let Some(chrono) = &mut self.chrono {
            if self.vue_dessus.allumee {
                chrono.dessus_depart();
            } else {
                chrono.dessus_arret();
            }
        }
        if !self.vue_dessus.allumee {
            return;
        }
        self.boite.ouvrir(Onglet::Dessus);
        self.centrer_sur_la_vue_du_dessus();
    }

    fn centrer_sur_la_vue_du_dessus(&mut self) {
        if let Some(photo) = &self.photo {
            self.carte
                .centrer_sur_largeur(photo.fiche.position, 2.0 * DEMI_LONG);
        }
    }

    /// Ouvre ou ferme le profil en travers. À l'ouverture, la vue du dessus s'allume et la carte zoome sur la photo : les
    /// vrais bords sont sous les curseurs.
    pub fn basculer_le_profil(&mut self) {
        self.profil
            .basculer(self.photo.as_ref().map(|photo| &photo.fiche));
        if !self.profil.ouvert() {
            return;
        }
        if self.vue_dessus.allumee {
            self.centrer_sur_la_vue_du_dessus();
        } else {
            self.basculer_la_vue_du_dessus();
        }
    }

    /// Fenêtre du profil en travers, par-dessus la photo ou la carte.
    fn fenetre_du_profil(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let photo = self.photo.as_ref().map(|photo| PhotoDuProfil {
            id: &photo.fiche.id,
            lieu: self.lieux.etiquette(&photo.fiche.id),
        });
        let mesures = &mut self.hauteur.mesures;
        if profil::afficher(
            contexte,
            Some(cadre),
            &self.client,
            &mut self.profil,
            photo,
            mesures,
        ) {
            self.basculer_le_profil();
        }
    }

    /// À chaque image : fait avancer la vue du dessus (préparation, terrain, pose), demande au téléchargeur les tuiles du
    /// sol, puis la rend si quelque chose a changé.
    fn avancer_la_vue_du_dessus(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        self.vue_dessus
            .demander_le_calage(self.hauteur.mesures.largeur_active());
        let pont_connu = self
            .photo
            .as_ref()
            .and_then(|photo| self.profil.sur_un_pont(&photo.fiche.id));
        self.vue_dessus.avancer(
            contexte,
            &self.client,
            self.photo.as_mut(),
            &mut self.hauteur.preparations,
            &mut self.voisines,
            self.limite_texture,
            pont_connu,
        );
        self.rendu_dessus
            .liberer_sauf(&self.vue_dessus.cotes_des_voisines());
        self.suivre_la_photo_pour_la_largeur();
        if self.vue_dessus.allumee
            && self.vue_dessus.terrain_lu()
            && let Some(chrono) = &mut self.chrono
        {
            chrono.dessus_terrain();
        }
        let allumee = self.vue_dessus.allumee;
        let Some(photo) = &mut self.photo else {
            return;
        };
        photo.demander_le_sol(allumee && vue_dessus::possible(photo));
        let (Some(wgpu), Some((table, images_hd))) =
            (cadre.wgpu_render_state(), photo.panorama_pret())
        else {
            return;
        };
        let maintenant = Instant::now();
        if !self.vue_dessus.doit_rendre(contexte, images_hd, maintenant) {
            return;
        }
        for (cote, envois) in self.vue_dessus.envois_des_voisines() {
            self.rendu_dessus
                .appliquer_aux_voisines(&wgpu.device, &wgpu.queue, cote, envois);
        }
        let Some(entrees) = self.vue_dessus.entrees(&table) else {
            return;
        };
        let (px, sol_complet) = (
            [entrees.cadre.largeur_px, entrees.cadre.hauteur_px],
            photo.sol_complet(),
        );
        let mut renderer = wgpu.renderer.write();
        let Some(rendu_photo) = renderer.callback_resources.get::<RenduPhoto>() else {
            return;
        };
        self.rendu_dessus
            .rendre(&wgpu.device, &wgpu.queue, rendu_photo.panorama(), &entrees);
        if let Some(chrono) = &mut self.chrono {
            // Durée sur la carte graphique : du `submit` au rappel de la file, qui se relève une fois par image.
            let (fini, contexte) = (chrono.dessus_rendu(px, sol_complet), contexte.clone());
            wgpu.queue.on_submitted_work_done(move || {
                fini();
                contexte.request_repaint();
            });
        }
        let texture = self.rendu_dessus.enregistrer(&wgpu.device, &mut renderer);
        self.vue_dessus.rendu_fait(texture, maintenant);
        contexte.request_repaint();
    }

    /// Fige la vue du dessus affichée sur la carte (image du dernier rendu, coins, photo, date) et lance son export en
    /// GeoTIFF. À appeler dans l'image où l'utilisateur clique : aucun rendu ne passe entre la copie et la vue relue.
    fn lancer_l_export_du_dessus(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let (Some(wgpu), Some(vue)) = (cadre.wgpu_render_state(), self.vue_dessus.vue_affichee())
        else {
            self.export_dessus
                .echouer("aucune vue du dessus n'est affichée");
            return;
        };
        let date = self
            .fiche_en_memoire(&vue.photo)
            .and_then(|photo| photo.date);
        match self.rendu_dessus.copier_l_image(&wgpu.device, &wgpu.queue) {
            Ok(copie) => {
                self.export_dessus
                    .lancer(contexte, cadre, copie, &vue, date.as_deref());
            }
            Err(erreur) => self.export_dessus.echouer(&erreur),
        }
    }

    /// Échap abandonne le tracé de la mesure de la carte, ou éteint l'outil s'il n'y a pas de tracé. La touche est
    /// consommée : elle ne quitte alors pas le plein écran ni ne ferme un panneau. Ni quand le plein écran masque la carte,
    /// ni pendant une saisie de texte. `contexte` : celui de la fenêtre dont on lit les touches.
    fn abandonner_la_mesure_de_la_carte_si_echap(&mut self, contexte: &Context) {
        let carte_masquee = self.plein_ecran && self.disposition != Disposition::Detachee;
        if carte_masquee
            || self.outils_carte.outil().is_none()
            || contexte.text_edit_focused()
            || !contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            return;
        }
        self.outils_carte.abandonner();
    }

    /// Donne à l'outil de largeur la photo affichée, sa pose et l'accélération latérale ; sans photo, il l'oublie.
    fn suivre_la_photo_pour_la_largeur(&mut self) {
        let Some(fiche) = self.photo.as_ref().map(|photo| photo.fiche.clone()) else {
            self.hauteur.mesures.oublier_la_photo();
            return;
        };
        let acceleration = self.acceleration_de_la_photo(&fiche.id);
        let posee = self.vue_dessus.photo_calee();
        self.hauteur
            .mesures
            .suivre_la_photo(&fiche, posee, acceleration);
    }

    /// Fiche déjà en mémoire de la photo `id` : la photo affichée, une voisine préparée ou une fiche de recherche. Aucune
    /// requête.
    fn fiche_en_memoire(&mut self, id: &str) -> Option<Photo> {
        if let Some(photo) = self.photo.as_ref().filter(|photo| photo.fiche.id == id) {
            return Some(photo.fiche.clone());
        }
        self.voisines
            .fiche(id)
            .cloned()
            .or_else(|| self.fiches_connues.trouver(id))
    }

    /// Accélération latérale au passage de la photo de la vue, d'après les fiches déjà en mémoire (0 si l'une manque).
    fn acceleration_de_la_vue(&mut self, vue: &VueAffichee) -> f64 {
        self.acceleration_de_la_photo(&vue.photo)
    }

    /// Accélération latérale au passage de la photo `id`, d'après les fiches déjà en mémoire (0 si l'une manque).
    fn acceleration_de_la_photo(&mut self, id: &str) -> f64 {
        let Some(photo) = self.fiche_en_memoire(id) else {
            return 0.0;
        };
        let precedente = photo
            .precedente
            .as_ref()
            .and_then(|voisine| self.fiche_en_memoire(&voisine.id));
        let suivante = photo
            .suivante
            .as_ref()
            .and_then(|voisine| self.fiche_en_memoire(&voisine.id));
        mesure_carte::acceleration(&photo, precedente.as_ref(), suivante.as_ref())
    }

    /// Cherche la parcelle regardée par la photo, si le cadastre est affiché. Pendant la lecture d'une séquence, son
    /// étiquette se contente d'un sol plat : pas de requête d'altitude à chaque photo.
    fn suivre_la_parcelle_visee(&mut self, contexte: &Context) {
        let photo = self
            .photo
            .as_ref()
            .filter(|_| self.carte.afficher_cadastre)
            .map(|photo| PhotoRegardee {
                position: photo.fiche.position,
                cap: photo.fiche.cap.map(|_| photo.cap_regarde().to_degrees()),
            });
        let en_lecture = self.lecteur.is_some_and(|lecteur| !lecteur.en_pause);
        let avec_denivele = self.numero_de_parcelle && !en_lecture;
        self.parcelle_visee.suivre(contexte, photo, avec_denivele);
    }

    /// Clic de la carte avec un outil de mesure : pose un point ; une mesure terminée entre dans la liste (la première
    /// ouvre l'onglet « Mesures »), une mesure trop petite est refusée.
    fn poser_un_point_de_mesure(&mut self, clic: Clic) {
        let vue = self.vue_dessus.vue_affichee();
        let derniere_etape_d_une_longueur = self.outils_carte.outil() == Some(Outil::Longueur)
            && self.outils_carte.trace().len() == 1;
        let acceleration = match &vue {
            Some(vue) if derniere_etape_d_une_longueur => self.acceleration_de_la_vue(vue),
            _ => 0.0,
        };
        match self.outils_carte.poser(clic, vue.as_ref(), acceleration) {
            Issue::EnCours => {}
            Issue::TropPetite => {
                let texte = "Mesure trop petite : ignorée".to_owned();
                self.message_cache = Some((texte, Instant::now()));
            }
            Issue::Terminee(mesure) => {
                let premiere = self.hauteur.mesures.nombre_total() == 0;
                self.hauteur.mesures.ajouter_carte(mesure);
                if premiere {
                    self.boite.ouvrir(Onglet::Mesures);
                }
            }
        }
    }

    /// La carte est en grand et la photo dans la colonne ; jamais en plein écran, réservé à la photo.
    fn vues_echangees(&self) -> bool {
        !self.plein_ecran && self.disposition == Disposition::Echangee
    }

    /// Boîte d'informations, en bas de la colonne, dont la carte ou la photo garde le reste ; rend ce que l'utilisateur
    /// y a demandé (ouvrir une photo, ajouter un favori, exporter ou importer les favoris). En plein écran, la colonne
    /// est masquée, donc la boîte aussi.
    fn boite_d_informations(&mut self, ui: &mut Ui) -> ReponseBoite {
        let hauteur_colonne = ui.available_height();
        // Repliée, la boîte garde la hauteur de sa barre d'onglets et un autre identifiant : la taille retenue de la
        // boîte dépliée n'est pas écrasée.
        let panneau = if self.boite.repliee {
            Panel::bottom("boite_infos_repliee").resizable(false)
        } else {
            Panel::bottom("boite_infos")
                .resizable(true)
                .default_size(hauteur_colonne * PART_BOITE)
                .min_size(HAUTEUR_MIN_BOITE)
                .max_size((hauteur_colonne - HAUTEUR_MIN_VUE).max(HAUTEUR_MIN_BOITE))
        };
        panneau
            .frame(Frame::side_top_panel(ui.style()).inner_margin(Margin::ZERO))
            .show(ui, |ui| self.contenu_de_la_boite(ui))
            .inner
    }

    /// Colonne quand la carte est détachée : de quoi la ramener, puis la boîte sur toute la hauteur.
    fn colonne_sans_carte(&mut self, ui: &mut Ui) -> ReponseBoite {
        Frame::NONE
            .inner_margin(Margin::symmetric(fiche::MARGE_CONTENU, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::note(ui, "Carte dans sa propre fenêtre");
                    if ui.button("Remettre la carte ici").clicked() {
                        self.disposition = Disposition::Normale;
                        ui.ctx().request_repaint();
                    }
                });
            });
        self.contenu_de_la_boite(ui)
    }

    fn contenu_de_la_boite(&mut self, ui: &mut Ui) -> ReponseBoite {
        let lieu = self
            .photo
            .as_ref()
            .and_then(|photo| self.lieux.etiquette(&photo.fiche.id));
        let etat_favoris = (self.ajout_favori.is_some(), self.fichier_favoris.is_some());
        self.boite.afficher(
            ui,
            &mut self.hauteur.mesures,
            &mut self.hauteur.preparations,
            self.photo.as_ref(),
            lieu,
            (
                &mut self.vue_dessus,
                self.limite_texture,
                &mut self.export_dessus,
            ),
            &mut self.favoris,
            etat_favoris,
            (&self.services, self.vidage_cache.is_some()),
            &mut self.filtres,
            (
                &mut self.sig,
                self.fiches_sig.est_occupee(),
                self.fiches_sig.message(),
            ),
        )
    }

    /// Exécute une action qui perd du travail sur la couche SIG, ou la met en attente de confirmation.
    fn demander_action_sensible(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
        action: ActionSensible,
    ) {
        if self.fiches_sig.est_occupee() {
            self.sig
                .signaler("Couche inchangée : des fiches PDF sont en préparation.");
            return;
        }
        if let Some(action) = self.sig.autoriser(action) {
            self.executer_action_sensible(contexte, cadre, action);
        }
    }

    /// Touche Suppr dans la fenêtre courante (principale ou carte détachée) : demande à confirmer la suppression de
    /// l'objet SIG sélectionné.
    fn supprimer_l_objet_au_clavier(&mut self, contexte: &Context) {
        // La saisie se vérifie dans cette fenêtre-ci : chacune a son champ actif.
        if !self.clavier_photo_bloque
            && !contexte.text_edit_focused()
            && !self.hauteur.mesures.outil_de_photo_actif()
            && let Some(index) = self.sig.suppression_au_clavier(contexte)
        {
            // Toujours mise en attente : une suppression se confirme.
            self.sig.autoriser(ActionSensible::Supprimer(index));
        }
    }

    fn executer_action_sensible(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
        action: ActionSensible,
    ) {
        match action {
            ActionSensible::Retirer => self.sig.retirer(),
            ActionSensible::Importer => self.sig.lancer_import(contexte, cadre),
            ActionSensible::ImporterChemins(chemins) => {
                self.sig.importer_chemins(contexte, chemins);
            }
            ActionSensible::Supprimer(index) => self.sig.supprimer_objet(index),
        }
    }

    /// Reconfigure le filaire, abandonne ce qui a été demandé avec l'ancien filtre et ferme la photo ouverte si elle ne
    /// passe plus le nouveau, ou si l'instance a changé.
    fn appliquer_filtres(&mut self, instance_changee: bool) {
        if instance_changee {
            // Une séquence n'existe que dans son instance.
            self.filtres.retirer_sequence();
            self.boite.synchroniser_sequence("");
            self.fiches_connues = FichesConnues::default();
            self.voisines = Voisines::default();
        }
        self.carte
            .reconfigurer_filaire(self.filtres.api(), self.filtres.criteres.clone());
        self.abandonner_les_recherches();
        let Some(photo) = &mut self.photo else {
            return;
        };
        photo.alentours = Alentours::default();
        let raison = if instance_changee {
            "l'instance Panoramax a changé".to_owned()
        } else if !self.filtres.criteres.accepte_photo(&photo.fiche) {
            format!("hors du filtre ({})", self.filtres.criteres.resume())
        } else {
            return;
        };
        self.photo = None;
        self.lecteur = None;
        self.message = Some(format!("Photo fermée : {raison}."));
    }

    /// Oublie les photos demandées et non encore reçues ; les alentours de la photo affichée seront cherchés à nouveau.
    fn abandonner_les_recherches(&mut self) {
        self.recherche = None;
        self.recherche_point_pr = false;
        self.cible_sig = None;
        self.ouverture = None;
        self.cap_demande = None;
        self.paquet = None;
        self.paquet_demande_pour = None;
        self.recherche_alentours = None;
        self.alentours_affichee = None;
        self.alentours_cherches = 0;
    }

    fn interrupteurs(&self) -> Interrupteurs {
        Interrupteurs {
            plein_ecran: self.plein_ecran,
            suivre_le_cap: self.suivre_le_cap,
            commandes_depliees: self.commandes_depliees,
            vue_du_dessus: self.vue_dessus.allumee,
            profil: self.profil.ouvert(),
            sens: self.sens,
            lecteur: self.lecteur,
            reduite: self.vues_echangees(),
            rotation_de_la_carte: 0.0,
            saisie_texte: self.clavier_photo_bloque,
        }
    }

    /// Panneau de la photo, en grand ou dans la colonne : message éventuel, puis photo ou consigne.
    fn panneau_photo(
        &mut self,
        ui: &mut Ui,
        rotation_de_la_carte: f64,
    ) -> Option<ActionVisionneuse> {
        let interrupteurs = Interrupteurs {
            rotation_de_la_carte,
            ..self.interrupteurs()
        };
        if let Some(message) = &self.message {
            theme::alerte(ui, theme::COULEUR_DANGER, message);
        }
        match &mut self.photo {
            Some(photo) => visionneuse::afficher(
                ui,
                photo,
                Outils {
                    telechargeur: &self.telechargeur,
                    vignettes: &mut self.vignettes,
                    lieu: self.lieux.etiquette(&photo.fiche.id),
                    reglage: &mut self.reglage,
                    capture: &mut self.capture,
                    sig: &mut self.sig,
                    masque_fiche: self.fiches_sig.capture_en_cours(),
                    zone_photo: &mut self.derniere_zone_photo,
                    parcelle: (self.carte.afficher_cadastre && self.numero_de_parcelle)
                        .then_some(&self.parcelle_visee),
                },
                &mut self.hauteur,
                &mut self.mouvement,
                Dosage::default(),
                interrupteurs,
            ),
            None => {
                if !interrupteurs.saisie_texte {
                    historique::raccourcis(ui, &mut self.hauteur.mesures, &mut self.sig);
                }
                if !interrupteurs.reduite {
                    ui.horizontal(|ui| {
                        visionneuse::bouton_largeur(ui, false, &mut self.hauteur);
                        visionneuse::bouton_hauteur(ui, false, &mut self.hauteur);
                    });
                }
                ui.centered_and_justified(|ui| {
                    ui.add(
                        Label::new(RichText::new("Cliquez sur une ligne orange de la carte pour afficher une photo Panoramax.").color(Color32::GRAY))
                            .wrap(),
                    );
                });
                None
            }
        }
    }
}

/// Délai minimal avant de revérifier si une photo est prête pour la lecture (valeur de départ, à ajuster à l'essai).
const ATTENTE_IMAGE: Duration = Duration::from_millis(30);

/// Clé de la préférence « commandes de la photo dépliées » (« 1 » ou « 0 ») dans le stockage de l'application.
const CLE_COMMANDES_DEPLIEES: &str = "commandes_depliees";

/// Orientation d'une photo qu'on ouvre.
#[derive(Clone, Copy)]
enum Orientation {
    /// Garder la direction absolue regardée.
    Garder,
    /// Face au cap de la photo (vers l'avant du véhicule).
    FaceAuCap,
    /// Dos au cap de la photo (vers l'arrière du véhicule).
    DosAuCap,
}

/// Clé de l'interrupteur « Suivre le cap » (« 1 » ou « 0 ») ; activé au premier lancement.
const CLE_SUIVRE_LE_CAP: &str = "suivre_le_cap";

/// Clé de l'onglet de la boîte d'informations (voir `Onglet::en_chaine`).
const CLE_ONGLET: &str = "onglet_boite";

/// Clé de l'état replié de la boîte d'informations (« 1 » ou « 0 »).
const CLE_BOITE_REPLIEE: &str = "boite_repliee";

/// Clé de l'identifiant de la dernière photo ouverte, rouverte au lancement suivant.
const CLE_DERNIERE_PHOTO: &str = "derniere_photo";

/// Clé des favoris (JSON `[{ id, name, titre, cap, commune, voie }]`) dans le stockage de l'application.
const CLE_FAVORIS: &str = "favoris";

/// Clé de l'instance Panoramax et des filtres des photos (JSON) dans le stockage de l'application.
const CLE_FILTRES: &str = "filtres";

/// Affichage du filaire Panoramax sur la carte (`"1"` ou `"0"`).
const CLE_AFFICHER_FILAIRE: &str = "afficher_filaire";

/// Cadastre sur la carte, et numéro de la parcelle visée dans la photo (`"1"` ou `"0"`).
const CLE_AFFICHER_CADASTRE: &str = "afficher_cadastre";
const CLE_NUMERO_DE_PARCELLE: &str = "numero_de_parcelle";

/// Réglages et métadonnées de la couche SIG chargée (JSON) dans le stockage de l'application.
const CLE_SIG: &str = "couche_sig";

/// Fichier GeoJSON où la couche SIG en cours est conservée entre séances (dans le dossier de données d'eframe).
fn chemin_couche_sig() -> Option<std::path::PathBuf> {
    eframe::storage_dir("Visura").map(|dossier| dossier.join("couche-sig.geojson"))
}

/// Taille au plus de chacun des deux dossiers du cache, ramenée à chaque démarrage.
const TAILLE_MAX_CACHE: u64 = 2 * 1024 * 1024 * 1024;
/// Valeur de la colonne `prechargee` du chronomètre quand la photo n'était pas dans les voisines préparées.
const PRECHARGEE_A_DEMANDER: u8 = 2;

/// Ce que rendent les vues après une image.
struct Vues {
    reponse_boite: ReponseBoite,
    /// Action de la visionneuse, sinon touche tapée dans la fenêtre de la carte.
    action_photo: Option<ActionVisionneuse>,
    carte: Option<CarteAffichee>,
}

impl Visura {
    /// Retire le focus à l'appui sur Entrée : sinon elle actionnerait le bouton qui l'a, dont ⏯.
    fn liberer_la_touche_entree(&self, contexte: &Context) {
        if !self.clavier_photo_bloque
            && self.photo.is_some()
            && contexte.memory(|m| m.focused().is_some())
            && contexte.input(|i| !i.modifiers.any() && i.key_pressed(Key::Enter))
        {
            contexte.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }

    /// Relève les résultats des tâches de fond.
    fn relever_les_taches(&mut self, contexte: &Context) {
        self.relever_photos();
        self.relever_l_ajout_de_favori();
        self.relever_le_fichier_des_favoris();
        self.relever_alentours();
        self.relever_paquet();
        self.services.relever();
        self.relever_vidage_cache(contexte);
        self.export_dessus.relever();
        self.sig.relever();
        if let Some(emprise) = self.sig.prendre_emprise_a_cadrer() {
            self.carte.cadrer_emprise(emprise);
        }
    }

    /// Importe dans la couche SIG les fichiers déposés sur la fenêtre.
    fn importer_les_fichiers_deposes(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let fichiers_deposes: Vec<_> = contexte.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "geojson"
                                | "json"
                                | "zip"
                                | "shp"
                                | "dbf"
                                | "prj"
                                | "cpg"
                                | "csv"
                                | "txt"
                        )
                    })
                })
                .collect()
        });
        if !fichiers_deposes.is_empty() {
            self.demander_action_sensible(
                contexte,
                cadre,
                ActionSensible::ImporterChemins(fichiers_deposes),
            );
            self.boite.ouvrir(Onglet::Sig);
        }
    }

    /// Demande l'altitude du sol des objets SIG proches de la photo et de ses voisines connues.
    fn lire_les_altitudes_du_sig(&mut self, contexte: &Context) {
        if let Some(photo) = self.photo.as_ref() {
            let mut cameras = vec![photo.fiche.position];
            let mut suivant = photo.fiche.suivante.clone();
            for _ in 0..5 {
                let Some(v) = suivant else { break };
                let Some(f) = self.fiches_connues.trouver(&v.id) else {
                    break;
                };
                cameras.push(f.position);
                suivant = f.suivante;
            }
            let mut precedent = photo.fiche.precedente.clone();
            for _ in 0..5 {
                let Some(v) = precedent else { break };
                let Some(f) = self.fiches_connues.trouver(&v.id) else {
                    break;
                };
                cameras.push(f.position);
                precedent = f.precedente;
            }
            self.sig
                .actualiser_altitudes(contexte, &self.client, &cameras);
        }
    }

    /// Cadre la carte sur la séquence demandée au filtre, une fois trouvée.
    fn suivre_la_sequence_filtree(&mut self) {
        if let Some(sequence) = self.filtres.avancer() {
            self.boite.synchroniser_sequence(&sequence.id);
            self.appliquer_filtres(false);
            if let Some(emprise) = sequence.emprise {
                self.carte.cadrer_emprise(emprise);
            }
        }
    }

    /// Le profil et la vue du dessus savent si la photo est posée sur un pont : le sol plat s'y impose et le
    /// LiDAR du fond franchi est écarté, et tout retombe dès qu'une lecture tranche pour une photo hors pont.
    fn poser_la_photo_sur_un_pont(&mut self) {
        if let Some(photo) = self.photo.as_ref() {
            let pont = self
                .profil
                .sur_un_pont(&photo.fiche.id)
                .or_else(|| self.vue_dessus.pont_de_la_photo(&photo.fiche.id));
            if self
                .hauteur
                .preparations
                .poser_sur_un_pont_automatique(pont)
            {
                self.hauteur.mesures.marquer_a_recalculer();
            }
        }
    }

    /// Affiche la boîte d'informations, la carte et la photo selon la disposition choisie.
    fn afficher_les_vues(&mut self, ui: &mut Ui) -> Vues {
        // En plein écran, la photo est seule ; la colonne retrouve sa largeur en sortant.
        // Choix figé pour l'image : un clic sur un bouton de disposition ne compte qu'à la suivante.
        let echangees = self.vues_echangees();
        let detachee = self.disposition == Disposition::Detachee;
        let largeur_colonne = (ui.available_width() * PART_COLONNE).max(LARGEUR_MIN_COLONNE);
        let mut reponse_boite = ReponseBoite::default();
        let (mut action_photo, mut carte) = (None, None);
        if !self.plein_ecran {
            Panel::right("colonne")
                .resizable(true)
                .default_size(largeur_colonne)
                .min_size(LARGEUR_MIN_COLONNE)
                .frame(Frame::NONE)
                .show(ui, |ui| {
                    if detachee {
                        reponse_boite = self.colonne_sans_carte(ui);
                        return;
                    }
                    reponse_boite = self.boite_d_informations(ui);
                    if echangees {
                        let cadre = Frame::central_panel(ui.style());
                        action_photo = cadre.show(ui, |ui| self.panneau_photo(ui, 0.0)).inner;
                    } else {
                        // Isoler la carte dans son propre Ui : `boite_d_informations` a élargi le `min_rect` de `ui`
                        // en bas ; sans ce cadre, `walkers::Map::ui_contains_pointer()` resterait vrai sur la boîte
                        // d'informations et la molette zoomerait la carte en fin de défilement.
                        carte = Some(Frame::NONE.show(ui, |ui| self.afficher_la_carte(ui)).inner);
                    }
                });
        }
        // Après la boîte, qui dit quelle mesure mettre en évidence sur la carte, et avant la photo, que ses touches tournent.
        let mut clavier = ClavierDeLaCarte::default();
        if detachee {
            let (affichee, touches) = self.afficher_la_fenetre_de_la_carte(ui.ctx());
            carte = Some(affichee);
            clavier = touches;
        } else {
            self.fenetre_carte.fermer();
        }
        if echangees {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| carte = Some(self.afficher_la_carte(ui)));
        } else {
            CentralPanel::default().show(ui, |ui| {
                action_photo = self.panneau_photo(ui, clavier.rotation);
            });
        }
        Vues {
            reponse_boite,
            action_photo: action_photo.or(clavier.action),
            carte,
        }
    }

    /// Exécute ce que la boîte d'informations demande.
    fn repondre_a_la_boite(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
        reponse: ReponseBoite,
    ) {
        if let Some(choix) = reponse.a_ouvrir {
            self.aller_a(contexte, &choix.id, choix.cap);
        }
        if reponse.ajouter_favori {
            self.ajouter_le_favori(contexte);
        }
        if reponse.exporter_favoris {
            self.exporter_les_favoris(contexte, cadre);
        }
        if reponse.importer_favoris {
            self.importer_des_favoris(contexte, cadre);
        }
        if reponse.verifier_services {
            self.services.lancer(contexte, &self.client);
        }
        if reponse.vider_cache {
            self.lancer_vidage_cache(contexte);
        }
        if reponse.ouvrir_a_propos {
            self.a_propos = true;
        }
        if reponse.filtres_modifies || reponse.instance_modifiee {
            self.appliquer_filtres(reponse.instance_modifiee);
        }
        if let Some(id) = reponse.appliquer_sequence {
            self.filtres
                .lancer_resolution_sequence(contexte, &self.client, id);
        }
        if reponse.retirer_sequence {
            self.filtres.retirer_sequence();
            self.appliquer_filtres(false);
        }
        if self.export_dessus.prendre_la_demande() {
            self.lancer_l_export_du_dessus(contexte, cadre);
        }
        if let Some(action) = reponse.action_sig {
            self.executer_action_sig(contexte, cadre, action);
        }
    }

    /// Exécute une action de l'onglet « SIG ».
    fn executer_action_sig(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
        action: ActionSig,
    ) {
        self.sig.appliquer_saisie();
        match action {
            ActionSig::Importer => {
                self.demander_action_sensible(contexte, cadre, ActionSensible::Importer);
            }
            ActionSig::Enregistrer => self.sig.lancer_enregistrement(contexte, cadre),
            ActionSig::ExporterGeoJson => self.sig.lancer_export_geojson(contexte, cadre),
            ActionSig::ExporterCsv => self.sig.lancer_export_csv(contexte, cadre),
            ActionSig::Retirer => {
                self.demander_action_sensible(contexte, cadre, ActionSensible::Retirer);
            }
            ActionSig::Supprimer(index) => {
                let suppression = ActionSensible::Supprimer(index);
                self.demander_action_sensible(contexte, cadre, suppression);
            }
            ActionSig::AllerObjet(index) => {
                if let Some(pos) = self
                    .sig
                    .couche()
                    .and_then(|c| c.couche.objets.get(index))
                    .and_then(|o| o.geometrie.centre())
                {
                    self.carte.suivre(pos);
                    self.chercher_photo(contexte, pos, 100.0);
                    self.cible_sig = Some((Some(index), pos));
                }
            }
            ActionSig::FicheObjet(index) => {
                self.fiches_sig.ouvrir_dialogue_objet(&self.sig, index);
            }
            ActionSig::FichesTous => {
                self.fiches_sig.ouvrir_dialogue_tous(&self.sig);
            }
        }
    }

    /// Exécute une action faite sur la carte.
    fn executer_action_carte(&mut self, contexte: &Context, action: ActionCarte) {
        match action {
            ActionCarte::Cliquer { position, rayon_m } => {
                self.chercher_photo(contexte, position, rayon_m);
            }
            ActionCarte::Poser(clic) => self.poser_un_point_de_mesure(clic),
            ActionCarte::Abandonner => {
                self.outils_carte.abandonner();
            }
            ActionCarte::ReglerLeProfil(geste) => {
                self.profil.regler(geste, &mut self.hauteur.mesures);
                contexte.request_repaint();
            }
            ActionCarte::AjouterObjetSig(position) => {
                self.sig.ajouter_point_carte(position);
                self.boite.ouvrir(Onglet::Sig);
                contexte.request_repaint();
            }
            ActionCarte::SelectionnerObjetSig(index) => {
                self.sig.selectionner(index);
                self.boite.ouvrir(Onglet::Sig);
                contexte.request_repaint();
            }
        }
    }

    /// Exécute une action de la visionneuse, ou de la même touche dans la fenêtre de la carte.
    fn executer_action_photo(&mut self, contexte: &Context, action: ActionVisionneuse) {
        match action {
            ActionVisionneuse::Aller(id) => self.aller_a(contexte, &id, None),
            ActionVisionneuse::Lecteur(commande) => {
                self.commander_lecteur(commande);
                contexte.request_repaint();
            }
            ActionVisionneuse::PleinEcran => {
                self.plein_ecran = !self.plein_ecran;
                contexte.send_viewport_cmd(ViewportCommand::Fullscreen(self.plein_ecran));
            }
            ActionVisionneuse::BasculerCommandes => {
                self.commandes_depliees = !self.commandes_depliees;
            }
            ActionVisionneuse::SuivreLeCap => self.suivre_le_cap = !self.suivre_le_cap,
            ActionVisionneuse::Profil => self.basculer_le_profil(),
            ActionVisionneuse::VueDuDessus => self.basculer_la_vue_du_dessus(),
        }
    }

    /// Fait avancer les fiches PDF des objets SIG.
    fn avancer_les_fiches(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.fiches_sig.est_occupee() {
            // La lecture changerait la photo pendant la capture des fiches.
            self.lecteur = None;
        }
        let api_filtres = self.filtres.api();
        let action_fiches = self.fiches_sig.avancer(ContexteFiches {
            ctx: contexte,
            cadre,
            client: &self.client,
            api: &api_filtres,
            filtre: &self.filtres.criteres,
            sig: &mut self.sig,
            carte: &mut self.carte,
            fond: self.fond,
            disposition: self.disposition,
            photo: self.photo.as_mut(),
            preparations: &self.hauteur.preparations,
            zone_photo: self.derniere_zone_photo,
        });
        if let Some(ActionFiches::OuvrirPhoto(fiche)) = action_fiches {
            // Une ouverture demandée avant la fiche remplacerait la photo à capturer.
            self.recherche = None;
            self.ouverture = None;
            self.ouvrir_photo_selon(PhotoPrete { fiche, sd: None }, Orientation::FaceAuCap);
            self.mouvement.arreter();
        }
    }

    /// Fin de l'image : la mesure du chronomètre et son texte.
    fn terminer_le_chrono(&mut self, contexte: &Context, carte: Option<&CarteAffichee>) {
        if let Some(chrono) = &mut self.chrono {
            chrono.terminer(&FinImage {
                carte_s: carte.map(|carte| carte.duree_s),
                cache_carte: carte.map(|_| self.carte.couches_fixes_reutilisees()),
                photo: self.photo.as_ref().map_or(0, PhotoOuverte::generation),
                animation: self.mouvement.en_cours(),
                sd_affichee: self
                    .photo
                    .as_ref()
                    .is_some_and(|p| !p.en_chargement() && p.erreur.is_none()),
                hd_en_cours: self.photo.as_ref().is_some_and(PhotoOuverte::hd_en_cours),
            });
            afficher_chrono(contexte, &chrono.texte());
        }
    }
}

impl eframe::App for Visura {
    fn save(&mut self, stockage: &mut dyn eframe::Storage) {
        stockage.set_string(
            CLE_COMMANDES_DEPLIEES,
            if self.commandes_depliees { "1" } else { "0" }.to_owned(),
        );
        stockage.set_string(CLE_LUMINOSITE, self.reglage.luminosite.to_string());
        stockage.set_string(CLE_CONTRASTE, self.reglage.contraste.to_string());
        stockage.set_string(
            CLE_SUIVRE_LE_CAP,
            if self.suivre_le_cap { "1" } else { "0" }.to_owned(),
        );
        stockage.set_string(CLE_DISPOSITION, self.disposition.en_chaine().to_owned());
        stockage.set_string(CLE_FORMAT, self.fenetre_carte.format.texte());
        stockage.set_string(CLE_ONGLET, self.boite.onglet.en_chaine().to_owned());
        stockage.set_string(
            CLE_BOITE_REPLIEE,
            if self.boite.repliee { "1" } else { "0" }.to_owned(),
        );
        stockage.set_string(CLE_REGLAGES_DESSUS, self.vue_dessus.reglages.texte());
        stockage.set_string(CLE_PROFIL, self.profil.preferences.texte());
        stockage.set_string(CLE_FAVORIS, self.favoris.en_chaine());
        stockage.set_string(CLE_FILTRES, self.filtres.en_chaine());
        for (cle, valeur) in [
            (CLE_AFFICHER_CADASTRE, self.carte.afficher_cadastre),
            (CLE_NUMERO_DE_PARCELLE, self.numero_de_parcelle),
        ] {
            stockage.set_string(cle, if valeur { "1" } else { "0" }.to_owned());
        }
        stockage.set_string(
            CLE_AFFICHER_FILAIRE,
            if self.carte.afficher_filaire {
                "1"
            } else {
                "0"
            }
            .to_owned(),
        );
        if let Some(photo) = &self.photo {
            stockage.set_string(CLE_DERNIERE_PHOTO, photo.fiche.id.clone());
        }
        if let Some(chemin) = chemin_couche_sig() {
            stockage.set_string(CLE_SIG, self.sig.sauvegarder_session(&chemin));
        }
    }

    /// Appelé après la dernière sauvegarde : la couche SIG doit être écrite avant la fermeture.
    fn on_exit(&mut self) {
        self.sig.terminer_sauvegarde();
    }

    fn ui(&mut self, ui: &mut Ui, cadre: &mut eframe::Frame) {
        let contexte = ui.ctx().clone();
        let saisie_texte = contexte.text_edit_focused();
        self.sig.bloquer_les_gestes(self.fiches_sig.est_occupee());
        self.clavier_photo_bloque = saisie_texte
            || self.accueil_ouvert
            || self.a_propos
            || self.fiches_sig.est_occupee()
            || self.sig.a_confirmer().is_some()
            || Popup::is_any_open(&contexte);
        self.liberer_la_touche_entree(&contexte);
        self.supprimer_l_objet_au_clavier(&contexte);
        if let Some(chrono) = &mut self.chrono {
            chrono.ajouter(Instant::now(), cadre.info().cpu_usage);
        }
        self.suivre_plein_ecran(&contexte);
        self.abandonner_la_mesure_de_la_carte_si_echap(&contexte);
        if self.profil.ouvert() && !self.plein_ecran {
            // Avant la photo, que ces touches tournent
            self.profil.saisie.prendre_les_fleches(&contexte);
            self.carte.saisie_du_profil.prendre_les_fleches(&contexte);
        }
        self.territoire.avancer(&contexte);
        if let Some(id) = self.a_rouvrir.take() {
            self.ouvrir_par_id(&contexte, &id);
        }
        self.relever_les_taches(&contexte);
        self.importer_les_fichiers_deposes(&contexte, cadre);
        self.lire_les_altitudes_du_sig(&contexte);
        self.suivre_la_sequence_filtree();
        self.poser_la_photo_sur_un_pont();
        self.hauteur.avancer(
            &contexte,
            &self.client,
            self.photo.as_ref().map(|p| &p.fiche),
        );

        self.avancer_la_vue_du_dessus(&contexte, cadre);
        self.profil.avancer(
            &contexte,
            &self.client,
            self.photo.as_ref().map(|photo| &photo.fiche),
            (
                &mut self.hauteur.preparations,
                self.hauteur.mesures.recalages(),
            ),
            self.lecteur.is_some_and(|lecteur| !lecteur.en_pause),
        );
        self.suivre_la_parcelle_visee(&contexte);
        self.boite.suivre_la_mesure(
            self.hauteur.mesures.outil_de_photo_actif(),
            self.hauteur.mesures.nombre_total() == 0,
        );
        // La liste des mesures, si elle est affichée, dit quelle mesure de la carte est survolée.
        self.hauteur.mesures.survoler_carte(None);
        let Vues {
            reponse_boite,
            action_photo,
            carte,
        } = self.afficher_les_vues(ui);
        if let Some(point) = self.requeteur.prendre_point_pr() {
            self.chercher_photo_au_point(&contexte, point);
        }

        self.repondre_a_la_boite(&contexte, cadre, reponse_boite);
        if let Some(action) = confirmation_sig::afficher(&contexte, &mut self.sig) {
            self.executer_action_sensible(&contexte, cadre, action);
        }
        if let Some(idx) = self.sig.prendre_demande_fiche_objet() {
            self.sig.appliquer_saisie();
            self.fiches_sig.ouvrir_dialogue_objet(&self.sig, idx);
        }
        if let Some(action) = carte.as_ref().and_then(|carte| carte.action) {
            self.executer_action_carte(&contexte, action);
        }
        if let Some(action) = action_photo {
            self.executer_action_photo(&contexte, action);
        }
        self.avancer_lecteur(&contexte);
        self.preparer_voisines(&contexte);
        self.chercher_alentours(&contexte);
        let fiche = self
            .photo
            .as_ref()
            .filter(|photo| !photo.en_chargement())
            .map(|photo| &photo.fiche);
        let lecture_en_cours = self.lecteur.is_some_and(|lecteur| !lecteur.en_pause);
        self.lieux.avancer(&contexte, fiche, lecture_en_cours);
        if self.profil.ouvert() && !self.plein_ecran {
            self.fenetre_du_profil(&contexte, cadre);
        }
        a_propos::fenetre(&contexte, &mut self.a_propos);
        accueil::afficher(&contexte, &mut self.accueil_ouvert);
        self.avancer_les_fiches(&contexte, cadre);
        self.terminer_le_chrono(&contexte, carte.as_ref());
    }
}

/// Chronomètre qui enregistre dans le dossier de cache de l'application (`chrono`), sinon dans le dossier temporaire.
fn chrono_enregistre() -> Chrono {
    let dossier = dossier_cache(APPLICATION, "chrono").unwrap_or_else(|_| std::env::temp_dir());
    Chrono::enregistrant_dans(&dossier)
}

/// Affiche le texte du chronomètre en bas à gauche : petit texte gris sur fond sombre.
fn afficher_chrono(contexte: &Context, texte: &str) {
    Area::new(Id::unique("chrono"))
        .order(Order::Tooltip)
        .anchor(Align2::LEFT_BOTTOM, Vec2::new(6.0, -6.0))
        .interactable(false)
        .show(contexte, |ui| {
            Frame::NONE
                .fill(Color32::from_black_alpha(190))
                .inner_margin(4.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(texte).small().color(Color32::GRAY));
                });
        });
}

/// Icône des fenêtres de Visura, aux traits renforcés : elle s'affiche surtout à 16 et 32 pixels.
fn icone() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icone-fenetre.png"))
        .expect("l'icône intégrée au programme est un PNG valide")
}

/// Options de la fenêtre. Sous Windows, DX12 puis GL : le rendu Vulkan de certains pilotes est instable.
fn options_fenetre() -> eframe::NativeOptions {
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        surface: eframe::egui_wgpu::SurfaceConfig::HIGH_THROUGHPUT,
        ..Default::default()
    };
    #[cfg(target_os = "windows")]
    {
        let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = eframe::egui_wgpu::wgpu::Backends::from_env()
            .unwrap_or(
                eframe::egui_wgpu::wgpu::Backends::DX12 | eframe::egui_wgpu::wgpu::Backends::GL,
            );
        wgpu_options.wgpu_setup = eframe::egui_wgpu::WgpuSetup::CreateNew(setup);
    }
    eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Visura")
            .with_app_id("visura")
            .with_icon(icone())
            .with_maximized(true),
        wgpu_options,
        ..Default::default()
    }
}

fn main() -> eframe::Result {
    eframe::run_native(
        "Visura",
        options_fenetre(),
        Box::new(|creation| Ok(Box::new(Visura::new(creation)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_recherche_alentour_attend_que_la_photo_soit_affichee_depuis_un_moment() {
        let debut = Instant::now();
        assert_eq!(reste_avant_recherche(debut, debut), Some(DELAI_ALENTOURS));
        assert!(reste_avant_recherche(debut, debut + DELAI_ALENTOURS / 2).is_some());
        assert_eq!(reste_avant_recherche(debut, debut + DELAI_ALENTOURS), None);
    }

    #[test]
    fn la_boite_d_informations_n_entre_pas_dans_le_survol_de_la_carte() {
        use eframe::egui::{Event, Pos2, RawInput, Rect, pos2};

        let tester = |pointeur: Pos2| {
            let contexte = Context::default();
            let entree = RawInput {
                screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 800.0))),
                events: vec![Event::PointerMoved(pointeur)],
                ..Default::default()
            };
            let mut parent_contient = false;
            let mut cadre_carte_contient = false;
            let mut sortie = contexte.run_ui(entree, |ui| {
                Panel::right("colonne").default_size(300.0).show(ui, |ui| {
                    Panel::bottom("boite_infos")
                        .default_size(250.0)
                        .show(ui, |ui| {
                            ui.allocate_space(ui.available_size());
                        });
                    parent_contient = ui.ui_contains_pointer();
                    Frame::NONE.show(ui, |ui| {
                        ui.allocate_space(ui.available_size());
                        cadre_carte_contient = ui.ui_contains_pointer();
                    });
                });
            });
            sortie.textures_delta.clear();
            (parent_contient, cadre_carte_contient)
        };

        // Pointeur dans la boîte d'informations (en bas à droite) : le parent le voit, pas la carte.
        let (parent_boite, carte_boite) = tester(pos2(850.0, 700.0));
        assert!(parent_boite);
        assert!(!carte_boite);

        // Pointeur dans la zone de la carte (en haut à droite) : la carte le voit.
        let (_, carte_dessus) = tester(pos2(850.0, 200.0));
        assert!(carte_dessus);
    }
}
