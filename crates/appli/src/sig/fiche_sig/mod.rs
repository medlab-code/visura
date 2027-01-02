// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Orchestration des fiches PDF d'objets SIG : configuration, cadrage (« Cadrage automatique »,
//! « Vue actuelle », « Cadrage type »), capture de la photo et de la mini-carte, et génération PDF.

pub mod dialogue;
#[cfg(test)]
mod essais;
pub mod pdf;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use coeur::sig::projection::{
    HAUTEUR_CARTE_FICHE, HAUTEUR_PHOTO_FICHE, LARGEUR_CARTE_FICHE, LARGEUR_PHOTO_FICHE,
    OrigineAltitude, altitudes_lues, boite_recadrage, cadrer_directions, lacet_moyen,
    origine_altitude,
};
use coeur::sig::{ObjetSig, attributs_fiche};
use coeur::vue::normaliser_angle;
use eframe::egui::{
    Align2, Area, Color32, ColorImage, Context, Id, Key, Modal, Order, Rect, RichText, UiKind, pos2,
};
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme;
use services::ClientWeb;
use services::fichier::ecrire_atomique;
use services::lieu::{Lieu, decrire_lieu, texte_pr};
use services::panoramax::{ApiPanoramax, Photo, distance_m};

use crate::carte::{Carte, Fond};
use crate::enregistrer_sous::dialogue_fichier;
use crate::fenetre::disposition::Disposition;
use crate::filtres::FiltrePhotos;
use crate::horloge;
use crate::mesures::mesure_hauteur::{hauteur_camera, hauteur_camera_connue};
use crate::mesures::preparation::Preparations;
use crate::photo::PhotoOuverte;
use crate::photo::capture::{decouper, rectangle_en_pixels};
use crate::sig::{SessionSig, directions_dans_la_photo};

use self::dialogue::{ActionDialogue, DialogueFiche, ReponseCadrage, dessiner_cadre_cadrage};
use self::pdf::{EcrivainPdf, FicheObjetPdf, encoder_jpeg_plafonne};

/// Consignes affichées pendant le recadrage à la main.
const CONSIGNE_CADRAGE_TYPE: &str = "Réglez le zoom et la hauteur de vue (molette, glisser), changez de photo dans la \
     séquence si besoin ; repris pour tous les objets. Puis « Valider le cadrage » (Échap pour annuler).";
const CONSIGNE_VUE_ACTUELLE: &str = "Recadrez la vue dans la visionneuse et la mini-carte (glisser, molette) ; seul \
     l'intérieur des cadres sera repris. Puis « Valider le cadrage » (Échap pour annuler).";
const RAYON_PHOTO_OBJET_M: f64 = 100.0;
const DELAI_PHOTO_S: Duration = Duration::from_secs(12);
const DELAI_RENDU_S: Duration = Duration::from_secs(20);
const DELAI_CARTE_S: Duration = Duration::from_secs(3);
const DELAI_CAPTURE_S: Duration = Duration::from_secs(4);
const DELAI_ALTITUDES_S: Duration = Duration::from_secs(2);
const PAS_DECALAGE_MAX: i32 = 15;

/// Paramètres de vue conservés lors d'un « Cadrage type » sur plusieurs objets.
#[derive(Clone, Debug)]
pub struct CadrageCarteType {
    pub zoom: f64,
    pub decalage_px: (f32, f32),
}

/// Paramètres de « Cadrage type » choisis par l'utilisateur sur le 1er objet.
#[derive(Clone, Debug)]
pub struct CadrageType {
    pub tangage: f64,
    pub champ_vertical: f64,
    pub delta_lacet: f64,
    pub photo_choisie_id: Option<String>,
    pub photo_base_id: Option<String>,
    pub carte: Option<CadrageCarteType>,
}

/// Mode de cadrage retenu pour le lot d'export.
#[derive(Clone, Debug)]
pub enum ModeCadrage {
    Automatique,
    VueActuelle,
    Type(CadrageType),
}

struct ResolutionObjet {
    photo: Option<Photo>,
    lieu: Option<Lieu>,
    sequence_commune: Option<String>,
    decalage_rang: i32,
}

enum EtapeObjet {
    ResoudrePhoto(Tache<Result<ResolutionObjet, String>>),
    AttendrePhotoEtCadrer {
        debut: Instant,
        photo_cible: Box<Photo>,
        lieu: Option<Lieu>,
    },
    AttendreRendu {
        debut: Instant,
        frames_vues: u8,
        images_propres: u8,
        lieu: Option<Lieu>,
    },
    AttendreCapture {
        debut: Instant,
        reception: Receiver<Arc<ColorImage>>,
        lieu: Option<Lieu>,
    },
}

/// Ce que devient l'objet courant du lot après une image.
enum Suite {
    /// Même étape à la prochaine image.
    Attendre,
    /// Étape suivante, et photo que l'application doit ouvrir.
    Etape(EtapeObjet, Option<Box<Photo>>),
    /// Fiche prête : objet suivant.
    Fiche(Box<FicheObjetPdf>),
    /// Pas de fiche pour cet objet, nommé avec la raison : objet suivant.
    Manque(String),
    /// « Annuler » cliqué : fin du lot.
    Annuler,
}

/// Objet du lot en cours de traitement, tel que le bandeau d'attente et les messages le nomment.
struct ObjetCourant {
    index: usize,
    nom: String,
    /// Place dans le lot, à partir de 1.
    rang: usize,
    total: usize,
}

impl ObjetCourant {
    fn du_lot(lot: &LotExport, sig: &SessionSig) -> Self {
        let index = lot.ids[lot.index_courant];
        let objet = sig.couche().and_then(|c| c.couche.objets.get(index));
        Self {
            index,
            nom: objet.map_or_else(|| (index + 1).to_string(), |o| o.nom_affichage(index)),
            rang: lot.index_courant + 1,
            total: lot.ids.len(),
        }
    }

    fn manque(&self, raison: impl std::fmt::Display) -> Suite {
        Suite::Manque(format!("{} ({raison})", self.nom))
    }

    /// Affiche le bandeau d'attente, avec ce qui est attendu ; vrai si « Annuler » est cliqué.
    fn annule_pendant(&self, app: &ContexteFiches<'_>, attendu: &str) -> bool {
        let Self {
            nom, rang, total, ..
        } = self;
        let texte = format!("Objet {nom} ({rang}/{total}) : {attendu}…");
        dessiner_bandeau_attente(app.ctx, app.zone_photo, &texte, true)
    }

    /// Reste à la même étape, sauf si « Annuler » est cliqué.
    fn attendre(&self, app: &ContexteFiches<'_>, attendu: &str) -> Suite {
        if self.annule_pendant(app, attendu) {
            Suite::Annuler
        } else {
            Suite::Attendre
        }
    }
}

struct LotExport {
    ids: Vec<usize>,
    index_courant: usize,
    champs: Vec<String>,
    titre: String,
    nom_couche: String,
    mode: ModeCadrage,
    propre_photo: bool,
    chemin: PathBuf,
    vue_carte_initiale: (LonLat, f64),
    sequence_commune: Option<String>,
    decalage_rang: Option<i32>,
    /// Résolution pré-lancée de l'objet suivant pendant le rendu de l'objet courant.
    prochain: Option<(usize, Tache<Result<ResolutionObjet, String>>)>,
    /// Lieux déjà résolus par identifiant de photo Panoramax (évite des appels IGN redondants).
    lieux_connus: HashMap<String, Option<Lieu>>,
    /// Photo attendue pour l'objet courant : la capture d'une autre serait fausse.
    id_photo: String,
    etape: EtapeObjet,
    /// Envoi au fil d'écriture PDF incrémental (`Some(fiche)` pour une page, `None` pour finaliser).
    envoi_pdf: Option<Sender<Option<Box<FicheObjetPdf>>>>,
    /// Fil PDF en cours ; n'écrit sur disque qu'après réception de `None` (jamais sur annulation).
    tache_pdf: Option<Tache<Result<usize, String>>>,
    nb_fiches: usize,
    manques: Vec<String>,
    ecriture: Option<Tache<Result<usize, String>>>,
}

