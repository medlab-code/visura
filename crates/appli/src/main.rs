// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visura : photo Panoramax (360° ou classique), carte IGN avec le filaire Panoramax et boîte d'informations.

// Sous Windows, pas de fenêtre de console en version optimisée.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod barre_sombre;
mod boite;
mod carte;
mod chrono;
mod dessus;
mod dossier;
mod enregistrer_sous;
mod export_de_la_simulation;
mod favoris;
mod fenetre;
mod filtres;
mod historique;
mod horloge;
mod icones;
mod mesures;
mod photo;
#[cfg(test)]
mod planche;
#[cfg(test)]
mod planche_barres;
mod ponts;
mod profil;
mod services_reseau;
mod sig;
mod simulation;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use coeur::dessus::cadre::DEMI_LONG;
use eframe::egui::{
    Align2, Area, Color32, Context, Event, Frame, Id, Key, Margin, Modifiers, Order, Popup,
    RawInput, Rect, RichText, Ui, Vec2, ViewportCommand, ViewportId,
};
use geo::geodesie::LonLat;
use interface::requeteur::RequeteurGeo;
use interface::tache::Tache;
use interface::theme;
use services::cache::{dossier_cache, emplacement_cache, limiter_taille, vider_dossier};
use services::panoramax::Photo;
use services::requeteur::PointPr;
use services::{Application, ClientWeb};

use boite::boite_infos::{Boite, Onglet, ReponseBoite};
use boite::onglet_application::CarteGraphique;
use boite::{fiche, onglet_application};
use carte::espace_carte::CarteAffichee;
use carte::fenetre_carte;
use carte::parcelle_visee::{ParcelleVisee, PhotoRegardee};
use carte::territoire::Territoire;
use carte::{ActionCarte, Carte, Fond};
use chrono::{Chrono, FinImage};
use dessus::export_dessus::ExportDessus;
use dessus::reglage_dessus::{CLE_REGLAGES_DESSUS, Reglages};
use dessus::rendu_dessus::RenduDessus;
use dessus::vue_dessus::{VueAffichee, VueDuDessus};
use dessus::{teinte, vue_dessus};
use dossier::passage::{self, Lancement, Reception};
use dossier::{DossierDeTravail, est_un_dossier};
use favoris::SessionFavoris;
use fenetre::affichage::Affichage;
use fenetre::cadence::Cadence;
use fenetre::saisie_de_texte::SaisieDeTexte;
use fenetre::vues::Vues;
use fenetre::{a_propos, accueil, partage, raccourcis};
use filtres::Filtres;
use mesures::export::ExportMesures;
use mesures::mesure_carte;
use mesures::mesure_carte::{Clic, Issue, Outil, OutilsCarte};
use mesures::mesure_hauteur::SessionHauteur;
use mesures::panneau_releve::{self, ChoixDeLaCouche};
use mesures::releve::OutilPhoto;
use mesures::seconde_photo::VuePartagee;
use photo::capture::Capture;
use photo::carte_dates::Legende;
use photo::lecteur::{Lecture, choisir_pas};
use photo::lieu_photo::LieuxPhoto;
use photo::mouvement::{Dosage, Mouvement};
use photo::recherches::{Recherches, Source};
use photo::reglage_image::{CLE_CONTRASTE, CLE_LUMINOSITE, ReglageImage};
use photo::rendu_photo::RenduPhoto;
use photo::telechargement::Telechargeur;
use photo::vignettes::Vignettes;
use photo::visionneuse::{ActionVisionneuse, Interrupteurs, Outils};
use photo::voisines::{
    Avance, FichesConnues, PHOTOS_DEVANT, PhotoPrete, Sens, Voisine, Voisines, chaine_devant,
    photos_a_preparer,
};
use photo::{Alentours, CHAMP_OUVERTURE_DEG, PhotoOuverte, Regard};
use photo::{grille_utilisable, visionneuse, voisines};
use ponts::Ponts;
use profil::{CLE_PROFIL, PhotoDuProfil, Preferences, ProfilEnTravers};
use services_reseau::VerificationServices;
use sig::confirmation_sig;
use sig::fiche_sig::{ActionFiches, ContexteFiches, SessionFichesSig};
use sig::objets_du_releve::ChampsDuReleve;
use sig::panneau_sig::ActionSig;
use sig::{ActionSensible, SessionSig};
use simulation::retrait_pixels::Sources;

/// Identité de Visura pour les services web : dossier du cache disque et agent HTTP.
const APPLICATION: Application = Application {
    dossier_cache: "visura",
    agent: concat!("Visura/", env!("CARGO_PKG_VERSION")),
};

const DUREE_MESSAGE_CACHE: Duration = Duration::from_secs(4);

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
    ponts: Ponts,
    photo: Option<PhotoOuverte>,
    /// Photo ouverte à la fin de la séance précédente, à rouvrir à la première image.
    a_rouvrir: Option<String>,
    /// Identifiant de la dernière photo ouverte, à rouvrir au prochain lancement ; vide si elle a été fermée.
    derniere_photo: String,
    /// Mesures de hauteur et leurs lectures.
    hauteur: SessionHauteur,
    /// Outil de mesure de la carte (longueur, surface) et tracé en cours ; les mesures faites sont dans `hauteur.mesures`.
    outils_carte: OutilsCarte,
    /// Mouvement de la vue (élan, rotation animée, zoom), gardé d'une photo à l'autre.
    mouvement: Mouvement,
    /// Vue coupée en deux pour viser le même pied depuis une seconde photo.
    vue_partagee: VuePartagee,
    /// Plein écran, place de la carte et de la photo, partage de la fenêtre.
    affichage: Affichage,
    /// Boîte d'informations, en bas de la colonne.
    boite: Boite,
    /// Instance Panoramax et filtres des photos, gardés d'une séance à l'autre (sauf la séquence).
    filtres: Filtres,
    /// Photos favorites, gardées d'une séance à l'autre, nommées d'après leur lieu.
    favoris: SessionFavoris,
    /// Luminosité et contraste de la photo : préférences gardées d'une séance à l'autre.
    reglage: ReglageImage,
    capture: Capture,
    /// Interrupteur « Suivre le cap » : chaque nouvelle photo s'ouvre face à son cap, au lieu de garder la direction absolue regardée.
    suivre_le_cap: bool,
    /// Numéro de la dernière photo ouverte : sépare les téléchargements d'une photo de ceux de la précédente.
    generation: u64,
    /// Instant de la dernière ouverture de photo : reconnaît un défilement.
    derniere_ouverture: Option<Instant>,
    /// Temps écoulé entre les deux dernières ouvertures.
    dernier_ecart: Option<Duration>,
    /// Plus grande dimension de texture de la carte graphique.
    limite_texture: u32,
    /// Vue du dessus de la photo : état et rendu (la texture est posée sur la carte).
    vue_dessus: VueDuDessus,
    rendu_dessus: RenduDessus,
    /// Profil en travers de la photo : fenêtre flottante et tracé sur la carte.
    profil: ProfilEnTravers,
    /// Photos demandées et non encore reçues.
    recherches: Recherches,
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
    /// Photos précédente et suivante, préparées à l'avance.
    voisines: Voisines,
    /// Marche dans la séquence : son sens, la lecture éventuelle et sa vitesse.
    lecture: Lecture,
    /// Vrai quand une saisie de texte, une modale ou un menu garde les touches de la fenêtre en cours de dessin, la
    /// principale ou celle de la carte (voir [`Visura::clavier_pris`] et [`Visura::clavier_bloque`]).
    clavier_photo_bloque: bool,
    saisie_de_texte: SaisieDeTexte,
    /// Fiches rendues par les recherches de séquence, pour ne pas les redemander au serveur.
    fiches_connues: FichesConnues,
    /// Dernier refus ou dernière erreur, affiché au-dessus de la photo.
    message: Option<String>,
    /// Écran d'accueil affiché tant que l'utilisateur n'a pas cliqué sur « J'ai compris ».
    accueil_ouvert: bool,
    a_propos: bool,
    raccourcis: bool,
    titre_fenetre: String,
    services: VerificationServices,
    /// Carte graphique qui dessine, montrée dans l'onglet « Application ».
    carte_graphique: CarteGraphique,
    /// Limite à 30 images par seconde.
    cadence: Cadence,
    vidage_cache: Option<Tache<Result<(), String>>>,
    /// Export de la vue du dessus en GeoTIFF.
    export_dessus: ExportDessus,
    /// Export des mesures en CSV ou en GeoJSON.
    export_mesures: ExportMesures,
    dossier: DossierDeTravail,
    message_cache: Option<(String, Instant)>,
    /// Chronomètre, présent seulement si `VISURA_CHRONO` est défini et non vide.
    chrono: Option<Chrono>,
    /// Dernière erreur asynchrone signalée par la carte graphique (validation, mémoire ou perte du périphérique).
    erreur_gpu: Arc<Mutex<Option<String>>>,
}

/// Dossiers du cache disque : données des services et tuiles de la carte.
fn dossiers_du_cache() -> impl Iterator<Item = std::path::PathBuf> {
    ["donnees", "tuiles"]
        .into_iter()
        .filter_map(|nom| emplacement_cache(APPLICATION, nom))
}

impl Visura {
    fn new(
        creation: &eframe::CreationContext<'_>,
        reception: Option<Reception>,
        premier_dossier: Option<std::path::PathBuf>,
    ) -> Self {
        let contexte = &creation.egui_ctx;
        theme::appliquer(contexte);
        egui_extras::install_image_loaders(contexte);
        let rendu = creation
            .wgpu_render_state
            .as_ref()
            .expect("eframe est compilé avec le rendu wgpu");
        let erreur_gpu: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        {
            let erreur_gpu = Arc::clone(&erreur_gpu);
            let ctx = contexte.clone();
            rendu.device.on_uncaptured_error(Arc::new(move |erreur| {
                eprintln!("Erreur carte graphique : {erreur}");
                if let Ok(mut message) = erreur_gpu.lock()
                    && message.is_none()
                {
                    *message = Some(format!(
                        "La carte graphique a signalé une erreur : {erreur}"
                    ));
                    ctx.request_repaint();
                }
            }));
        }
        {
            let erreur_gpu = Arc::clone(&erreur_gpu);
            let ctx = contexte.clone();
            rendu
                .device
                .set_device_lost_callback(move |raison, detail| {
                    eprintln!("Périphérique graphique perdu ({raison:?}) : {detail}");
                    if let Ok(mut message) = erreur_gpu.lock() {
                        *message = Some(
                            "La carte graphique a cessé de répondre. Enregistrez votre travail puis relancez Visura."
                                .to_owned(),
                        );
                        ctx.request_repaint();
                    }
                });
        }
        let limite_texture = rendu.device.limits().max_texture_dimension_2d;
        let adaptateur = rendu.adapter.get_info();
        let carte_graphique = onglet_application::decrire_la_carte(
            &adaptateur.name,
            adaptateur.backend,
            adaptateur.device_type,
        );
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
        let chrono = std::env::var_os("VISURA_CHRONO")
            .is_some_and(|v| !v.is_empty())
            .then(chrono_enregistre);
        let (mut client, _) = ClientWeb::avec_cache_defaut(APPLICATION);
        if let Some(journal) = chrono
            .as_ref()
            .and_then(Chrono::journal_des_telechargements)
        {
            client = client.observe_par(journal);
        }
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
        let derniere_photo = creation
            .storage
            .and_then(|stockage| stockage.get_string(CLE_DERNIERE_PHOTO))
            .unwrap_or_default();
        let mut filtres = creation
            .storage
            .and_then(|stockage| stockage.get_string(CLE_FILTRES))
            .map_or_else(Filtres::par_defaut, |texte| Filtres::lire(&texte));
        filtres.lancer_chargement_instances(contexte, &client);
        let mut boite = Boite::new(
            creation
                .storage
                .and_then(|s| s.get_string(CLE_ONGLET))
                .map_or(Onglet::Photo, |chaine| Onglet::depuis_chaine(&chaine)),
            creation
                .storage
                .and_then(|s| s.get_string(CLE_BOITE_REPLIEE))
                .is_some_and(|valeur| valeur == "1"),
        );
        boite.initialiser_filtres(&filtres);
        let territoire = Territoire::new(Arc::clone(&client), filtres.departement);
        let mut carte = Carte::new(
            contexte,
            Arc::clone(&client),
            filtres.api(),
            filtres.criteres.clone(),
            filtres.departement,
        );
        carte.limiter_au_territoire(territoire.filtre());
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
            territoire,
            telechargeur: Telechargeur::new(Arc::clone(&client), contexte.clone()),
            vignettes: Vignettes::new(Arc::clone(&client)),
            requeteur: RequeteurGeo::new(Arc::clone(&client), filtres.departement).avec_id_photo(),
            lieux: LieuxPhoto::new(Arc::clone(&client)),
            ponts: Ponts::new(Arc::clone(&client)),
            photo: None,
            a_rouvrir: Some(derniere_photo.clone()).filter(|id| !id.is_empty()),
            derniere_photo,
            hauteur: {
                let mut hauteur = SessionHauteur::reprendre(chemin_des_mesures());
                hauteur
                    .simulation
                    .reprendre_la_seance(chemin_de_la_simulation());
                hauteur.simulation.export.dossier = creation
                    .storage
                    .and_then(|s| s.get_string(CLE_DOSSIER_DES_IMAGES))
                    .filter(|dossier| !dossier.is_empty())
                    .map(Into::into);
                hauteur
            },
            outils_carte: OutilsCarte::default(),
            mouvement: Mouvement::default(),
            vue_partagee: VuePartagee::default(),
            affichage: Affichage::lire(creation.storage),
            boite,
            filtres,
            favoris: creation
                .storage
                .and_then(|stockage| stockage.get_string(CLE_FAVORIS))
                .map_or(SessionFavoris::default(), |texte| {
                    SessionFavoris::lire(&texte)
                }),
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
            derniere_ouverture: None,
            dernier_ecart: None,
            limite_texture,
            vue_dessus,
            rendu_dessus,
            profil: ProfilEnTravers::new(
                creation
                    .storage
                    .and_then(|s| s.get_string(CLE_PROFIL))
                    .map_or(Preferences::default(), |texte| Preferences::lire(&texte)),
            ),
            recherches: Recherches::default(),
            sig: {
                let mut sig = SessionSig::default();
                if let Some(texte) = creation
                    .storage
                    .and_then(|stockage| stockage.get_string(CLE_SIG))
                    && let Some(chemin) = chemin_couche_sig()
                {
                    sig.restaurer_depuis_session(&texte, &chemin);
                }
                if let Some(texte) = creation
                    .storage
                    .and_then(|stockage| stockage.get_string(CLE_CHAMPS_DU_RELEVE))
                {
                    sig.champs_du_releve = ChampsDuReleve::depuis_json(&texte);
                }
                sig
            },
            fiches_sig: SessionFichesSig::default(),
            derniere_zone_photo: None,
            voisines: Voisines::default(),
            lecture: Lecture::default(),
            clavier_photo_bloque: false,
            saisie_de_texte: SaisieDeTexte::default(),
            fiches_connues: FichesConnues::default(),
            message: None,
            accueil_ouvert: true,
            a_propos: false,
            raccourcis: false,
            titre_fenetre: "Visura".to_owned(),
            services,
            carte_graphique,
            cadence: Cadence::new(
                creation
                    .storage
                    .and_then(|stockage| stockage.get_string(CLE_CADENCE_LIMITEE))
                    .is_some_and(|valeur| valeur == "1"),
            ),
            vidage_cache: None,
            export_dessus: ExportDessus::default(),
            export_mesures: ExportMesures::default(),
            dossier: DossierDeTravail::new(reception, premier_dossier, contexte),
            message_cache: None,
            chrono,
            client,
            erreur_gpu,
        }
    }

    fn source(&self) -> Source {
        Source {
            client: Arc::clone(&self.client),
            api: self.filtres.api(),
            criteres: self.filtres.criteres.clone(),
        }
    }

    fn chercher_photo(&mut self, contexte: &Context, position: LonLat, rayon_m: f64) {
        let source = self.source();
        self.recherches
            .chercher_photo(contexte, source, position, rayon_m);
        self.noter_la_recherche();
    }

    /// Cherche la photo à ouvrir pour un point localisé par le requêteur.
    fn chercher_photo_au_point(&mut self, contexte: &Context, point: PointPr) {
        let source = self.source();
        self.recherches
            .chercher_photo_au_point(contexte, source, point);
        self.noter_la_recherche();
    }

    /// Une photo demandée par l'utilisateur arrête la lecture et efface le message affiché.
    fn noter_la_recherche(&mut self) {
        self.lecture.arreter();
        if let Some(chrono) = &mut self.chrono {
            chrono.demander_ouverture(PRECHARGEE_A_DEMANDER);
        }
        self.message = None;
    }

    /// Ouvre la photo `id`, tout de suite si elle a été préparée.
    fn ouvrir_par_id(&mut self, contexte: &Context, id: &str) {
        // Un nouvel appui pendant le chargement de cette même photo ne le relance pas.
        if self
            .recherches
            .ouverture
            .as_ref()
            .is_some_and(|(en_cours, _)| en_cours == id)
        {
            return;
        }
        self.recherches.photo = None;
        self.recherches.ouverture = None;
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
                self.recherches.ouverture = Some((id.to_owned(), chargement))
            }
            None => {
                let connue = self.fiches_connues.trouver(id);
                let api = self.filtres.api();
                let chargement = voisines::charger(contexte, &self.client, &api, id, connue);
                self.recherches.ouverture = Some((id.to_owned(), chargement));
            }
        }
    }

    /// Dit que la séquence s'arrête là : sans message, une flèche sans effet passe pour un blocage.
    fn annoncer_le_bout(&mut self, sens: Sens) {
        self.message = Some(format!("{}.", sens.bout_de_sequence()));
    }

    /// Ouverture demandée par l'utilisateur. `cap_demande` : cap de vision demandé par un favori (degrés) ; sa photo
    /// s'ouvrira tournée vers lui.
    fn aller_a(&mut self, contexte: &Context, id: &str, cap_demande: Option<f64>) {
        self.recherches.cap_demande = cap_demande.map(|cap| (id.to_owned(), cap));
        let affichee = self.photo.as_ref().map(|photo| &photo.fiche);
        self.lecture.suivre_la_demande(affichee, id, Instant::now());
        self.ouvrir_par_id(contexte, id);
    }

    /// Photos devant `courante` où un défilement peut sauter : au plus [`PHOTOS_DEVANT`].
    fn photos_devant(&mut self, courante: &Photo, sens: Sens) -> Vec<String> {
        let (devant, _) = chaine_devant(courante, sens, PHOTOS_DEVANT, &mut |id| {
            self.voisines
                .fiche(id)
                .cloned()
                .or_else(|| self.fiches_connues.trouver(id))
        });
        devant
    }

    /// Touche tenue : ouvre la première photo déjà prête devant. S'il n'y en a pas, la répétition suivante réessaie.
    fn defiler(&mut self, contexte: &Context, sens: Sens) {
        let Some(courante) = self.photo.as_ref().map(|photo| photo.fiche.clone()) else {
            return;
        };
        let devant = self.photos_devant(&courante, sens);
        let (Some(voisine), Some(rang)) = (devant.first(), self.voisines.rang_a_defiler(&devant))
        else {
            return;
        };
        self.recherches.cap_demande = None;
        // Même sautée, c'est la voisine immédiate qui donne le sens : une photo plus lointaine arrêterait la lecture.
        self.lecture
            .suivre_la_demande(Some(&courante), voisine, Instant::now());
        self.ouvrir_par_id(contexte, &devant[rang]);
    }

    /// Fait avancer la lecture : quand l'intervalle est écoulé, ouvre la plus lointaine des photos devant (trois au plus,
    /// autant que d'intervalles dus) qui est déjà prête, par le même chemin que la flèche (`ouvrir_par_id`) ; le sens
    /// est déjà celui du lecteur, donc rien à noter. Aucun pas pendant une ouverture ni tant que l'image SD manque.
    /// Arrête la lecture en fin de séquence, et le dit.
    fn avancer_lecteur(&mut self, contexte: &Context) {
        let Some(lecteur) = self.lecture.lecteur() else {
            return;
        };
        let Some(photo) = &self.photo else {
            self.lecture.arreter();
            return;
        };
        if self.recherches.photo_attendue() || photo.en_chargement() {
            return;
        }
        let courante = photo.fiche.clone();
        let devant = self.photos_devant(&courante, lecteur.sens);
        if devant.is_empty() {
            self.lecture.finir();
            self.annoncer_le_bout(lecteur.sens);
            // La lecture finie, la haute définition suspendue peut être demandée : à l'image suivante.
            contexte.request_repaint();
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
            self.lecture.marquer_pas(maintenant);
            self.ouvrir_par_id(contexte, &devant[rang]);
            // Le pas a lieu après le dessin : sans nouvelle image demandée, la photo ouverte n'est montrée qu'au
            // prochain événement (souris, tuile reçue), parfois des secondes plus tard.
            contexte.request_repaint();
        } else if let Some(delai) = lecteur.prochain_reveil(maintenant) {
            contexte.request_repaint_after(delai);
        }
    }

    /// Ce qu'il faut préparer devant la photo : davantage en lecture rapide ou touche tenue. Pas en marche arrière quand
    /// les fiches précédentes ne peuvent pas être demandées par paquets.
    fn avance(&self) -> Avance {
        let defilement = self.lecture.sans_hd()
            || photo::defilement_en_cours(
                self.derniere_ouverture,
                self.dernier_ecart,
                Instant::now(),
            );
        let paquets = self.lecture.sens() == Sens::Avant
            || self
                .photo
                .as_ref()
                .is_some_and(|photo| self.filtres.api().rend_les_precedentes(&photo.fiche));
        if defilement && paquets {
            Avance::DEFILEMENT
        } else {
            Avance::NORMALE
        }
    }

    /// Prépare les photos voisines, et celles à plusieurs pas dans le sens de la marche, une fois la photo courante affichée.
    fn preparer_voisines(&mut self, contexte: &Context) {
        // Pendant une ouverture, la photo affichée va être remplacée : préparer ses voisines relancerait celle qu'on ouvre.
        if self.recherches.ouverture.is_some() {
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
        let a_preparer = photos_a_preparer(&courante, self.lecture.sens(), self.avance(), |id| {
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
        if a_preparer.fiche_manquante.is_some() && self.recherches.paquet_a_demander(&courante) {
            let source = self.source();
            self.recherches
                .demander_paquet(contexte, source, self.lecture.sens(), courante);
        }
    }

    /// Garde les fiches du paquet arrivé.
    fn relever_paquet(&mut self) {
        if let Some(fiches) = self.recherches.relever_paquet() {
            self.fiches_connues.retenir(fiches);
        }
    }

    /// Cherche une fois les photos proches de la photo ouverte, quand elle est affichée depuis un moment.
    fn chercher_alentours(&mut self, contexte: &Context) {
        if let Some(photo) = &self.photo
            && self.recherches.alentours_a_chercher(contexte, photo)
        {
            let source = self.source();
            self.recherches.chercher_alentours(contexte, source, photo);
        }
    }

    /// Garde les photos alentour trouvées, si la photo ouverte est toujours celle pour laquelle on les cherchait ; si
    /// les deux recherches ont échoué, elles sont vides et la navigation se limite à la photo précédente et à la
    /// suivante.
    fn relever_alentours(&mut self) {
        let Some(trouves) = self.recherches.relever_alentours() else {
            return;
        };
        self.fiches_connues.retenir(trouves.fiches);
        if let Some(photo) = &mut self.photo
            && photo.generation() == trouves.generation
        {
            photo.alentours = trouves.alentours;
        }
    }

    /// Relève les résultats des recherches de photo.
    fn relever_photos(&mut self) {
        if let Some(tache) = &mut self.recherches.photo
            && let Some(resultat) = tache.relever_l_issue()
        {
            self.recherches.photo = None;
            let face_au_cap = std::mem::take(&mut self.recherches.point_pr);
            match resultat {
                Ok(Some(fiche)) => {
                    let mut vue_sig = None;
                    if let Some((idx_opt, cible)) = self.recherches.cible_sig.take() {
                        if let Some(idx) = idx_opt
                            && let Some(c) = self.sig.couche()
                            && let Some(obj) = c.couche.objets.get(idx)
                        {
                            let dirs = sig::directions_dans_la_photo(
                                c,
                                obj,
                                &fiche,
                                &self.hauteur.preparations,
                            );
                            let rapport = self
                                .derniere_zone_photo
                                .map_or(1.5, |z| f64::from(z.width() / z.height().max(1.0)));
                            vue_sig = coeur::sig::projection::cadrer_directions(&dirs, rapport);
                        }
                        if vue_sig.is_none() {
                            let cap = coeur::vue::azimut(fiche.position, cible).to_degrees();
                            self.recherches.cap_demande = Some((fiche.id.clone(), cap));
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
        if let Some((_, tache)) = &mut self.recherches.ouverture
            && let Some(resultat) = tache.relever_l_issue()
        {
            self.recherches.ouverture = None;
            match resultat {
                Ok(photo) => self.ouvrir_photo(photo),
                Err(erreur) => {
                    self.lecture.arreter();
                    self.message = Some(erreur);
                }
            }
        }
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
            self.lecture.arreter();
            self.message = Some(self.territoire.message_hors_territoire("Cette photo"));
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
        let cap_demande = self.recherches.cap_demande.take();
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
        self.carte.suivre_la_photo(fiche.position);
        self.garder_photo_quittee();
        let maintenant = Instant::now();
        let ecart = self
            .derniere_ouverture
            .replace(maintenant)
            .map(|derniere| maintenant.saturating_duration_since(derniere));
        self.dernier_ecart = ecart;
        let photo = PhotoOuverte::ouvrir(fiche, self.generation, self.limite_texture, regard)
            .avec_rapport_de(self.photo.as_ref())
            .avec_sd(sd)
            .avec_hd_a_partir_de(maintenant + photo::attente_hd(ecart));
        if let Some(ancien_lacet) = ancien_lacet {
            self.mouvement
                .changer_de_photo(photo.vue.lacet - ancien_lacet);
        }
        self.derniere_photo.clone_from(&photo.fiche.id);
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
            && let Some(resultat) = tache.relever_l_issue()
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
            voie: self.lieux.voie(&photo.fiche.id),
            position: Some(photo.fiche.position),
            cap: photo.fiche.cap_de_mesure(),
            date: photo.fiche.date.as_deref(),
            url_image: Some(photo.fiche.url_sd.as_str()),
            equirectangulaire: photo.fiche.projection
                == services::panoramax::Projection::Equirectangulaire,
        });
        let mesures = &mut self.hauteur.mesures;
        let vue_dessus = &mut self.vue_dessus;
        let rendu_dessus = &mut self.rendu_dessus;
        // Sinon la carte graphique montre encore la photo précédente : l'export prend alors l'image du serveur
        let photo_a_l_ecran = self.photo.as_ref().is_some_and(visionneuse::affichable);
        let mut rendre_vignette = || {
            if !photo_a_l_ecran {
                return None;
            }
            let wgpu = cadre.wgpu_render_state()?;
            let mut renderer = wgpu.renderer.write();
            let rendu_photo = renderer.callback_resources.get_mut::<RenduPhoto>()?;
            let masque = (!rendu_photo.masque_defini())
                .then(|| vue_dessus.masque_pour_export((&wgpu.device, &wgpu.queue), rendu_dessus))
                .flatten();
            rendu_photo.rendre_vignette_pdf(
                &wgpu.device,
                &wgpu.queue,
                [
                    profil::export::LARGEUR_VIGNETTE_PX,
                    profil::export::HAUTEUR_VIGNETTE_PX,
                ],
                masque,
            )
        };
        if profil::afficher(
            contexte,
            Some(cadre),
            &self.client,
            &mut self.profil,
            photo,
            mesures,
            &mut rendre_vignette,
        ) {
            self.basculer_le_profil();
        }
    }

    /// À chaque image : fait avancer la vue du dessus (préparation, terrain, pose), demande au téléchargeur les tuiles du
    /// sol, puis la rend si quelque chose a changé.
    fn avancer_la_vue_du_dessus(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let calage_demande =
            self.hauteur.mesures.largeur_active() || self.hauteur.simulation.active();
        self.vue_dessus.demander_le_calage(calage_demande);
        self.vue_dessus.avancer(
            contexte,
            &self.client,
            self.photo.as_mut(),
            &mut self.hauteur.preparations,
            &mut self.voisines,
            self.limite_texture,
        );
        self.rendu_dessus
            .liberer_sauf(&self.vue_dessus.cotes_des_voisines());
        self.masquer_le_vehicule_de_la_photo(contexte, cadre);
        self.suivre_la_photo_pour_la_largeur();
        if let Some(photo) = &mut self.photo {
            self.hauteur
                .simulation
                .suivre_le_cadrage(&photo.fiche.id, &mut photo.vue);
        }
        self.hauteur.simulation.avancer(
            contexte,
            &self.client,
            self.photo.as_ref().map(|photo| &photo.fiche),
            self.vue_dessus.photo_calee(),
        );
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
        photo.demander_les_places(self.hauteur.simulation.places_copiees(&photo.fiche.id));
        let (Some(wgpu), Some((table, images_hd))) =
            (cadre.wgpu_render_state(), photo.panorama_pret())
        else {
            return;
        };
        let maintenant = Instant::now();
        let sol_complet = photo.sol_complet();
        if !self
            .vue_dessus
            .doit_rendre(contexte, images_hd, sol_complet, maintenant)
        {
            return;
        }
        let Some(entrees) = self.vue_dessus.entrees(&table) else {
            return;
        };
        let px = [entrees.cadre.largeur_px, entrees.cadre.hauteur_px];
        let mut renderer = wgpu.renderer.write();
        let Some(rendu_photo) = renderer.callback_resources.get_mut::<RenduPhoto>() else {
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

    /// Donne à la visionneuse de quoi masquer le véhicule ([`VueDuDessus::masque_de_cette_image`]). Bouton éteint ou photo
    /// changée : elle rend les panoramas qu'elle gardait.
    fn masquer_le_vehicule_de_la_photo(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let Some(wgpu) = cadre.wgpu_render_state() else {
            return;
        };
        let droite = self.hauteur.mesures.droite_affichee();
        let masque = self.vue_dessus.masque_de_cette_image(
            contexte,
            (&wgpu.device, &wgpu.queue),
            &mut self.rendu_dessus,
            droite.as_ref(),
        );
        let mut renderer = wgpu.renderer.write();
        if let Some(rendu_photo) = renderer.callback_resources.get_mut::<RenduPhoto>() {
            rendu_photo.definir_le_masque(&wgpu.device, &wgpu.queue, masque);
        }
    }

    /// Après l'interface : retient le geste fini de la simulation et ouvre la photo d'une autre vue demandée.
    fn suivre_les_gestes_de_la_simulation(&mut self, contexte: &Context) {
        let (tenue, clic) = contexte.input(|i| {
            let souris = &i.pointer;
            (
                souris.any_down(),
                souris.any_pressed() || souris.any_released(),
            )
        });
        let simulation = &mut self.hauteur.simulation;
        simulation.valider_les_saisies_quittees(contexte);
        simulation.noter_le_geste(tenue, clic, Instant::now());
        if let Some(id) = simulation.prendre_la_vue_demandee() {
            self.aller_a(contexte, &id, None);
            contexte.request_repaint();
        }
    }

    /// Fait avancer les rebouchages de la photo montrée : leurs pixels viennent de ses images, HD si elle en a.
    fn reboucher_la_photo(&mut self, contexte: &Context) {
        let Some(photo) = self
            .photo
            .as_ref()
            .filter(|photo| photo.panorama_pret().is_some())
        else {
            self.hauteur.simulation.quitter_les_rebouchages();
            return;
        };
        let sources = photo.sd_gardee().map(|sd| Sources {
            sd,
            grille: grille_utilisable(&photo.fiche, self.limite_texture)
                .and(photo.fiche.grille.clone()),
            lire: self.telechargeur.lecteur(),
        });
        let libre = !contexte.input(|i| i.pointer.any_down());
        if self.hauteur.simulation.avancer_les_rebouchages(
            contexte,
            &photo.fiche.id,
            sources.as_ref(),
            libre,
        ) {
            contexte.request_repaint();
        }
    }

    /// Donne à la visionneuse la simulation de la photo qu'elle montre, ou rien. Après l'interface : un geste ou
    /// un réglage de cette image est pris en compte, et une photo changée ne garde pas la simulation de la précédente.
    fn peindre_la_simulation(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let Some(wgpu) = cadre.wgpu_render_state() else {
            return;
        };
        let simulation = self
            .photo
            .as_ref()
            .filter(|photo| photo.panorama_pret().is_some())
            .and_then(|photo| {
                let sd = photo.sd_gardee();
                self.hauteur
                    .simulation
                    .simulation_a_poser(&photo.fiche.id, sd.as_ref())
            });
        let mut renderer = wgpu.renderer.write();
        if let Some(rendu_photo) = renderer.callback_resources.get_mut::<RenduPhoto>() {
            // Les tracés et le panneau suivent ce qui vient d'être calculé
            if rendu_photo.definir_la_simulation(&wgpu.device, &wgpu.queue, simulation) {
                contexte.request_repaint();
            }
        }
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
        let nom = self.lieux.nom_de_fichier(&vue.photo);
        match self.rendu_dessus.copier_l_image(&wgpu.device, &wgpu.queue) {
            Ok(copie) => {
                self.export_dessus
                    .lancer(contexte, copie, &vue, date.as_deref(), nom);
            }
            Err(erreur) => self.export_dessus.echouer(&erreur),
        }
    }

    /// Échap abandonne le tracé de la mesure de la carte, ou éteint l'outil s'il n'y a pas de tracé. La touche est
    /// consommée : elle ne quitte alors pas le plein écran ni ne ferme un panneau. Ni quand le plein écran masque la carte,
    /// ni quand la touche revient à une saisie de texte, à un menu ou à une fenêtre ouverte. `contexte` : celui de la fenêtre dont on lit les touches.
    fn abandonner_la_mesure_de_la_carte_si_echap(&mut self, contexte: &Context) {
        if self.affichage.carte_masquee()
            || self.outils_carte.outil().is_none()
            || self.clavier_photo_bloque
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
        let en_lecture = self.lecture.en_cours();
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

    fn contenu_de_la_boite(&mut self, ui: &mut Ui) -> ReponseBoite {
        let lieu = self
            .photo
            .as_ref()
            .and_then(|photo| self.lieux.etiquette(&photo.fiche.id));
        let pont = self
            .photo
            .as_ref()
            .and_then(|photo| self.ponts.sous(&photo.fiche.id));
        let etat_favoris = self.favoris.etat();
        let etat_du_dossier = self
            .dossier
            .etat(self.rien_a_enregistrer(), self.fiches_sig.est_occupee());
        self.boite.afficher(
            ui,
            crate::boite::boite_infos::ContexteBoite {
                hauteur: &mut self.hauteur,
                export_mesures: &self.export_mesures,
                photo: self.photo.as_ref(),
                legende: Legende { lieu, pont },
                dessus: &mut self.vue_dessus,
                limite_texture: self.limite_texture,
                export_dessus: &mut self.export_dessus,
                favoris: &mut self.favoris.liste,
                ajout_en_cours: etat_favoris.0,
                fichier_en_cours: etat_favoris.1,
                services: &self.services,
                vidage_cache_en_cours: self.vidage_cache.is_some(),
                carte_graphique: &self.carte_graphique,
                cadence_limitee: self.cadence.limitee,
                dossier: etat_du_dossier,
                filtres: &mut self.filtres,
                sig: &mut self.sig,
                fiche_en_cours: self.fiches_sig.est_occupee(),
                fiche_info: self
                    .fiches_sig
                    .message()
                    .map(|message| (message, self.fiches_sig.dossier())),
            },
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
        if !self.clavier_bloque(contexte)
            && !contexte.text_edit_focused()
            && self.hauteur.outil().is_none()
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
        self.recherches.abandonner();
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
        self.derniere_photo.clear();
        self.lecture.arreter();
        self.message = Some(format!("Photo fermée : {raison}."));
    }

    /// Reporte le département choisi sur le territoire, la carte et le requêteur.
    fn changer_de_departement(&mut self, contexte: &Context) {
        let departement = self.filtres.departement;
        self.message = None;
        self.boite.synchroniser_sequence("");
        self.territoire.changer_departement(departement);
        self.carte.changer_departement(contexte, departement);
        self.carte.limiter_au_territoire(self.territoire.filtre());
        self.requeteur.changer_departement(departement);
        // Le producteur a pu changer avec le département.
        self.appliquer_filtres(false);
        self.fermer_la_photo_hors_territoire();
    }

    /// Relève le contour du département ; à son arrivée, il remplace l'emprise qui en tenait lieu.
    fn avancer_le_territoire(&mut self, contexte: &Context) {
        if self.territoire.avancer(contexte) {
            self.carte.limiter_au_territoire(self.territoire.filtre());
            self.fermer_la_photo_hors_territoire();
        }
    }

    fn fermer_la_photo_hors_territoire(&mut self) {
        let Some(photo) = &self.photo else {
            return;
        };
        if self.territoire.contient(photo.fiche.position) {
            return;
        }
        self.photo = None;
        self.derniere_photo.clear();
        self.lecture.arreter();
        self.message = Some(format!(
            "Photo fermée : hors du département choisi ({}).",
            self.filtres.departement.nom
        ));
    }

    /// Vrai si les touches de la photo et de l'objet SIG sont sans effet dans la fenêtre de `contexte`.
    fn clavier_bloque(&self, contexte: &Context) -> bool {
        self.clavier_photo_bloque
            || contexte.text_edit_focused()
            || visionneuse::panneau_retient_le_clavier(
                contexte,
                self.photo.is_some(),
                &self.reglage,
                &self.capture,
            )
    }

    /// `contexte` : celui de la fenêtre où ces touches sont lues.
    fn interrupteurs(&self, contexte: &Context) -> Interrupteurs {
        Interrupteurs {
            plein_ecran: self.affichage.plein_ecran(),
            suivre_le_cap: self.suivre_le_cap,
            vue_du_dessus: self.vue_dessus.allumee,
            masque_allume: self.vue_dessus.masque_dans_la_photo,
            masque_possible: self.vue_dessus.masquable(),
            vehicule_masque: self
                .photo
                .as_ref()
                .is_some_and(|photo| self.vue_dessus.masque_pret_pour(&photo.fiche.id)),
            profil: self.profil.ouvert(),
            lecteur: self.lecture.lecteur(),
            vitesse_lecture: self.lecture.vitesse(),
            sens_espace: self.lecture.sens_espace(),
            reduite: self.affichage.vues_echangees(),
            rotation_de_la_carte: 0.0,
            saisie_texte: self.clavier_bloque(contexte),
            vue_partagee: self.vue_partagee.ouverte(),
            clavier_a_droite: false,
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
            ..self.interrupteurs(ui.ctx())
        };
        if let Some(message) = &self.message {
            Frame::NONE
                .inner_margin(Margin::symmetric(fiche::MARGE_CONTENU, 6))
                .show(ui, |ui| theme::alerte(ui, theme::COULEUR_DANGER, message));
        }
        if self.vue_partagee.ouverte() && self.photo.is_some() {
            return self.afficher_les_deux_photos(ui, interrupteurs);
        }
        self.photo_ou_consigne(ui, interrupteurs)
    }

    /// Visionneuse de la photo ouverte, ou la consigne pour en ouvrir une.
    fn photo_ou_consigne(
        &mut self,
        ui: &mut Ui,
        interrupteurs: Interrupteurs,
    ) -> Option<ActionVisionneuse> {
        let site = self.photo.as_ref().and_then(|p| p.fiche.site.as_deref());
        let instance = site.map(|site| self.filtres.nom_du_site(site));
        match &mut self.photo {
            Some(photo) => visionneuse::afficher(
                ui,
                photo,
                Outils {
                    telechargeur: &self.telechargeur,
                    vignettes: &mut self.vignettes,
                    legende: Legende {
                        lieu: self.lieux.etiquette(&photo.fiche.id),
                        pont: self.ponts.sous(&photo.fiche.id),
                    },
                    instance: instance.as_deref(),
                    reglage: &mut self.reglage,
                    nom_du_lieu: self.lieux.nom_de_fichier(&photo.fiche.id),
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
                    historique::raccourcis(ui, &mut self.hauteur, &mut self.sig);
                }
                self.zone_sans_photo(ui, interrupteurs.reduite);
                None
            }
        }
    }
}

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

/// Clé de la limite à 30 images par seconde (« 1 » ou « 0 ») ; désactivée au premier lancement.
const CLE_CADENCE_LIMITEE: &str = "cadence_limitee";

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

/// Champs d'une couche de relevé neuve (JSON) dans le stockage de l'application.
const CLE_CHAMPS_DU_RELEVE: &str = "champs_du_releve";

/// Clé de stockage du dossier choisi pour les images de la simulation ; vide : le dossier des captures.
const CLE_DOSSIER_DES_IMAGES: &str = "dossier_des_images";

/// Fichier JSON où les mesures sont conservées entre séances (dans le dossier de données d'eframe).
fn chemin_des_mesures() -> Option<std::path::PathBuf> {
    eframe::storage_dir("Visura").map(|dossier| dossier.join("mesures.json"))
}

/// Fichier de la simulation en cours, à côté de celui des mesures.
fn chemin_de_la_simulation() -> Option<std::path::PathBuf> {
    chemin_des_mesures().map(|chemin| chemin.with_file_name("simulation.json"))
}

/// Fichier GeoJSON où la couche SIG en cours est conservée entre séances (dans le même dossier).
fn chemin_couche_sig() -> Option<std::path::PathBuf> {
    eframe::storage_dir("Visura").map(|dossier| dossier.join("couche-sig.geojson"))
}

/// Taille au plus de chacun des deux dossiers du cache, ramenée à chaque démarrage.
const TAILLE_MAX_CACHE: u64 = 2 * 1024 * 1024 * 1024;
/// Valeur de la colonne `prechargee` du chronomètre quand la photo n'était pas dans les voisines préparées.
const PRECHARGEE_A_DEMANDER: u8 = 2;

impl Visura {
    /// Retire le focus à l'appui sur Entrée : sinon elle actionnerait le bouton qui l'a, dont celui de la lecture. Un champ
    /// de texte traite la touche lui-même (retour à la ligne s'il en a plusieurs).
    fn liberer_la_touche_entree(&self, contexte: &Context) {
        if !self.clavier_bloque(contexte)
            && self.photo.is_some()
            && contexte.memory(|m| m.focused().is_some())
            && !contexte.text_edit_focused()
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
        self.favoris.relever_l_ajout();
        if let Some(message) = self.favoris.relever_le_fichier() {
            self.boite.noter_le_message_de_favoris(message);
        }
        self.relever_alentours();
        self.relever_paquet();
        self.services.relever();
        self.relever_vidage_cache(contexte);
        self.export_dessus.relever();
        self.export_mesures.relever();
        self.relever_le_dossier(contexte);
        self.montrer_l_echec_du_dossier(contexte);
        self.sig.relever();
        if let Some(emprise) = self.sig.prendre_emprise_a_cadrer() {
            self.carte.cadrer_emprise(emprise);
        }
    }

    /// Ouvre le dossier de travail déposé sur la fenêtre ; d'autres fichiers sont importés dans la couche SIG.
    fn importer_les_fichiers_deposes(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.dossier.choix_ouvert() {
            return;
        }
        let dossiers: Vec<_> = contexte.input(|i| {
            let chemins = i.raw.dropped_files.iter().map(|f| f.path());
            chemins
                .filter(|chemin| est_un_dossier(chemin))
                .map(|chemin| chemin.to_path_buf())
                .collect()
        });
        for chemin in dossiers {
            self.dossier.ajouter(chemin);
        }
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
        if !fichiers_deposes.is_empty() && !self.sig.en_cours_fichier() {
            self.demander_action_sensible(
                contexte,
                cadre,
                ActionSensible::ImporterChemins(fichiers_deposes),
            );
            self.boite.ouvrir(Onglet::Sig);
        }
    }

    /// Demande l'altitude du sol sous la photo, sous ses voisines connues et aux objets SIG proches de la photo.
    fn lire_les_altitudes_du_sig(&mut self, contexte: &Context) {
        if self.sig.couche().is_none() {
            return;
        }
        if let Some(photo) = self.photo.as_ref() {
            let mut cameras = vec![photo.fiche.position];
            cameras.extend(self.hauteur.releve.positions_des_photos());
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
                .or_else(|| self.ponts.sur_un_pont(&photo.fiche.id));
            if self
                .hauteur
                .preparations
                .poser_sur_un_pont_automatique(&photo.fiche.id, pont)
            {
                self.hauteur.marquer_a_recalculer();
            }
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
        if reponse.ajouter_favori
            && let Some(photo) = &self.photo
        {
            self.favoris.ajouter(contexte, &self.client, photo);
        }
        if reponse.exporter_favoris {
            self.favoris.exporter(contexte, cadre);
        }
        if reponse.importer_favoris {
            self.favoris.importer(contexte, cadre);
        }
        if let Some(format) = reponse.exporter_mesures {
            self.export_mesures
                .lancer(contexte, cadre, &self.hauteur.mesures, format);
        }
        if reponse.enregistrer_dossier {
            self.enregistrer_le_dossier(contexte, cadre);
        }
        if reponse.ouvrir_dossier {
            self.ouvrir_un_dossier(contexte, cadre);
        }
        #[cfg(windows)]
        if let Some(associer) = reponse.associer_les_dossiers {
            self.associer_les_dossiers(associer);
        }
        if reponse.verifier_services {
            self.services.lancer(contexte, &self.client);
        }
        if reponse.vider_cache {
            self.lancer_vidage_cache(contexte);
        }
        if reponse.basculer_dessus {
            self.basculer_la_vue_du_dessus();
        }
        if reponse.basculer_cadence {
            self.cadence.limitee = !self.cadence.limitee;
        }
        if reponse.ouvrir_a_propos {
            self.a_propos = true;
        }
        if reponse.ouvrir_raccourcis {
            self.ouvrir_les_raccourcis(contexte);
        }
        if reponse.departement_modifie {
            self.changer_de_departement(contexte);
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
                    self.recherches.cible_sig = Some((Some(index), pos));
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
                // Hors du département, aucune recherche : rien ne serait ouvert.
                if self.territoire.contient(position) {
                    self.chercher_photo(contexte, position, rayon_m);
                } else {
                    self.message = Some(self.territoire.message_hors_territoire("Ce point"));
                }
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
            ActionVisionneuse::ChangerDeSequence(id) => {
                // La marche continue : contrairement à une photo choisie ailleurs, le sens de la barre d'espace est gardé.
                self.recherches.cap_demande = None;
                self.ouvrir_par_id(contexte, &id);
            }
            ActionVisionneuse::Defiler(sens) => self.defiler(contexte, sens),
            ActionVisionneuse::BoutDeSequence(sens) => self.annoncer_le_bout(sens),
            ActionVisionneuse::Lecteur(commande) => {
                let affichee = self.photo.as_ref().map(|photo| &photo.fiche);
                self.lecture.commander(commande, affichee, Instant::now());
                contexte.request_repaint();
            }
            ActionVisionneuse::PleinEcran => {
                self.affichage.basculer_le_plein_ecran(contexte);
            }
            ActionVisionneuse::SuivreLeCap => self.suivre_le_cap = !self.suivre_le_cap,
            ActionVisionneuse::Profil => self.basculer_le_profil(),
            ActionVisionneuse::VueDuDessus => self.basculer_la_vue_du_dessus(),
            ActionVisionneuse::VehiculeMasque => {
                self.vue_dessus.masque_dans_la_photo = !self.vue_dessus.masque_dans_la_photo;
            }
        }
    }

    /// Fenêtres qui informent ou posent une question. Toutes passent par ici : aucune ne s'ouvre avant que l'écran
    /// d'accueil soit fermé, leur demande attend.
    fn afficher_les_fenetres_de_message(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.accueil_ouvert {
            return;
        }
        if let Some(action) = confirmation_sig::afficher(contexte, &mut self.sig) {
            self.executer_action_sensible(contexte, cadre, action);
        }
        self.demander_la_couche_du_releve(contexte, cadre);
        self.proposer_le_dossier(contexte);
        simulation::catalogue::fenetre(contexte, &mut self.hauteur.simulation);
        if !self.raccourcis_dans_la_carte() {
            raccourcis::fenetre(contexte, &mut self.raccourcis);
        }
        a_propos::fenetre(contexte, &mut self.a_propos);
        self.afficher_l_erreur_gpu(contexte);
    }

    /// Affiche l'erreur asynchrone signalée par la carte graphique (validation, mémoire ou perte du périphérique).
    fn afficher_l_erreur_gpu(&mut self, contexte: &Context) {
        let message_gpu = self
            .erreur_gpu
            .lock()
            .ok()
            .and_then(|message| message.clone());
        let Some(message) = message_gpu else {
            return;
        };
        let mut fermer = false;
        eframe::egui::Window::new("Erreur de la carte graphique")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(contexte, |ui| {
                ui.label(message);
                ui.add_space(6.0);
                if ui.button("Fermer").clicked() {
                    fermer = true;
                }
            });
        if fermer && let Ok(mut garde) = self.erreur_gpu.lock() {
            *garde = None;
        }
    }

    /// Au premier objet relevé : va-t-il dans la couche chargée ou dans une nouvelle ?
    fn demander_la_couche_du_releve(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        let Some(choix) = panneau_releve::demander_la_couche(contexte, &self.hauteur, &self.sig)
        else {
            return;
        };
        match choix {
            ChoixDeLaCouche::Ajouter => self.sig.recevoir_le_releve(),
            // Sans couche, le relevé crée la sienne.
            ChoixDeLaCouche::Creer => self.sig.retirer(),
            ChoixDeLaCouche::Enregistrer => self.sig.lancer_enregistrement(contexte, cadre),
            ChoixDeLaCouche::Renoncer => self.hauteur.renoncer_a_placer(),
        }
        contexte.request_repaint();
    }

    /// Fait avancer les fiches PDF des objets SIG.
    fn avancer_les_fiches(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.accueil_ouvert {
            return;
        }
        if self.fiches_sig.est_occupee() {
            // La lecture changerait la photo pendant la capture des fiches.
            self.lecture.arreter();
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
            disposition: self.affichage.disposition,
            photo: self.photo.as_mut(),
            preparations: &self.hauteur.preparations,
            zone_photo: self.derniere_zone_photo,
        });
        if let Some(ActionFiches::OuvrirPhoto(fiche)) = action_fiches {
            // Une ouverture demandée avant la fiche remplacerait la photo à capturer.
            self.recherches.photo = None;
            self.recherches.ouverture = None;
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

    /// Une fenêtre de la principale attend une réponse : la carte détachée l'attend aussi.
    pub(crate) fn reponse_attendue(&self) -> bool {
        self.accueil_ouvert
            || self.a_propos
            || self.sig.a_confirmer().is_some()
            || self.dossier.choix_ouvert()
            || self.hauteur.attend_le_choix_de_la_couche(&self.sig)
            || self.hauteur.simulation.catalogue_ouvert()
    }

    fn modale_bloquante_ouverte(&self) -> bool {
        self.reponse_attendue() || self.fiches_sig.est_occupee()
    }

    /// Les touches de la fenêtre de `contexte` vont à un champ (`saisie_texte`), à une modale ou à un menu.
    pub(crate) fn clavier_pris(&self, contexte: &Context, saisie_texte: bool) -> bool {
        saisie_texte
            || self.raccourcis
            || self.modale_bloquante_ouverte()
            || Popup::is_any_open(contexte)
    }

    /// Ouvre l'aide-mémoire dans la fenêtre de `contexte`.
    fn ouvrir_les_raccourcis(&mut self, contexte: &Context) {
        self.raccourcis = true;
        self.affichage.fenetre_carte.raccourcis_ici = contexte.viewport_id() != ViewportId::ROOT;
    }

    /// L'aide-mémoire est ouvert dans la fenêtre de la carte ; il revient dans la principale si elle se ferme.
    pub(crate) fn raccourcis_dans_la_carte(&self) -> bool {
        self.raccourcis
            && self.affichage.carte_detachee()
            && self.affichage.fenetre_carte.raccourcis_ici
    }

    fn mettre_a_jour_le_titre(&mut self, contexte: &Context) {
        let nouveau = titre_de_la_fenetre(self.dossier.nom_courant().as_deref());
        if nouveau != self.titre_fenetre {
            self.titre_fenetre = nouveau.clone();
            contexte.send_viewport_cmd(ViewportCommand::Title(nouveau));
        }
    }

    /// Raccourcis de l'application (dossier, recherche, aide-mémoire, outils de la photo).
    pub(crate) fn traiter_les_raccourcis_globaux(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
    ) {
        if self.modale_bloquante_ouverte() {
            return;
        }
        let saisie_bloquee = self.clavier_bloque(contexte);
        if self.raccourcis {
            if touche_aide(contexte, contexte.text_edit_focused()) {
                self.raccourcis = false;
            }
            return;
        }
        if touche_aide(contexte, saisie_bloquee) {
            self.ouvrir_les_raccourcis(contexte);
            return;
        }
        if contexte.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) {
            self.enregistrer_le_dossier(contexte, cadre);
            return;
        }
        if contexte.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.enregistrer_le_dossier_rapide(contexte, cadre);
            return;
        }
        if contexte.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.ouvrir_un_dossier(contexte, cadre);
            return;
        }
        if contexte.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            if !self.affichage.carte_masquee() {
                self.requeteur.demander_le_focus();
                if self.affichage.carte_detachee() {
                    // Sans effet sous Wayland, où une application ne peut pas donner la main à une fenêtre.
                    contexte.send_viewport_cmd_to(fenetre_carte::id(), ViewportCommand::Focus);
                }
                contexte.request_repaint();
            }
            return;
        }
        if saisie_bloquee {
            return;
        }
        if contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P)) {
            if self.photo.is_some() {
                self.basculer_le_profil();
            }
        } else if contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::V)) {
            if self.photo.is_some()
                && self.vue_dessus.masquable()
                && visionneuse::masquage_permis(&self.hauteur, &self.sig, None)
            {
                self.vue_dessus.masque_dans_la_photo = !self.vue_dessus.masque_dans_la_photo;
            }
        } else if contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::L)) {
            if self.photo.as_ref().is_some_and(visionneuse::peut_mesurer) {
                self.hauteur.basculer_l_outil(OutilPhoto::Largeur);
            }
        } else if contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::H))
            && self.photo.as_ref().is_some_and(visionneuse::peut_mesurer)
        {
            self.hauteur.basculer_l_outil(OutilPhoto::Hauteur);
        }
    }
}