/// Fiches demandées dans le dialogue : objets, champs à écrire et titre.
struct Demande {
    ids: Vec<usize>,
    champs: Vec<String>,
    titre: String,
}

/// Recherche et ouverture de la photo du premier objet, avant de régler le cadrage type.
struct PreparationCadrageType {
    demande: Demande,
    tache: Option<Tache<Result<Option<Photo>, String>>>,
    photo_cible: Option<Box<Photo>>,
    debut: Instant,
}

/// Cadrage réglé à la main, pour une fiche ou (`mode_type`) pour toutes.
struct RecadrageInteractif {
    mode_type: bool,
    demande: Demande,
    photo_base_id: Option<String>,
    nom_premier: String,
}

struct ChoixFichier {
    demande: Demande,
    nom_couche: String,
    mode: ModeCadrage,
    tache: Tache<Option<PathBuf>>,
}

enum Etat {
    Inactif,
    Dialogue(DialogueFiche),
    PreparationCadrageType(PreparationCadrageType),
    RecadrageInteractif(RecadrageInteractif),
    ChoixFichier(ChoixFichier),
    ExportEnCours(Box<LotExport>),
}

/// Contexte applicatif passé à [`SessionFichesSig::avancer`].
pub struct ContexteFiches<'a> {
    pub ctx: &'a Context,
    pub cadre: &'a eframe::Frame,
    pub client: &'a Arc<ClientWeb>,
    pub api: &'a ApiPanoramax,
    pub filtre: &'a FiltrePhotos,
    pub sig: &'a mut SessionSig,
    pub carte: &'a mut Carte,
    pub fond: Fond,
    pub disposition: Disposition,
    pub photo: Option<&'a mut PhotoOuverte>,
    pub preparations: &'a Preparations,
    pub zone_photo: Option<Rect>,
}

/// Demande éventuelle vers l'application principale (ouvrir une photo).
pub enum ActionFiches {
    OuvrirPhoto(Photo),
}

/// Gestionnaire des fiches PDF d'objets SIG.
pub struct SessionFichesSig {
    etat: Etat,
    message: Option<String>,
    dossier: Option<PathBuf>,
}

impl Default for SessionFichesSig {
    fn default() -> Self {
        Self {
            etat: Etat::Inactif,
            message: None,
            dossier: None,
        }
    }
}