impl eframe::App for Visura {
    /// Appelé une fois par image, avant tout calcul (`ui` peut l'être plusieurs fois).
    fn raw_input_hook(&mut self, _contexte: &Context, entree: &mut RawInput) {
        self.cadence.patienter();
        self.retenir_les_gestes_pendant_la_file(entree);
    }

    fn save(&mut self, stockage: &mut dyn eframe::Storage) {
        stockage.set_string(CLE_LUMINOSITE, self.reglage.luminosite.to_string());
        stockage.set_string(CLE_CONTRASTE, self.reglage.contraste.to_string());
        stockage.set_string(
            CLE_SUIVRE_LE_CAP,
            if self.suivre_le_cap { "1" } else { "0" }.to_owned(),
        );
        self.affichage.enregistrer(stockage);
        stockage.set_string(CLE_ONGLET, self.boite.onglet.en_chaine().to_owned());
        stockage.set_string(
            CLE_BOITE_REPLIEE,
            if self.boite.repliee { "1" } else { "0" }.to_owned(),
        );
        stockage.set_string(CLE_REGLAGES_DESSUS, self.vue_dessus.reglages.texte());
        stockage.set_string(CLE_PROFIL, self.profil.preferences.texte());
        stockage.set_string(CLE_FAVORIS, self.favoris.liste.en_chaine());
        stockage.set_string(CLE_FILTRES, self.filtres.en_chaine());
        for (cle, valeur) in [
            (CLE_AFFICHER_CADASTRE, self.carte.afficher_cadastre),
            (CLE_NUMERO_DE_PARCELLE, self.numero_de_parcelle),
            (CLE_CADENCE_LIMITEE, self.cadence.limitee),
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
        stockage.set_string(CLE_DERNIERE_PHOTO, self.derniere_photo.clone());
        self.hauteur.enregistrer();
        self.hauteur.simulation.enregistrer_la_seance();
        let dossier = &self.hauteur.simulation.export.dossier;
        let dossier = dossier.as_ref().and_then(|d| d.to_str());
        stockage.set_string(
            CLE_DOSSIER_DES_IMAGES,
            dossier.unwrap_or_default().to_owned(),
        );
        stockage.set_string(CLE_CHAMPS_DU_RELEVE, self.sig.champs_du_releve.en_json());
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
        let saisie_texte = self.saisie_de_texte.active(&contexte);
        self.sig.bloquer_les_gestes(self.fiches_sig.est_occupee());
        self.clavier_photo_bloque = self.clavier_pris(&contexte, saisie_texte);
        self.traiter_les_raccourcis_globaux(&contexte, cadre);
        self.fermer_la_vue_partagee_si_echap(&contexte);
        self.liberer_la_touche_entree(&contexte);
        self.supprimer_l_objet_au_clavier(&contexte);
        if let Some(chrono) = &mut self.chrono {
            chrono.ajouter(Instant::now(), cadre.info().cpu_usage);
        }
        self.affichage.suivre_la_fenetre(&contexte);
        self.abandonner_la_mesure_de_la_carte_si_echap(&contexte);
        if self.profil.ouvert() && !self.affichage.plein_ecran() {
            // Avant la photo, que ces touches tournent
            self.profil.saisie.prendre_les_fleches(&contexte);
            self.carte.saisie_du_profil.prendre_les_fleches(&contexte);
        }
        self.avancer_le_territoire(&contexte);
        if let Some(id) = self.a_rouvrir.take() {
            self.ouvrir_par_id(&contexte, &id);
        }
        self.relever_les_taches(&contexte);
        self.importer_les_fichiers_deposes(&contexte, cadre);
        self.lire_les_altitudes_du_sig(&contexte);
        self.suivre_la_sequence_filtree();
        self.ponts.avancer(
            &contexte,
            self.photo.as_ref().map(|photo| &photo.fiche),
            self.lecture.en_cours(),
        );
        self.poser_la_photo_sur_un_pont();
        self.hauteur.avancer(
            &contexte,
            &self.client,
            self.photo.as_ref().map(|p| &p.fiche),
        );
        self.hauteur
            .suivre_le_releve(&contexte, &self.client, &mut self.sig);

        if let Some(photo) = &mut self.photo {
            photo.relever_les_images(&self.telechargeur);
        }
        self.avancer_la_vue_du_dessus(&contexte, cadre);
        self.profil.avancer(
            &contexte,
            &self.client,
            self.photo.as_ref().map(|photo| &photo.fiche),
            (
                &mut self.hauteur.preparations,
                self.hauteur.mesures.recalages(),
            ),
            self.photo
                .as_ref()
                .and_then(|photo| self.ponts.points_du_tablier(&photo.fiche.id)),
            self.lecture.en_cours(),
        );
        self.suivre_la_parcelle_visee(&contexte);
        self.boite.suivre_l_outil(self.hauteur.outil());
        // La liste des mesures, si elle est affichée, dit quelle mesure de la carte est survolée.
        self.hauteur.mesures.survoler_carte(None);
        if let Some(photo) = &mut self.photo {
            photo.suspendre_la_hd(self.lecture.sans_hd());
        }
        self.avancer_la_vue_partagee(&contexte, cadre);
        let Vues {
            reponse_boite,
            action_photo,
            carte,
        } = self.afficher_les_vues(ui, cadre);
        if let Some(point) = self.requeteur.prendre_point_pr() {
            self.chercher_photo_au_point(&contexte, point);
        }

        self.repondre_a_la_boite(&contexte, cadre, reponse_boite);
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
        let lecture_en_cours = self.lecture.en_cours();
        self.lieux.avancer(&contexte, fiche, lecture_en_cours);
        if self.profil.ouvert() && !self.affichage.plein_ecran() && !self.accueil_ouvert {
            self.fenetre_du_profil(&contexte, cadre);
        }
        self.afficher_les_fenetres_de_message(&contexte, cadre);
        accueil::afficher(&contexte, &mut self.accueil_ouvert);
        self.avancer_les_fiches(&contexte, cadre);
        self.redessiner_si_la_vue_partagee_change(&contexte);
        self.suivre_les_gestes_de_la_simulation(&contexte);
        self.reboucher_la_photo(&contexte);
        self.peindre_la_simulation(&contexte, cadre);
        self.suivre_l_export_de_la_simulation(&contexte, cadre);
        self.mettre_a_jour_le_titre(&contexte);
        self.terminer_le_chrono(&contexte, carte.as_ref());
        self.saisie_de_texte.noter(&contexte);
    }
}

/// Titre de la fenêtre principale : « Visura », suivi du nom du dossier ouvert s'il y en a un.
fn titre_de_la_fenetre(nom_dossier: Option<&str>) -> String {
    match nom_dossier {
        Some(nom) => format!("Visura – {nom}"),
        None => "Visura".to_owned(),
    }
}

/// `F1`, ou `?` hors saisie de texte (y compris via `Event::Text("?")` sur clavier AZERTY).
fn touche_aide(contexte: &Context, saisie_bloquee: bool) -> bool {
    let f1 = contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1));
    if f1 {
        return true;
    }
    if saisie_bloquee {
        return false;
    }
    let question_touche = contexte.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::Questionmark)
            || i.consume_key(Modifiers::SHIFT, Key::Questionmark)
    });
    if question_touche {
        return true;
    }
    let mut trouve = false;
    contexte.input_mut(|i| {
        if i.modifiers.command || i.modifiers.alt {
            return;
        }
        i.events.retain(|e| {
            if matches!(e, Event::Text(t) if t == "?") {
                trouve = true;
                false
            } else {
                true
            }
        });
    });
    trouve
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
            .with_inner_size(accueil::TAILLE_MIN_OUVERTURE)
            .with_min_inner_size(partage::FENETRE_MIN)
            .with_maximized(true),
        wgpu_options,
        ..Default::default()
    }
}

fn main() -> eframe::Result {
    let dossier = dossier_du_lancement();
    let lancement = eframe::storage_dir("Visura").map_or(Lancement::Ouvrir(None), |donnees| {
        passage::lancer(&donnees, dossier.as_deref())
    });
    let reception = match lancement {
        Lancement::Ouvrir(reception) => reception,
        Lancement::Transmis => return Ok(()),
        Lancement::SansReponse => {
            signaler_le_visura_muet();
            return Ok(());
        }
    };
    eframe::run_native(
        "Visura",
        options_fenetre(),
        Box::new(move |creation| Ok(Box::new(Visura::new(creation, reception, dossier)))),
    )
}

/// Un second Visura écraserait les fichiers de séance de celui qui est ouvert.
fn signaler_le_visura_muet() {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Visura")
        .set_description("Visura est déjà ouvert, mais ne répond pas. Fermez-le, puis relancez-le.")
        .show();
}

/// Dossier de travail ouvert depuis le gestionnaire de fichiers : son chemin est le premier argument.
fn dossier_du_lancement() -> Option<std::path::PathBuf> {
    let chemin = std::path::PathBuf::from(std::env::args_os().nth(1)?);
    est_un_dossier(&chemin).then_some(chemin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titre_de_la_fenetre_suit_le_dossier_ouvert() {
        assert_eq!(titre_de_la_fenetre(None), "Visura");
        assert_eq!(
            titre_de_la_fenetre(Some("Démo_Simulation_2.visura")),
            "Visura – Démo_Simulation_2.visura"
        );
    }

    #[test]
    fn touche_aide_reconnait_f1_et_point_d_interrogation() {
        let contexte = Context::default();
        let entree_f1 = RawInput {
            events: vec![Event::Key {
                key: Key::F1,
                physical_key: Some(Key::F1),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..RawInput::default()
        };
        let mut f1 = false;
        contexte
            .run_ui(entree_f1, |ui| {
                f1 = touche_aide(ui.ctx(), true);
            })
            .textures_delta
            .clear();
        assert!(f1);

        let entree_question = RawInput {
            events: vec![Event::Text("?".to_owned())],
            ..RawInput::default()
        };
        let mut ignore_en_saisie = false;
        contexte
            .run_ui(entree_question.clone(), |ui| {
                ignore_en_saisie = touche_aide(ui.ctx(), true);
            })
            .textures_delta
            .clear();
        assert!(!ignore_en_saisie);

        let mut ouvert = false;
        contexte
            .run_ui(entree_question, |ui| {
                ouvert = touche_aide(ui.ctx(), false);
            })
            .textures_delta
            .clear();
        assert!(ouvert);
    }
}