impl SessionFichesSig {
    pub fn est_occupee(&self) -> bool {
        !matches!(self.etat, Etat::Inactif)
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn dossier(&self) -> Option<&Path> {
        self.dossier.as_deref()
    }

    /// Vrai pendant les frames où l'application doit masquer ses barres pour capturer photo et mini-carte.
    pub fn capture_en_cours(&self) -> bool {
        matches!(
            &self.etat,
            Etat::ExportEnCours(lot)
                if matches!(
                    lot.etape,
                    EtapeObjet::AttendreRendu { images_propres, .. } if images_propres > 0
                ) || matches!(lot.etape, EtapeObjet::AttendreCapture { .. })
        )
    }

    pub fn ouvrir_dialogue_objet(&mut self, sig: &SessionSig, index_objet: usize) {
        if self.est_occupee() || sig.en_cours_fichier() {
            return;
        }
        let Some(c) = sig.couche() else { return };
        if index_objet >= c.couche.objets.len() {
            return;
        }
        self.message = None;
        self.dossier = None;
        self.etat = Etat::Dialogue(DialogueFiche::unique(c, index_objet));
    }

    pub fn ouvrir_dialogue_tous(&mut self, sig: &SessionSig) {
        if self.est_occupee() || sig.en_cours_fichier() {
            return;
        }
        let Some(c) = sig.couche() else { return };
        if c.couche.objets.is_empty() {
            return;
        }
        self.message = None;
        self.dossier = None;
        self.etat = Etat::Dialogue(DialogueFiche::plusieurs(c));
    }

    /// Fait avancer le dialogue, le cadrage interactif ou l'export PDF en cours.
    pub fn avancer(&mut self, app: ContexteFiches<'_>) -> Option<ActionFiches> {
        let mut action = None;
        self.etat = match std::mem::replace(&mut self.etat, Etat::Inactif) {
            Etat::Inactif => Etat::Inactif,
            Etat::Dialogue(dialogue) => self.avancer_dialogue(dialogue, app),
            Etat::PreparationCadrageType(mut preparation) => {
                action = self.relever_la_photo_type(&mut preparation, &app);
                self.preparer_le_cadrage_type(preparation, app)
            }
            Etat::RecadrageInteractif(recadrage) => self.avancer_recadrage(recadrage, app),
            Etat::ChoixFichier(choix) => self.avancer_choix_fichier(choix, app),
            Etat::ExportEnCours(mut lot) => {
                let (termine, action_lot) = self.avancer_lot(&mut lot, app);
                action = action_lot;
                if termine {
                    Etat::Inactif
                } else {
                    Etat::ExportEnCours(lot)
                }
            }
        };
        action
    }

    /// Garde le message et abandonne les fiches.
    fn abandonner(&mut self, message: impl Into<String>) -> Etat {
        self.dossier = None;
        self.message = Some(message.into());
        Etat::Inactif
    }

    fn avancer_dialogue(&mut self, mut dlg: DialogueFiche, app: ContexteFiches<'_>) -> Etat {
        let Some(action) = dlg.afficher(app.ctx, app.photo.is_some()) else {
            return Etat::Dialogue(dlg);
        };
        if let Some(c) = app.sig.couche_mut() {
            c.champs_fiche = dlg.champs.clone();
        }
        match action {
            ActionDialogue::Annuler => Etat::Inactif,
            ActionDialogue::CadrageAuto { ids, champs, titre } => {
                let demande = Demande { ids, champs, titre };
                demarrer_choix_fichier(&app, demande, ModeCadrage::Automatique)
            }
            ActionDialogue::VueActuelle {
                index_objet,
                champs,
                titre,
            } => Etat::RecadrageInteractif(RecadrageInteractif {
                mode_type: false,
                demande: Demande {
                    ids: vec![index_objet],
                    champs,
                    titre,
                },
                photo_base_id: app.photo.as_ref().map(|p| p.fiche.id.clone()),
                nom_premier: String::new(),
            }),
            ActionDialogue::CadrageType { ids, champs, titre } => {
                let Some(tache) = chercher_la_photo_type(&app, ids[0]) else {
                    return self
                        .abandonner("Impossible de préparer le cadrage type : objet invalide.");
                };
                Etat::PreparationCadrageType(PreparationCadrageType {
                    demande: Demande { ids, champs, titre },
                    tache: Some(tache),
                    photo_cible: None,
                    debut: Instant::now(),
                })
            }
        }
    }

    /// Retient la photo trouvée pour le premier objet, et demande de l'ouvrir si une autre est affichée. En cas d'échec,
    /// garde le message : ni tâche ni photo ne restent.
    fn relever_la_photo_type(
        &mut self,
        preparation: &mut PreparationCadrageType,
        app: &ContexteFiches<'_>,
    ) -> Option<ActionFiches> {
        let resultat = preparation.tache.as_mut()?.relever_l_issue()?;
        preparation.tache = None;
        match resultat {
            Ok(Some(photo)) => {
                let affichee = app.photo.as_ref().is_some_and(|p| p.fiche.id == photo.id);
                preparation.photo_cible = Some(Box::new(photo.clone()));
                preparation.debut = Instant::now();
                return (!affichee).then_some(ActionFiches::OuvrirPhoto(photo));
            }
            Ok(None) => {
                self.message = Some(
                    "Cadrage type impossible : aucune photo près du premier objet.".to_owned(),
                );
            }
            Err(e) => self.message = Some(format!("Cadrage type impossible : {e}")),
        }
        None
    }

    /// Attend la photo du premier objet, puis la tourne vers lui et passe au réglage à la main.
    fn preparer_le_cadrage_type(
        &mut self,
        preparation: PreparationCadrageType,
        app: ContexteFiches<'_>,
    ) -> Etat {
        if preparation.tache.is_none() && preparation.photo_cible.is_none() {
            // La recherche a échoué ; le message est déjà gardé.
            return Etat::Inactif;
        }
        let premier = preparation.demande.ids[0];
        if app
            .sig
            .couche()
            .and_then(|c| c.couche.objets.get(premier))
            .is_none()
        {
            return self.abandonner("Cadrage type impossible : objet retiré.");
        }
        if let Some(cible) = &preparation.photo_cible
            && let Some(photo) = app.photo
            && photo.fiche.id == cible.id
            && let Some(c) = app.sig.couche()
            && let Some(obj) = c.couche.objets.get(premier)
        {
            let dirs = directions_dans_la_photo(c, obj, &photo.fiche, app.preparations);
            let rapport = app
                .zone_photo
                .map_or(1.5, |z| f64::from(z.width() / z.height().max(1.0)));
            if let Some(vue) = cadrer_directions(&dirs, rapport) {
                photo.vue = vue;
            }
            return Etat::RecadrageInteractif(RecadrageInteractif {
                mode_type: true,
                photo_base_id: Some(cible.id.clone()),
                nom_premier: obj.nom_affichage(premier),
                demande: preparation.demande,
            });
        }
        if preparation.debut.elapsed() > DELAI_PHOTO_S {
            return self.abandonner("Cadrage type impossible : photo trop longue à ouvrir.");
        }
        let texte = "Ouverture du premier objet…";
        if dessiner_bandeau_attente(app.ctx, app.zone_photo, texte, true) {
            return self.abandonner("Cadrage type annulé.");
        }
        app.ctx.request_repaint_after(Duration::from_millis(100));
        Etat::PreparationCadrageType(preparation)
    }

    fn avancer_recadrage(
        &mut self,
        recadrage: RecadrageInteractif,
        app: ContexteFiches<'_>,
    ) -> Etat {
        match afficher_le_recadrage(&recadrage, &app) {
            None => Etat::RecadrageInteractif(recadrage),
            Some(ReponseCadrage::Annuler) => self.abandonner("Fiche annulée."),
            Some(ReponseCadrage::Valider) if recadrage.mode_type => {
                let Some(photo) = app.photo.as_deref() else {
                    return self.abandonner("Aucune photo affichée.");
                };
                let premier = recadrage.demande.ids[0];
                let cadrage = cadrage_type(&app, photo, premier, recadrage.photo_base_id);
                demarrer_choix_fichier(&app, recadrage.demande, ModeCadrage::Type(cadrage))
            }
            Some(ReponseCadrage::Valider) => {
                if app.photo.is_none() {
                    return self.abandonner("Aucune photo affichée.");
                }
                demarrer_choix_fichier(&app, recadrage.demande, ModeCadrage::VueActuelle)
            }
        }
    }

    fn avancer_choix_fichier(&mut self, mut choix: ChoixFichier, app: ContexteFiches<'_>) -> Etat {
        match choix.tache.relever() {
            Some(Some(chemin)) => match crate::enregistrer_sous::avec_extension(chemin, "pdf") {
                Ok(chemin) => {
                    Etat::ExportEnCours(Box::new(self.demarrer_le_lot(choix, chemin, &app)))
                }
                Err(e) => self.abandonner(format!("Fiche PDF impossible : {e}")),
            },
            Some(None) => Etat::Inactif,
            None if !choix.tache.en_cours() => {
                self.abandonner("Le choix du fichier s'est interrompu.")
            }
            None => {
                // La vue choisie ne doit plus bouger d'ici la capture.
                let texte = "Choix du fichier PDF…";
                dessiner_bandeau_attente(app.ctx, app.zone_photo, texte, false);
                Etat::ChoixFichier(choix)
            }
        }
    }

    fn demarrer_le_lot(
        &self,
        choix: ChoixFichier,
        chemin: PathBuf,
        app: &ContexteFiches<'_>,
    ) -> LotExport {
        let ChoixFichier {
            demande: Demande { ids, champs, titre },
            nom_couche,
            mode,
            ..
        } = choix;
        let propre_photo = ids.len() > 1 || matches!(mode, ModeCadrage::Type(_));
        let resolution = self.lancer_resolution_objet(
            app,
            DemandeResolution {
                index_objet: ids[0],
                propre_photo,
                sequence_commune: None,
                decalage_rang: None,
                mode: &mode,
                lieux_connus: HashMap::new(),
            },
        );
        LotExport {
            ids,
            index_courant: 0,
            champs,
            titre,
            nom_couche,
            mode,
            propre_photo,
            chemin,
            vue_carte_initiale: app.carte.vue_actuelle(),
            sequence_commune: None,
            decalage_rang: None,
            prochain: None,
            lieux_connus: HashMap::new(),
            id_photo: String::new(),
            etape: EtapeObjet::ResoudrePhoto(resolution),
            envoi_pdf: None,
            tache_pdf: None,
            nb_fiches: 0,
            manques: Vec::new(),
            ecriture: None,
        }
    }

    fn lancer_resolution_objet(
        &self,
        app: &ContexteFiches<'_>,
        demande: DemandeResolution<'_>,
    ) -> Tache<Result<ResolutionObjet, String>> {
        let DemandeResolution {
            index_objet,
            propre_photo,
            sequence_commune,
            decalage_rang,
            mode,
            lieux_connus,
        } = demande;
        let obj = app
            .sig
            .couche()
            .and_then(|c| c.couche.objets.get(index_objet).cloned());
        let photo_affichee = app.photo.as_ref().map(|p| p.fiche.clone());
        let mode_type = match mode {
            ModeCadrage::Type(ct) => Some(ct.clone()),
            _ => None,
        };
        let vue_actuelle = matches!(mode, ModeCadrage::VueActuelle);
        let client = Arc::clone(app.client);
        let api = app.api.clone();
        let filtre = app.filtre.clone();

        Tache::lancer(app.ctx, move || {
            let Some(obj) = obj else {
                return Err("objet introuvable".to_owned());
            };
            let Some(sommet) = obj.premier_sommet() else {
                return Err("géométrie vide".to_owned());
            };
            if vue_actuelle {
                let lieu = photo_affichee.as_ref().and_then(|p| {
                    decrire_lieu(
                        &client,
                        p.position.lon,
                        p.position.lat,
                        p.cap_de_mesure(),
                        p.sequence.as_deref(),
                    )
                    .ok()
                });
                return Ok(ResolutionObjet {
                    photo: photo_affichee,
                    lieu,
                    sequence_commune: None,
                    decalage_rang: 0,
                });
            }

            let mut seq_ret = sequence_commune.clone();
            let mut dec_ret = decalage_rang.unwrap_or(0);
            let mut photo_type_objet0 = None;

            if propre_photo
                && seq_ret.is_none()
                && let Some(ct) = &mode_type
                && let Some(id_choisie) = &ct.photo_choisie_id
                && let Ok(p_choisie) = api.photo_par_id(&client, id_choisie)
            {
                seq_ret = p_choisie.sequence.clone();
                if let Some(id_base) = &ct.photo_base_id
                    && let Ok(p_base) = api.photo_par_id(&client, id_base)
                    && p_base.sequence == p_choisie.sequence
                {
                    dec_ret = distance_en_rangs(&client, &api, &p_base, &p_choisie);
                }
                photo_type_objet0 = Some(p_choisie);
            }

            let deja_decalee = photo_type_objet0.is_some();
            let id_recalage = obj.photo_de_recalage().map(str::to_owned);
            let photo_proximite = (!propre_photo)
                .then_some(photo_affichee.as_ref())
                .flatten()
                .filter(|p| distance_m(p.position, sommet.lon_lat()) <= RAYON_PHOTO_OBJET_M)
                .cloned();

            let mut photo_trouvee = if let Some(p) = photo_type_objet0 {
                Some(p)
            } else if seq_ret.is_some() {
                trouver_photo_objet(
                    &client,
                    &api,
                    &filtre,
                    sommet.lon_lat(),
                    None,
                    seq_ret.as_deref(),
                )?
            } else if let Some(id_rec) = id_recalage.as_deref() {
                trouver_photo_objet(&client, &api, &filtre, sommet.lon_lat(), Some(id_rec), None)?
            } else if let Some(p) = photo_proximite {
                Some(p)
            } else {
                trouver_photo_objet(&client, &api, &filtre, sommet.lon_lat(), None, None)?
            };

            if propre_photo && seq_ret.is_none() {
                seq_ret = photo_trouvee.as_ref().and_then(|p| p.sequence.clone());
            }

            if !deja_decalee
                && dec_ret != 0
                && let Some(p) = photo_trouvee.take()
            {
                photo_trouvee = Some(decaler_photo_sequence(&client, &api, p, dec_ret));
            }

            let lieu = photo_trouvee.as_ref().and_then(|p| {
                if let Some(connu) = lieux_connus.get(&p.id) {
                    return connu.clone();
                }
                decrire_lieu(
                    &client,
                    p.position.lon,
                    p.position.lat,
                    p.cap_de_mesure(),
                    p.sequence.as_deref(),
                )
                .ok()
            });
            Ok(ResolutionObjet {
                photo: photo_trouvee,
                lieu,
                sequence_commune: seq_ret,
                decalage_rang: dec_ret,
            })
        })
    }

    /// Fait avancer l'export d'une étape au plus ; vrai quand il est terminé.
    fn avancer_lot(
        &mut self,
        lot: &mut LotExport,
        mut app: ContexteFiches<'_>,
    ) -> (bool, Option<ActionFiches>) {
        if lot.ecriture.is_some() {
            return (self.suivre_l_ecriture(lot, &app), None);
        }
        let objet = ObjetCourant::du_lot(lot, app.sig);
        match avancer_l_objet(lot, &objet, &mut app) {
            Suite::Attendre => return (false, None),
            Suite::Etape(etape, a_ouvrir) => {
                // Dès que la photo courante est retenue, pré-résoudre l'objet suivant en parallèle du rendu.
                if matches!(etape, EtapeObjet::AttendrePhotoEtCadrer { .. })
                    && lot.prochain.is_none()
                    && lot.index_courant + 1 < lot.ids.len()
                {
                    let suivant = lot.ids[lot.index_courant + 1];
                    let tache = self.lancer_resolution_objet(
                        &app,
                        DemandeResolution {
                            index_objet: suivant,
                            propre_photo: lot.propre_photo,
                            sequence_commune: lot.sequence_commune.clone(),
                            decalage_rang: lot.decalage_rang,
                            mode: &lot.mode,
                            lieux_connus: lot.lieux_connus.clone(),
                        },
                    );
                    lot.prochain = Some((suivant, tache));
                }
                lot.etape = etape;
                return (false, a_ouvrir.map(|p| ActionFiches::OuvrirPhoto(*p)));
            }
            Suite::Annuler => {
                // Fermer le canal sans envoyer `None` : le fil PDF s'arrête sans écrire de fichier.
                lot.envoi_pdf = None;
                lot.tache_pdf = None;
                let (position, zoom) = lot.vue_carte_initiale;
                app.carte.centrer_sur(position, zoom);
                self.dossier = None;
                self.message = Some("Export PDF annulé.".to_owned());
                return (true, None);
            }
            Suite::Fiche(fiche) => {
                if lot.envoi_pdf.is_none() {
                    let total_prevu = lot.ids.len();
                    let titre_doc = if total_prevu == 1 {
                        format!("Fiche {} — Visura", fiche.nom_objet)
                    } else {
                        format!("{} : fiches de {total_prevu} objets — Visura", lot.titre)
                    };
                    let chemin = lot.chemin.clone();
                    let (tx, rx) = channel::<Option<Box<FicheObjetPdf>>>();
                    let tache = Tache::lancer(app.ctx, move || {
                        let mut ecrivain = EcrivainPdf::nouveau(&titre_doc, total_prevu)?;
                        while let Ok(msg) = rx.recv() {
                            match msg {
                                Some(f) => ecrivain.ajouter_fiche(&f)?,
                                None => {
                                    let (octets, nb) = ecrivain.terminer()?;
                                    ecrire_atomique(&chemin, &octets)?;
                                    return Ok(nb);
                                }
                            }
                        }
                        Ok(0)
                    });
                    lot.envoi_pdf = Some(tx);
                    lot.tache_pdf = Some(tache);
                }
                if let Some(tx) = &lot.envoi_pdf {
                    if tx.send(Some(fiche)).is_ok() {
                        lot.nb_fiches += 1;
                    } else {
                        lot.envoi_pdf = None;
                    }
                }
            }
            Suite::Manque(manque) => lot.manques.push(manque),
        }
        (self.passer_au_suivant_ou_ecrire(lot, &mut app), None)
    }

    /// Attend la fin de l'écriture du PDF et garde son message ; vrai quand elle est finie.
    fn suivre_l_ecriture(&mut self, lot: &mut LotExport, app: &ContexteFiches<'_>) -> bool {
        let Some(tache) = &mut lot.ecriture else {
            return true;
        };
        match tache.relever() {
            Some(Ok(nb)) => {
                self.dossier = crate::enregistrer_sous::dossier_parent(&lot.chemin);
                self.message = Some(message_d_enregistrement(nb, &lot.chemin, &lot.manques));
            }
            Some(Err(e)) => {
                self.dossier = None;
                self.message = Some(format!("Fiche PDF impossible : {e}"));
            }
            None if tache.en_cours() => {
                dessiner_bandeau_attente(app.ctx, app.zone_photo, "Écriture du PDF…", false);
                return false;
            }
            None => {
                self.dossier = None;
                self.message = Some("Fiche PDF impossible : écriture interrompue.".to_owned());
            }
        }
        true
    }

    fn passer_au_suivant_ou_ecrire(
        &mut self,
        lot: &mut LotExport,
        app: &mut ContexteFiches<'_>,
    ) -> bool {
        if lot.index_courant + 1 < lot.ids.len() {
            lot.index_courant += 1;
            let suivant = lot.ids[lot.index_courant];
            let tache = match lot.prochain.take() {
                Some((id, t)) if id == suivant => t,
                _ => self.lancer_resolution_objet(
                    app,
                    DemandeResolution {
                        index_objet: suivant,
                        propre_photo: lot.propre_photo,
                        sequence_commune: lot.sequence_commune.clone(),
                        decalage_rang: lot.decalage_rang,
                        mode: &lot.mode,
                        lieux_connus: lot.lieux_connus.clone(),
                    },
                ),
            };
            lot.etape = EtapeObjet::ResoudrePhoto(tache);
            return false;
        }

        // Restauration de la carte initiale.
        let (pos_init, zoom_init) = lot.vue_carte_initiale;
        app.carte.centrer_sur(pos_init, zoom_init);

        if lot.nb_fiches == 0 && lot.tache_pdf.is_none() {
            self.message = Some(format!(
                "Aucune fiche n'a pu être générée ({}).",
                if lot.manques.is_empty() {
                    "couche vide".to_owned()
                } else {
                    lot.manques.join(" ; ")
                }
            ));
            return true;
        }

        // Déclenche la finalisation et l'écriture atomique sur le fil PDF déjà lancé.
        if let Some(tx) = lot.envoi_pdf.take() {
            let _ = tx.send(None);
        }
        lot.ecriture = lot.tache_pdf.take();
        lot.ecriture.is_none()
    }
}

/// Fait avancer l'objet courant selon son étape.
fn avancer_l_objet(
    lot: &mut LotExport,
    objet: &ObjetCourant,
    app: &mut ContexteFiches<'_>,
) -> Suite {
    if photo_remplacee(lot, app) {
        return objet.manque("photo changée pendant l'export");
    }
    match lot.etape {
        EtapeObjet::ResoudrePhoto(ref mut tache) => {
            let resultat = tache.relever();
            if resultat.is_none() && !tache.en_cours() {
                return objet.manque("recherche interrompue");
            }
            retenir_la_photo(lot, objet, app, resultat)
        }
        EtapeObjet::AttendrePhotoEtCadrer {
            debut,
            ref photo_cible,
            ref mut lieu,
        } => attendre_la_photo(&lot.mode, objet, app, debut, photo_cible, lieu),
        EtapeObjet::AttendreRendu {
            debut,
            ref mut frames_vues,
            ref mut images_propres,
            ref mut lieu,
        } => attendre_le_rendu(objet, app, debut, frames_vues, images_propres, lieu),
        EtapeObjet::AttendreCapture {
            debut,
            ref reception,
            ref lieu,
        } => relever_la_capture(lot, objet, app, debut, reception, lieu.as_ref()),
    }
}

/// Vrai si une autre photo a pris la place de celle à capturer.
fn photo_remplacee(lot: &LotExport, app: &ContexteFiches<'_>) -> bool {
    matches!(
        lot.etape,
        EtapeObjet::AttendreRendu { .. } | EtapeObjet::AttendreCapture { .. }
    ) && !photo_affichee(app, &lot.id_photo)
}

fn photo_affichee(app: &ContexteFiches<'_>, id: &str) -> bool {
    app.photo.as_ref().is_some_and(|p| p.fiche.id == id)
}

/// Première étape : retient la photo trouvée et demande de l'ouvrir si une autre est affichée.
fn retenir_la_photo(
    lot: &mut LotExport,
    objet: &ObjetCourant,
    app: &mut ContexteFiches<'_>,
    resultat: Option<Result<ResolutionObjet, String>>,
) -> Suite {
    const ATTENDU: &str = "recherche de la photo";
    let resolution = match resultat {
        None => return objet.attendre(app, ATTENDU),
        Some(Err(e)) => return objet.manque(e),
        Some(Ok(resolution)) => resolution,
    };
    if lot.sequence_commune.is_none() {
        lot.sequence_commune = resolution.sequence_commune;
    }
    lot.decalage_rang.get_or_insert(resolution.decalage_rang);
    let Some(photo) = resolution.photo else {
        return Suite::Manque(objet.nom.clone());
    };
    if resolution.lieu.is_some() {
        lot.lieux_connus
            .insert(photo.id.clone(), resolution.lieu.clone());
    }
    app.sig
        .actualiser_altitudes(app.ctx, app.client, &[photo.position]);
    lot.id_photo.clone_from(&photo.id);
    // Le bandeau reste affiché sur cette image : sans lui, la carte et la photo répondraient un instant à la souris.
    if objet.annule_pendant(app, ATTENDU) {
        return Suite::Annuler;
    }
    let a_ouvrir = (!photo_affichee(app, &photo.id)).then(|| Box::new(photo.clone()));
    let etape = EtapeObjet::AttendrePhotoEtCadrer {
        debut: Instant::now(),
        photo_cible: Box::new(photo),
        lieu: resolution.lieu,
    };
    Suite::Etape(etape, a_ouvrir)
}

/// Deuxième étape : attend l'ouverture de la photo et les altitudes du sol, puis cadre l'objet.
fn attendre_la_photo(
    mode: &ModeCadrage,
    objet: &ObjetCourant,
    app: &mut ContexteFiches<'_>,
    debut: Instant,
    photo_cible: &Photo,
    lieu: &mut Option<Lieu>,
) -> Suite {
    let sol_lu = app.sig.couche().is_none_or(|c| {
        c.couche
            .objets
            .get(objet.index)
            .is_none_or(|obj| altitudes_lues(obj, photo_cible.position, &c.altitudes_sol))
    });
    if photo_affichee(app, &photo_cible.id) && (sol_lu || debut.elapsed() >= DELAI_ALTITUDES_S) {
        cadrer_l_objet(mode, objet.index, app);
        app.ctx.request_repaint();
        let etape = EtapeObjet::AttendreRendu {
            debut: Instant::now(),
            frames_vues: 0,
            images_propres: 0,
            lieu: lieu.take(),
        };
        return Suite::Etape(etape, None);
    }
    if debut.elapsed() >= DELAI_PHOTO_S {
        return objet.manque("photo non ouverte");
    }
    app.ctx.request_repaint_after(Duration::from_millis(30));
    objet.attendre(app, "ouverture de la photo")
}

/// Tourne la photo vers l'objet et place la carte, selon le mode de cadrage.
fn cadrer_l_objet(mode: &ModeCadrage, index_objet: usize, app: &mut ContexteFiches<'_>) {
    let Some(photo) = app.photo.as_deref_mut() else {
        return;
    };
    let Some(c) = app.sig.couche() else { return };
    let Some(obj) = c.couche.objets.get(index_objet) else {
        return;
    };
    let dirs = directions_dans_la_photo(c, obj, &photo.fiche, app.preparations);
    match mode {
        ModeCadrage::Automatique => {
            let rapport = app
                .zone_photo
                .map_or(1.5, |z| f64::from(z.width() / z.height().max(1.0)));
            if let Some(vue) = cadrer_directions(&dirs, rapport) {
                photo.vue = vue;
            }
            if let Some(sommet) = obj.premier_sommet() {
                let milieu = LonLat {
                    lon: 0.5 * (photo.fiche.position.lon + sommet.lon),
                    lat: 0.5 * (photo.fiche.position.lat + sommet.lat),
                };
                let (_, zoom) = app.carte.vue_actuelle();
                app.carte.centrer_sur(milieu, zoom.max(15.0));
            }
        }
        ModeCadrage::Type(cadrage) => {
            if let Some(lacet) = lacet_moyen(&dirs) {
                photo.vue.lacet = normaliser_angle(lacet + cadrage.delta_lacet);
                photo.vue.tangage = cadrage.tangage;
                photo.vue.champ_vertical = cadrage.champ_vertical;
            }
            if let Some(carte) = &cadrage.carte
                && let Some(sommet) = obj.premier_sommet()
            {
                app.carte
                    .centrer_avec_decalage(sommet.lon_lat(), carte.zoom, carte.decalage_px);
            }
        }
        ModeCadrage::VueActuelle => {}
    }
}

/// Troisième étape : attend que la photo et la carte soient complètes, puis deux images sans les barres, et demande la
/// capture.
fn attendre_le_rendu(
    objet: &ObjetCourant,
    app: &mut ContexteFiches<'_>,
    debut: Instant,
    frames_vues: &mut u8,
    images_propres: &mut u8,
    lieu: &mut Option<Lieu>,
) -> Suite {
    *frames_vues = frames_vues.saturating_add(1);
    if app.photo.as_ref().is_some_and(|p| p.erreur.is_some()) {
        return objet.manque("image indisponible");
    }
    let photo_prete = app
        .photo
        .as_ref()
        .is_some_and(|p| !p.en_chargement() && !p.hd_en_cours() && !p.envois_en_attente());
    let carte_prete = app.disposition == Disposition::Detachee
        || app.carte.zone_visible().is_none()
        || !app.carte.en_cours(app.fond);
    let delai_passe = debut.elapsed() >= DELAI_RENDU_S;
    let carte_prete = carte_prete || debut.elapsed() >= DELAI_CARTE_S;
    // Une carte incomplète n'empêche pas la fiche, une photo incomplète si.
    if *images_propres == 0 && delai_passe && !photo_prete {
        let delai = DELAI_RENDU_S.as_secs();
        return objet.manque(format!("photo incomplète après {delai} s"));
    }
    let complet = *frames_vues >= 2 && photo_prete && carte_prete;
    if *images_propres == 0 && !complet && !delai_passe {
        app.ctx.request_repaint_after(Duration::from_millis(30));
        return objet.attendre(app, "chargement de l'image");
    }
    *images_propres = images_propres.saturating_add(1);
    app.ctx.request_repaint();
    if *images_propres < 2 {
        return Suite::Attendre;
    }
    let etape = EtapeObjet::AttendreCapture {
        debut: Instant::now(),
        reception: demander_la_capture(app.ctx),
        lieu: lieu.take(),
    };
    Suite::Etape(etape, None)
}

fn demander_la_capture(ctx: &Context) -> Receiver<Arc<ColorImage>> {
    let (envoi, reception) = channel();
    let contexte = ctx.clone();
    ctx.request_screenshot(move |image| {
        let _ = envoi.send(image);
        contexte.request_repaint();
    });
    reception
}

/// Dernière étape : attend la capture et en tire la fiche.
fn relever_la_capture(
    lot: &LotExport,
    objet: &ObjetCourant,
    app: &ContexteFiches<'_>,
    debut: Instant,
    reception: &Receiver<Arc<ColorImage>>,
    lieu: Option<&Lieu>,
) -> Suite {
    let image = match reception.try_recv() {
        Ok(image) => image,
        Err(TryRecvError::Empty) if debut.elapsed() < DELAI_CAPTURE_S => {
            app.ctx.request_repaint_after(Duration::from_millis(25));
            return Suite::Attendre;
        }
        Err(_) => return objet.manque("capture expirée"),
    };
    let capture = ContexteCapture {
        champs: &lot.champs,
        titre: &lot.titre,
        nom_couche: &lot.nom_couche,
        mode: &lot.mode,
        nb_ids: lot.ids.len(),
        index_objet: objet.index,
        lieu,
    };
    let fiche = construire_fiche_depuis_capture(&image, &capture, app);
    match fiche {
        Ok(fiche) => Suite::Fiche(Box::new(fiche)),
        Err(e) => objet.manque(e),
    }
}

/// « 3 fiches enregistrées : panneaux.pdf (1 sans fiche : 12) ».
fn message_d_enregistrement(nb: usize, chemin: &Path, manques: &[String]) -> String {
    let nom = chemin
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("fiche.pdf");
    let s = if nb > 1 { "s" } else { "" };
    let suffixe = if manques.is_empty() {
        String::new()
    } else {
        format!(" ({} sans fiche : {})", manques.len(), manques.join(", "))
    };
    format!("{nb} fiche{s} enregistrée{s} : {nom}{suffixe}")
}

fn dessiner_bandeau_attente(
    ctx: &Context,
    zone_photo: Option<Rect>,
    texte: &str,
    annulable: bool,
) -> bool {
    let pos = zone_photo.map_or_else(
        || {
            pos2(
                ctx.content_rect().center().x,
                ctx.content_rect().bottom() - 40.0,
            )
        },
        |z| pos2(z.center().x, z.bottom() - 24.0),
    );
    // Modal sans voile : la photo et la carte ne bougent plus sous la souris pendant la préparation des fiches.
    let area = Area::new(Id::unique("bandeau_fiche_sig"))
        .kind(UiKind::Modal)
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos);
    let modal = Modal::new(Id::unique("bandeau_fiche_sig"))
        .area(area)
        .backdrop_color(Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(texte).color(theme::COULEUR_ACCENT));
                annulable && ui.button("Annuler").clicked()
            })
            .inner
        });
    modal.inner || (annulable && ctx.input(|i| i.key_pressed(Key::Escape)))
}

struct DemandeResolution<'a> {
    index_objet: usize,
    propre_photo: bool,
    sequence_commune: Option<String>,
    decalage_rang: Option<i32>,
    mode: &'a ModeCadrage,
    lieux_connus: HashMap<String, Option<Lieu>>,
}

struct ContexteCapture<'a> {
    champs: &'a [String],
    titre: &'a str,
    nom_couche: &'a str,
    mode: &'a ModeCadrage,
    nb_ids: usize,
    index_objet: usize,
    lieu: Option<&'a Lieu>,
}

fn construire_fiche_depuis_capture(
    img: &ColorImage,
    capture: &ContexteCapture<'_>,
    app: &ContexteFiches<'_>,
) -> Result<FicheObjetPdf, String> {
    let ContexteCapture {
        champs,
        titre,
        nom_couche,
        mode,
        nb_ids,
        index_objet,
        lieu,
    } = *capture;
    let c = app
        .sig
        .couche()
        .ok_or_else(|| "couche retirée".to_owned())?;
    let objet = c
        .couche
        .objets
        .get(index_objet)
        .ok_or_else(|| "objet retiré".to_owned())?;
    let photo = app
        .photo
        .as_deref()
        .ok_or_else(|| "photo absente".to_owned())?;
    let zone_photo = app
        .zone_photo
        .ok_or_else(|| "zone photo inconnue".to_owned())?;

    let ppp = app.ctx.pixels_per_point();
    let rect_photo_px = rectangle_en_pixels(zone_photo, ppp, [img.width(), img.height()])
        .ok_or_else(|| "photo hors de la fenêtre".to_owned())?;

    let centre_crop = if matches!(mode, ModeCadrage::Automatique) {
        let dirs = directions_dans_la_photo(c, objet, &photo.fiche, app.preparations);
        let rapport_vue = f64::from(zone_photo.width() / zone_photo.height().max(1.0));
        let mut pts = Vec::new();
        for (l, t) in dirs {
            if let Some((nx, ny)) = photo.vue.position(l, t, rapport_vue) {
                pts.push((
                    (nx * 0.5 + 0.5) * rect_photo_px[2] as f64,
                    (0.5 - ny * 0.5) * rect_photo_px[3] as f64,
                ));
            }
        }
        if pts.is_empty() {
            None
        } else {
            let n = pts.len() as f64;
            let sx: f64 = pts.iter().map(|p| p.0).sum();
            let sy: f64 = pts.iter().map(|p| p.1).sum();
            Some((sx / n, sy / n))
        }
    } else {
        None
    };

    let (cx, cy, cw, ch) = boite_recadrage(
        rect_photo_px[2] as u32,
        rect_photo_px[3] as u32,
        LARGEUR_PHOTO_FICHE / HAUTEUR_PHOTO_FICHE,
        None,
        centre_crop,
    )
    .ok_or_else(|| "découpe photo invalide".to_owned())?;
    let (_, _, rgba_photo) = decouper(
        img,
        [
            rect_photo_px[0] + cx as usize,
            rect_photo_px[1] + cy as usize,
            cw as usize,
            ch as usize,
        ],
    );
    let photo_jpeg = encoder_jpeg_plafonne(cw, ch, &rgba_vers_rgb(&rgba_photo), 1400)?;

    let carte_jpeg = if app.disposition != Disposition::Detachee
        && let Some(zone_carte) = app.carte.zone_visible()
        && let Some(rect_carte_px) =
            rectangle_en_pixels(zone_carte, ppp, [img.width(), img.height()])
        && let Some((mx, my, mw, mh)) = boite_recadrage(
            rect_carte_px[2] as u32,
            rect_carte_px[3] as u32,
            LARGEUR_CARTE_FICHE / HAUTEUR_CARTE_FICHE,
            None,
            None,
        ) {
        let (_, _, rgba_carte) = decouper(
            img,
            [
                rect_carte_px[0] + mx as usize,
                rect_carte_px[1] + my as usize,
                mw as usize,
                mh as usize,
            ],
        );
        encoder_jpeg_plafonne(mw, mh, &rgba_vers_rgb(&rgba_carte), 900).ok()
    } else {
        None
    };

    let nom_objet = objet.nom_affichage(index_objet);
    let titre = if titre.is_empty() {
        nom_couche.to_owned()
    } else {
        titre.to_owned()
    };

    let sommet = objet
        .premier_sommet()
        .map_or(photo.fiche.position, |p| p.lon_lat());
    let coordonnees = format!(
        "{}° N · {}° E",
        format!("{:.5}", sommet.lat).replace('.', ","),
        format!("{:.5}", sommet.lon).replace('.', ",")
    );

    let attributs = attributs_fiche(objet, champs, &c.style);
    let mut methode_precision = vec![mention_hauteur_camera(app.preparations, &photo.fiche)];
    let recalage = objet.recalages.get(&photo.fiche.id);
    if recalage.is_some_and(|recalage| !recalage.automatique) {
        methode_precision.push("Position recalée manuellement sur cette photo".to_owned());
    }
    methode_precision.push(
        mention_altitude(origine_altitude(
            objet,
            photo.fiche.position,
            &c.altitudes_sol,
        ))
        .to_owned(),
    );

    let legende_photo = [
        photo.fiche.producteur.as_deref(),
        photo.fiche.licence.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");

    let site = app.api.site().trim_end_matches('/');
    let lien_photo = format!("{site}/#focus=pic&pic={}", photo.fiche.id);
    let _ = nb_ids;

    Ok(FicheObjetPdf {
        titre,
        nom_couche: nom_couche.to_owned(),
        nom_objet,
        voie: lieu.and_then(|l| l.voie.clone()),
        lieu_texte: texte_du_lieu_hors_voie(lieu),
        coordonnees,
        date_edition: date_heure_edition(),
        date_photo: photo.fiche.date.as_deref().map(formater_date_iso),
        photo_jpeg,
        carte_jpeg,
        nom_fond: app.fond.nom_officiel().to_owned(),
        attributs,
        methode_precision,
        photo_id: photo.fiche.id.clone(),
        legende_photo,
        instance: app.api.base().to_owned(),
        lien_photo,
    })
}

/// Convertit une date ISO (`YYYY-MM-DD…`) en format français `DD/MM/YYYY`.
fn formater_date_iso(iso: &str) -> String {
    let t = iso.trim();
    if t.len() >= 10 {
        let bytes = t.as_bytes();
        if bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[0..4].iter().all(u8::is_ascii_digit)
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[8..10].iter().all(u8::is_ascii_digit)
        {
            return format!("{}/{}/{}", &t[8..10], &t[5..7], &t[0..4]);
        }
    }
    t.to_owned()
}

/// Hauteur de caméra réellement utilisée, dite « supposée » quand rien ne la donne.
fn mention_hauteur_camera(preparations: &Preparations, photo: &Photo) -> String {
    let valeur = format!("{:.2}", hauteur_camera(preparations, photo)).replace('.', ",");
    let reserve = if hauteur_camera_connue(preparations, photo).is_some() {
        ""
    } else {
        " (supposée)"
    };
    format!("Hauteur de caméra : {valeur} m{reserve}")
}

fn mention_altitude(origine: OrigineAltitude) -> &'static str {
    match origine {
        OrigineAltitude::Couche => "Altitude des sommets : fournie par la couche SIG",
        OrigineAltitude::Sol => "Altitude des sommets : sol LiDAR HD ou, à défaut, RGE ALTI (IGN)",
        OrigineAltitude::SolPlat => {
            "Altitude du sol non disponible : objet placé en supposant le terrain plat"
        }
    }
}

/// Assemble les éléments du lieu hors voie routière (affichée à part dans le cartouche).
fn texte_du_lieu_hors_voie(lieu: Option<&Lieu>) -> String {
    let Some(lieu) = lieu else {
        return "Lieu inconnu".to_owned();
    };
    let elements: Vec<String> = [
        lieu.pr.map(|(n, d)| texte_pr(n, d)),
        lieu.rue.clone(),
        lieu.veloroute.clone(),
        lieu.ecluse.clone(),
        lieu.lieudit.clone(),
        lieu.commune.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();

    if elements.is_empty() {
        if lieu.voie.as_deref().is_some_and(|v| !v.trim().is_empty()) {
            String::new()
        } else {
            "Lieu inconnu".to_owned()
        }
    } else {
        elements.join(" · ")
    }
}

fn rgba_vers_rgb(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((rgba.len() / 4) * 3);
    for px in rgba.as_chunks::<4>().0 {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    rgb
}

/// Demande où enregistrer les fiches, sous un nom proposé d'après la couche ou l'objet.
fn demarrer_choix_fichier(app: &ContexteFiches<'_>, demande: Demande, mode: ModeCadrage) -> Etat {
    let Some(c) = app.sig.couche() else {
        return Etat::Inactif;
    };
    let nom_couche = c.nom.clone();
    let ids = &demande.ids;
    let date = date_fichier();
    let nom_propose = if ids.len() == 1 {
        let nom_obj = c
            .couche
            .objets
            .get(ids[0])
            .map_or_else(|| (ids[0] + 1).to_string(), |o| o.nom_affichage(ids[0]));
        format!(
            "Fiche-objet-{}_{}.pdf",
            nettoyer_nom_fichier(&nom_obj),
            date
        )
    } else {
        format!(
            "Fiches_{}_{}-objets_{}.pdf",
            nettoyer_nom_fichier(base_nom(&nom_couche)),
            ids.len(),
            date
        )
    };
    let mut dialogue = dialogue_fichier(app.cadre)
        .set_title("Enregistrer la fiche PDF")
        .set_file_name(&nom_propose)
        .add_filter("Document PDF", &["pdf"]);
    if let Some(dossier) = dirs::document_dir().or_else(dirs::home_dir) {
        dialogue = dialogue.set_directory(dossier);
    }
    let tache = Tache::lancer(app.ctx, move || dialogue.save_file());
    Etat::ChoixFichier(ChoixFichier {
        demande,
        nom_couche,
        mode,
        tache,
    })
}

/// Cherche la photo à ouvrir pour régler le cadrage type sur l'objet `index` ; `None` si l'objet n'a pas de position.
fn chercher_la_photo_type(
    app: &ContexteFiches<'_>,
    index: usize,
) -> Option<Tache<Result<Option<Photo>, String>>> {
    let obj = app.sig.couche()?.couche.objets.get(index)?;
    let sommet = obj.premier_sommet()?;
    let id_recalage = obj.photo_de_recalage().map(str::to_owned);
    let client = Arc::clone(app.client);
    let api = app.api.clone();
    let filtre = app.filtre.clone();
    let pos = sommet.lon_lat();
    Some(Tache::lancer(app.ctx, move || {
        trouver_photo_objet(&client, &api, &filtre, pos, id_recalage.as_deref(), None)
    }))
}

/// Cadres et consigne du recadrage à la main ; rend la réponse de l'utilisateur, s'il y en a une.
fn afficher_le_recadrage(
    recadrage: &RecadrageInteractif,
    app: &ContexteFiches<'_>,
) -> Option<ReponseCadrage> {
    let zone_carte = if app.disposition == Disposition::Detachee {
        None
    } else {
        app.carte.zone_visible()
    };
    let (libelle_photo, consigne) = if recadrage.mode_type {
        let libelle = format!("Cadrage type (objet {})", recadrage.nom_premier);
        (libelle, CONSIGNE_CADRAGE_TYPE)
    } else {
        let libelle = "Cadre de la fiche (vue actuelle)".to_owned();
        (libelle, CONSIGNE_VUE_ACTUELLE)
    };
    dessiner_cadre_cadrage(
        app.ctx,
        app.zone_photo,
        zone_carte,
        &libelle_photo,
        consigne,
    )
}

/// Cadrage réglé sur l'objet `premier`, à reprendre pour tous les autres.
fn cadrage_type(
    app: &ContexteFiches<'_>,
    photo: &PhotoOuverte,
    premier: usize,
    photo_base_id: Option<String>,
) -> CadrageType {
    let couche = app.sig.couche();
    let objet = couche.and_then(|c| c.couche.objets.get(premier));
    let dirs = couche
        .zip(objet)
        .map(|(c, obj)| directions_dans_la_photo(c, obj, &photo.fiche, app.preparations))
        .unwrap_or_default();
    let delta_lacet = lacet_moyen(&dirs).map_or(0.0, |m| normaliser_angle(photo.vue.lacet - m));
    let carte = objet
        .filter(|_| app.disposition != Disposition::Detachee)
        .and_then(|obj| cadrage_de_la_carte(app.carte, obj));
    CadrageType {
        tangage: photo.vue.tangage,
        champ_vertical: photo.vue.champ_vertical,
        delta_lacet,
        photo_choisie_id: Some(photo.fiche.id.clone()),
        photo_base_id,
        carte,
    }
}

/// Zoom de la carte et place de l'objet par rapport à son centre.
fn cadrage_de_la_carte(carte: &Carte, obj: &ObjetSig) -> Option<CadrageCarteType> {
    let sommet = obj.premier_sommet()?;
    let centre = carte.zone_visible()?.center();
    let place = carte.projet_ecran(sommet.lon_lat())?;
    let (_, zoom) = carte.vue_actuelle();
    Some(CadrageCarteType {
        zoom,
        decalage_px: (place.x - centre.x, place.y - centre.y),
    })
}

fn trouver_photo_objet(
    client: &ClientWeb,
    api: &ApiPanoramax,
    filtre: &FiltrePhotos,
    position: LonLat,
    id_recalage: Option<&str>,
    sequence: Option<&str>,
) -> Result<Option<Photo>, String> {
    if let Some(id_rec) = id_recalage
        && let Ok(p) = api.photo_par_id(client, id_rec)
    {
        return Ok(Some(p));
    }
    let plus_proche = |sequence| -> Result<Option<Photo>, String> {
        let photos =
            filtre.photos_autour(api, client, position, RAYON_PHOTO_OBJET_M, sequence, 50)?;
        Ok(photos.into_iter().min_by(|a, b| {
            distance_m(a.position, position).total_cmp(&distance_m(b.position, position))
        }))
    };
    let photo = plus_proche(sequence)?;
    if photo.is_none() && sequence.is_some() {
        return plus_proche(None);
    }
    Ok(photo)
}

fn distance_en_rangs(client: &ClientWeb, api: &ApiPanoramax, base: &Photo, cible: &Photo) -> i32 {
    if base.id == cible.id {
        return 0;
    }
    let mut cur = base.clone();
    for pas in 1..=PAS_DECALAGE_MAX {
        let Some(suiv) = &cur.suivante else { break };
        if suiv.id == cible.id {
            return pas;
        }
        let Ok(p) = api.photo_par_id(client, &suiv.id) else {
            break;
        };
        cur = p;
    }
    let mut cur = base.clone();
    for pas in 1..=PAS_DECALAGE_MAX {
        let Some(prec) = &cur.precedente else { break };
        if prec.id == cible.id {
            return -pas;
        }
        let Ok(p) = api.photo_par_id(client, &prec.id) else {
            break;
        };
        cur = p;
    }
    0
}

fn decaler_photo_sequence(
    client: &ClientWeb,
    api: &ApiPanoramax,
    mut photo: Photo,
    decalage: i32,
) -> Photo {
    let pas = decalage.abs().min(PAS_DECALAGE_MAX);
    for _ in 0..pas {
        let voisin = if decalage > 0 {
            photo.suivante.as_ref()
        } else {
            photo.precedente.as_ref()
        };
        let Some(v) = voisin else { break };
        let Ok(suivante) = api.photo_par_id(client, &v.id) else {
            break;
        };
        photo = suivante;
    }
    photo
}

fn date_fichier() -> String {
    let [annee, mois, jour, ..] = horloge::maintenant();
    format!("{jour:02}-{mois:02}-{annee:04}")
}

fn date_heure_edition() -> String {
    let [annee, mois, jour, heure, minute, _] = horloge::maintenant();
    format!("{jour:02}/{mois:02}/{annee:04} · {heure:02}:{minute:02}")
}

fn nettoyer_nom_fichier(s: &str) -> String {
    let propre: String = s
        .trim()
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect();
    propre.chars().take(60).collect()
}

fn base_nom(nom: &str) -> &str {
    std::path::Path::new(nom)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("couche")
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Event, Modifiers, PointerButton, Pos2, RawInput, vec2};

    use super::*;

    fn clic(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn le_bandeau_d_attente_bloque_les_clics_dessous() {
        for (avec_bandeau, attendu) in [(false, 1), (true, 0)] {
            let contexte = Context::default();
            let mut clics = 0;
            let centre = pos2(400.0, 100.0);
            for evenements in [
                Vec::new(),
                Vec::new(),
                clic(centre, true),
                clic(centre, false),
            ] {
                let entree = RawInput {
                    events: evenements,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    ..RawInput::default()
                };
                let mut sortie = contexte.run_ui(entree, |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        let zone = ui.max_rect();
                        let reponse = ui.allocate_rect(zone, eframe::egui::Sense::click());
                        clics += u32::from(reponse.clicked());
                    });
                    if avec_bandeau {
                        dessiner_bandeau_attente(ui.ctx(), None, "Attente", true);
                    }
                });
                sortie.textures_delta.clear();
            }
            assert_eq!(clics, attendu, "bandeau : {avec_bandeau}");
        }
    }
}
