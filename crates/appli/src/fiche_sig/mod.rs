// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Orchestration des fiches PDF d'objets SIG : configuration, cadrage (« Cadrage automatique »,
//! « Vue actuelle », « Cadrage type »), capture de la photo et de la mini-carte, et génération PDF.

pub mod dialogue;
pub mod pdf;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use coeur::sig::attributs_fiche;
use coeur::sig::projection::{
    HAUTEUR_CARTE_FICHE, HAUTEUR_PHOTO_FICHE, LARGEUR_CARTE_FICHE, LARGEUR_PHOTO_FICHE,
    OrigineAltitude, altitudes_lues, boite_recadrage, cadrer_directions, directions_objet,
    lacet_moyen, origine_altitude,
};
use coeur::vue::normaliser_angle;
use eframe::egui::{
    Align2, Area, Color32, ColorImage, Context, Id, Modal, Order, Rect, RichText, UiKind, pos2,
};
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme;
use rfd::FileDialog;
use services::ClientWeb;
use services::fichier::ecrire_atomique;
use services::lieu::{Lieu, decrire_lieu, texte_pr};
use services::panoramax::{ApiPanoramax, Photo, distance_m};

use crate::capture::{decouper, rectangle_en_pixels};
use crate::carte::{Carte, Fond};
use crate::disposition::Disposition;
use crate::filtres::FiltrePhotos;
use crate::horloge;
use crate::mesure_hauteur::{hauteur_camera, hauteur_camera_connue};
use crate::photo::PhotoOuverte;
use crate::preparation::Preparations;
use crate::sig::SessionSig;

use self::dialogue::{ActionDialogue, DialogueFiche, ReponseCadrage, dessiner_cadre_cadrage};
use self::pdf::{FicheObjetPdf, MorceauLieu, encoder_fiches_pdf, encoder_jpeg_rgb};

const RAYON_PHOTO_OBJET_M: f64 = 100.0;
const DELAI_PHOTO_S: Duration = Duration::from_secs(12);
const DELAI_RENDU_S: Duration = Duration::from_secs(20);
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
    /// Photo attendue pour l'objet courant : la capture d'une autre serait fausse.
    id_photo: String,
    etape: EtapeObjet,
    fiches_pretes: Vec<FicheObjetPdf>,
    manques: Vec<String>,
    ecriture: Option<Tache<Result<usize, String>>>,
}

enum Etat {
    Inactif,
    Dialogue(DialogueFiche),
    PreparationCadrageType {
        ids: Vec<usize>,
        champs: Vec<String>,
        titre: String,
        tache: Option<Tache<Result<Option<Photo>, String>>>,
        photo_cible: Option<Box<Photo>>,
        debut: Instant,
    },
    RecadrageInteractif {
        mode_type: bool,
        ids: Vec<usize>,
        champs: Vec<String>,
        titre: String,
        photo_base_id: Option<String>,
        nom_premier: String,
    },
    ChoixFichier {
        ids: Vec<usize>,
        champs: Vec<String>,
        titre: String,
        nom_couche: String,
        mode: ModeCadrage,
        tache: Tache<Option<PathBuf>>,
    },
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
}

impl Default for SessionFichesSig {
    fn default() -> Self {
        Self {
            etat: Etat::Inactif,
            message: None,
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
        self.etat = Etat::Dialogue(DialogueFiche::plusieurs(c));
    }

    /// Fait avancer le dialogue, le cadrage interactif ou l'export PDF en cours.
    pub fn avancer(&mut self, app: ContexteFiches<'_>) -> Option<ActionFiches> {
        let mut action = None;
        let etat = std::mem::replace(&mut self.etat, Etat::Inactif);

        self.etat = match etat {
            Etat::Inactif => Etat::Inactif,
            Etat::Dialogue(mut dlg) => {
                if let Some(act) = dlg.afficher(app.ctx, app.photo.is_some()) {
                    if let Some(c) = app.sig.couche_mut() {
                        c.champs_fiche = dlg.champs.clone();
                    }
                    match act {
                        ActionDialogue::Annuler => Etat::Inactif,
                        ActionDialogue::CadrageAuto { ids, champs, titre } => self
                            .demarrer_choix_fichier(
                                app.ctx,
                                app.cadre,
                                app.sig,
                                ids,
                                champs,
                                titre,
                                ModeCadrage::Automatique,
                            ),
                        ActionDialogue::VueActuelle {
                            index_objet,
                            champs,
                            titre,
                        } => Etat::RecadrageInteractif {
                            mode_type: false,
                            ids: vec![index_objet],
                            champs,
                            titre,
                            photo_base_id: app.photo.as_ref().map(|p| p.fiche.id.clone()),
                            nom_premier: String::new(),
                        },
                        ActionDialogue::CadrageType { ids, champs, titre } => {
                            let premier = ids[0];
                            if let Some(c) = app.sig.couche()
                                && let Some(obj) = c.couche.objets.get(premier)
                                && let Some(sommet) = obj.premier_sommet()
                            {
                                let id_recalage = obj.recalages.keys().next().cloned();
                                let client = Arc::clone(app.client);
                                let api = app.api.clone();
                                let filtre = app.filtre.clone();
                                let pos = sommet.lon_lat();
                                let tache = Tache::lancer(app.ctx, move || {
                                    trouver_photo_objet(
                                        &client,
                                        &api,
                                        &filtre,
                                        pos,
                                        id_recalage.as_deref(),
                                        None,
                                    )
                                });
                                Etat::PreparationCadrageType {
                                    ids,
                                    champs,
                                    titre,
                                    tache: Some(tache),
                                    photo_cible: None,
                                    debut: Instant::now(),
                                }
                            } else {
                                self.message = Some(
                                    "Impossible de préparer le cadrage type : objet invalide."
                                        .to_owned(),
                                );
                                Etat::Inactif
                            }
                        }
                    }
                } else {
                    Etat::Dialogue(dlg)
                }
            }
            Etat::PreparationCadrageType {
                ids,
                champs,
                titre,
                mut tache,
                mut photo_cible,
                debut,
            } => {
                let mut annule_ou_erreur = false;
                if let Some(t) = &mut tache
                    && let Some(res) = t.relever()
                {
                    tache = None;
                    match res {
                        Ok(Some(p)) => {
                            if app.photo.as_ref().is_none_or(|cur| cur.fiche.id != p.id) {
                                action = Some(ActionFiches::OuvrirPhoto(p.clone()));
                            }
                            photo_cible = Some(Box::new(p));
                        }
                        Ok(None) => {
                            self.message = Some(
                                "Cadrage type impossible : aucune photo près du premier objet."
                                    .to_owned(),
                            );
                            annule_ou_erreur = true;
                        }
                        Err(e) => {
                            self.message = Some(format!("Cadrage type impossible : {e}"));
                            annule_ou_erreur = true;
                        }
                    }
                }
                if annule_ou_erreur {
                    Etat::Inactif
                } else if let Some(cible) = &photo_cible
                    && let Some(photo) = app.photo
                    && photo.fiche.id == cible.id
                    && let Some(c) = app.sig.couche()
                    && let Some(obj) = c.couche.objets.get(ids[0])
                {
                    let dirs = directions_objet(
                        obj,
                        &photo.fiche.id,
                        photo.fiche.position,
                        photo.fiche.cap_de_mesure().unwrap_or(0.0),
                        hauteur_camera(app.preparations, &photo.fiche),
                        app.preparations.calage(),
                        &c.altitudes_sol,
                    );
                    let rapport = app
                        .zone_photo
                        .map_or(1.5, |z| f64::from(z.width() / z.height().max(1.0)));
                    if let Some(vue) = cadrer_directions(&dirs, rapport) {
                        photo.vue = vue;
                    }
                    let nom_premier = obj.nom_affichage(ids[0]);
                    Etat::RecadrageInteractif {
                        mode_type: true,
                        ids,
                        champs,
                        titre,
                        photo_base_id: Some(cible.id.clone()),
                        nom_premier,
                    }
                } else if debut.elapsed() > DELAI_PHOTO_S {
                    self.message =
                        Some("Cadrage type impossible : photo trop longue à ouvrir.".to_owned());
                    Etat::Inactif
                } else if dessiner_bandeau_attente(
                    app.ctx,
                    app.zone_photo,
                    "Ouverture du premier objet…",
                    true,
                ) {
                    self.message = Some("Cadrage type annulé.".to_owned());
                    Etat::Inactif
                } else {
                    Etat::PreparationCadrageType {
                        ids,
                        champs,
                        titre,
                        tache,
                        photo_cible,
                        debut,
                    }
                }
            }
            Etat::RecadrageInteractif {
                mode_type,
                ids,
                champs,
                titre,
                photo_base_id,
                nom_premier,
            } => {
                let zone_carte = if app.disposition == Disposition::Detachee {
                    None
                } else {
                    app.carte.derniere_zone()
                };
                let (libelle_photo, consigne) = if mode_type {
                    (
                        format!("Cadrage type (objet {nom_premier})"),
                        "Réglez le zoom et la hauteur de vue (molette, glisser), changez de photo dans la séquence si besoin ; repris pour tous les objets. Puis « Valider le cadrage » (Échap pour annuler).".to_owned(),
                    )
                } else {
                    (
                        "Cadre de la fiche (vue actuelle)".to_owned(),
                        "Recadrez la vue dans la visionneuse et la mini-carte (glisser, molette) ; seul l'intérieur des cadres sera repris. Puis « Valider le cadrage » (Échap pour annuler).".to_owned(),
                    )
                };
                match dessiner_cadre_cadrage(
                    app.ctx,
                    app.zone_photo,
                    zone_carte,
                    &libelle_photo,
                    &consigne,
                ) {
                    Some(ReponseCadrage::Annuler) => {
                        self.message = Some("Fiche annulée.".to_owned());
                        Etat::Inactif
                    }
                    Some(ReponseCadrage::Valider) => {
                        let mode = if mode_type {
                            let Some(photo) = app.photo.as_deref() else {
                                self.message = Some("Aucune photo affichée.".to_owned());
                                return action;
                            };
                            let dirs = app
                                .sig
                                .couche()
                                .and_then(|c| c.couche.objets.get(ids[0]).map(|o| (c, o)))
                                .map(|(c, obj)| {
                                    directions_objet(
                                        obj,
                                        &photo.fiche.id,
                                        photo.fiche.position,
                                        photo.fiche.cap_de_mesure().unwrap_or(0.0),
                                        hauteur_camera(app.preparations, &photo.fiche),
                                        app.preparations.calage(),
                                        &c.altitudes_sol,
                                    )
                                })
                                .unwrap_or_default();
                            let delta_lacet = lacet_moyen(&dirs)
                                .map_or(0.0, |m| normaliser_angle(photo.vue.lacet - m));
                            let carte_type = if app.disposition != Disposition::Detachee {
                                app.sig
                                    .couche()
                                    .and_then(|c| c.couche.objets.get(ids[0]))
                                    .and_then(|o| o.premier_sommet())
                                    .and_then(|s| {
                                        let zone = app.carte.derniere_zone()?;
                                        let pt = app.carte.projet_ecran(s.lon_lat())?;
                                        let (_, zoom) = app.carte.vue_actuelle();
                                        Some(CadrageCarteType {
                                            zoom,
                                            decalage_px: (
                                                pt.x - zone.center().x,
                                                pt.y - zone.center().y,
                                            ),
                                        })
                                    })
                            } else {
                                None
                            };
                            ModeCadrage::Type(CadrageType {
                                tangage: photo.vue.tangage,
                                champ_vertical: photo.vue.champ_vertical,
                                delta_lacet,
                                photo_choisie_id: Some(photo.fiche.id.clone()),
                                photo_base_id,
                                carte: carte_type,
                            })
                        } else {
                            ModeCadrage::VueActuelle
                        };
                        self.demarrer_choix_fichier(
                            app.ctx, app.cadre, app.sig, ids, champs, titre, mode,
                        )
                    }
                    None => Etat::RecadrageInteractif {
                        mode_type,
                        ids,
                        champs,
                        titre,
                        photo_base_id,
                        nom_premier,
                    },
                }
            }
            Etat::ChoixFichier {
                ids,
                champs,
                titre,
                nom_couche,
                mode,
                mut tache,
            } => {
                if let Some(opt_chemin) = tache.relever() {
                    if let Some(mut chemin) = opt_chemin {
                        if chemin.extension().is_none() {
                            chemin.set_extension("pdf");
                        }
                        let propre_photo = ids.len() > 1 || matches!(mode, ModeCadrage::Type(_));
                        let vue_carte_initiale = app.carte.vue_actuelle();
                        let premier_id = ids[0];
                        let tache_res = self.lancer_resolution_objet(
                            &app,
                            premier_id,
                            propre_photo,
                            None,
                            None,
                            &mode,
                        );
                        Etat::ExportEnCours(Box::new(LotExport {
                            ids,
                            index_courant: 0,
                            champs,
                            titre,
                            nom_couche,
                            mode,
                            propre_photo,
                            chemin,
                            vue_carte_initiale,
                            sequence_commune: None,
                            decalage_rang: None,
                            id_photo: String::new(),
                            etape: EtapeObjet::ResoudrePhoto(tache_res),
                            fiches_pretes: Vec::new(),
                            manques: Vec::new(),
                            ecriture: None,
                        }))
                    } else {
                        Etat::Inactif
                    }
                } else if !tache.en_cours() {
                    self.message = Some("Le choix du fichier s'est interrompu.".to_owned());
                    Etat::Inactif
                } else {
                    // La vue choisie ne doit plus bouger d'ici la capture.
                    dessiner_bandeau_attente(
                        app.ctx,
                        app.zone_photo,
                        "Choix du fichier PDF…",
                        false,
                    );
                    Etat::ChoixFichier {
                        ids,
                        champs,
                        titre,
                        nom_couche,
                        mode,
                        tache,
                    }
                }
            }
            Etat::ExportEnCours(mut lot) => {
                let (termine, act) = self.avancer_lot(&mut lot, app);
                if act.is_some() {
                    action = act;
                }
                if termine {
                    Etat::Inactif
                } else {
                    Etat::ExportEnCours(lot)
                }
            }
        };
        action
    }

    #[allow(clippy::too_many_arguments)]
    fn demarrer_choix_fichier(
        &mut self,
        ctx: &Context,
        cadre: &eframe::Frame,
        sig: &SessionSig,
        ids: Vec<usize>,
        champs: Vec<String>,
        titre: String,
        mode: ModeCadrage,
    ) -> Etat {
        let Some(c) = sig.couche() else {
            return Etat::Inactif;
        };
        let nom_couche = c.nom.clone();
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
        let mut dialogue = FileDialog::new()
            .set_title("Enregistrer la fiche PDF")
            .set_file_name(&nom_propose)
            .add_filter("Document PDF", &["pdf"])
            .set_parent(cadre);
        if let Some(dossier) = dirs::document_dir().or_else(dirs::home_dir) {
            dialogue = dialogue.set_directory(dossier);
        }
        let tache = Tache::lancer(ctx, move || dialogue.save_file());
        Etat::ChoixFichier {
            ids,
            champs,
            titre,
            nom_couche,
            mode,
            tache,
        }
    }

    fn lancer_resolution_objet(
        &self,
        app: &ContexteFiches<'_>,
        index_objet: usize,
        propre_photo: bool,
        sequence_commune: Option<String>,
        decalage_rang: Option<i32>,
        mode: &ModeCadrage,
    ) -> Tache<Result<ResolutionObjet, String>> {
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
            }

            let id_recalage = obj.recalages.keys().next().cloned();
            let photo_proximite = (!propre_photo)
                .then_some(photo_affichee.as_ref())
                .flatten()
                .filter(|p| distance_m(p.position, sommet.lon_lat()) <= RAYON_PHOTO_OBJET_M)
                .cloned();

            let mut photo_trouvee = if seq_ret.is_some() {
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

            if dec_ret != 0
                && let Some(p) = photo_trouvee.take()
            {
                photo_trouvee = Some(decaler_photo_sequence(&client, &api, p, dec_ret));
            }

            let lieu = photo_trouvee.as_ref().and_then(|p| {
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

    fn avancer_lot(
        &mut self,
        lot: &mut LotExport,
        mut app: ContexteFiches<'_>,
    ) -> (bool, Option<ActionFiches>) {
        let mut action = None;

        if let Some(tache) = &mut lot.ecriture {
            if let Some(res) = tache.relever() {
                match res {
                    Ok(nb) => {
                        let nom = lot
                            .chemin
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("fiche.pdf");
                        let suffixe = if lot.manques.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " ({} sans fiche : {})",
                                lot.manques.len(),
                                lot.manques.join(", ")
                            )
                        };
                        self.message = Some(format!(
                            "{} fiche{} enregistrée{} : {nom}{suffixe}",
                            nb,
                            if nb > 1 { "s" } else { "" },
                            if nb > 1 { "s" } else { "" },
                        ));
                    }
                    Err(e) => {
                        self.message = Some(format!("Fiche PDF impossible : {e}"));
                    }
                }
                return (true, None);
            }
            if !tache.en_cours() {
                self.message = Some("Fiche PDF impossible : écriture interrompue.".to_owned());
                return (true, None);
            }
            dessiner_bandeau_attente(app.ctx, app.zone_photo, "Écriture du PDF…", false);
            return (false, None);
        }

        let id_courant = lot.ids[lot.index_courant];
        let total = lot.ids.len();
        let nom_objet = app
            .sig
            .couche()
            .and_then(|c| {
                c.couche
                    .objets
                    .get(id_courant)
                    .map(|o| o.nom_affichage(id_courant))
            })
            .unwrap_or_else(|| (id_courant + 1).to_string());

        let photo_remplacee = matches!(
            lot.etape,
            EtapeObjet::AttendreRendu { .. } | EtapeObjet::AttendreCapture { .. }
        ) && app
            .photo
            .as_ref()
            .is_none_or(|p| p.fiche.id != lot.id_photo);
        if photo_remplacee {
            lot.manques
                .push(format!("{nom_objet} (photo changée pendant l'export)"));
            return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
        }

        let mut prochaine_etape = None;

        match &mut lot.etape {
            EtapeObjet::ResoudrePhoto(tache) => {
                if let Some(res) = tache.relever() {
                    match res {
                        Ok(r) => {
                            if lot.sequence_commune.is_none() {
                                lot.sequence_commune = r.sequence_commune;
                            }
                            if lot.decalage_rang.is_none() {
                                lot.decalage_rang = Some(r.decalage_rang);
                            }
                            if let Some(photo_cible) = r.photo {
                                if app
                                    .photo
                                    .as_ref()
                                    .is_none_or(|p| p.fiche.id != photo_cible.id)
                                {
                                    action = Some(ActionFiches::OuvrirPhoto(photo_cible.clone()));
                                }
                                app.sig.actualiser_altitudes(
                                    app.ctx,
                                    app.client,
                                    &[photo_cible.position],
                                );
                                lot.id_photo = photo_cible.id.clone();
                                prochaine_etape = Some(EtapeObjet::AttendrePhotoEtCadrer {
                                    debut: Instant::now(),
                                    photo_cible: Box::new(photo_cible),
                                    lieu: r.lieu,
                                });
                            } else {
                                lot.manques.push(nom_objet.clone());
                                return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                            }
                        }
                        Err(e) => {
                            lot.manques.push(format!("{nom_objet} ({e})"));
                            return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                        }
                    }
                }
                if dessiner_bandeau_attente(
                    app.ctx,
                    app.zone_photo,
                    &format!(
                        "Objet {nom_objet} ({}/{total}) : recherche de la photo…",
                        lot.index_courant + 1
                    ),
                    true,
                ) {
                    let (pos_init, zoom_init) = lot.vue_carte_initiale;
                    app.carte.centrer_sur(pos_init, zoom_init);
                    self.message = Some("Export PDF annulé.".to_owned());
                    return (true, None);
                }
            }
            EtapeObjet::AttendrePhotoEtCadrer {
                debut,
                photo_cible,
                lieu,
            } => {
                let ouverte = app
                    .photo
                    .as_ref()
                    .is_some_and(|p| p.fiche.id == photo_cible.id);
                let sol_lu = app.sig.couche().is_none_or(|c| {
                    c.couche.objets.get(id_courant).is_none_or(|objet| {
                        altitudes_lues(objet, photo_cible.position, &c.altitudes_sol)
                    })
                });
                let pretend = ouverte && (sol_lu || debut.elapsed() >= DELAI_ALTITUDES_S);
                if pretend {
                    let photo = app.photo.as_deref_mut().expect("ouverte");
                    if let Some(c) = app.sig.couche()
                        && let Some(obj) = c.couche.objets.get(id_courant)
                    {
                        let hauteur_cam = hauteur_camera(app.preparations, &photo.fiche);
                        let dirs = directions_objet(
                            obj,
                            &photo.fiche.id,
                            photo.fiche.position,
                            photo.fiche.cap_de_mesure().unwrap_or(0.0),
                            hauteur_cam,
                            app.preparations.calage(),
                            &c.altitudes_sol,
                        );
                        let rapport = app
                            .zone_photo
                            .map_or(1.5, |z| f64::from(z.width() / z.height().max(1.0)));

                        match &lot.mode {
                            ModeCadrage::Automatique => {
                                if let Some(vue) = cadrer_directions(&dirs, rapport) {
                                    photo.vue = vue;
                                }
                                if let Some(sommet) = obj.premier_sommet() {
                                    let milieu = LonLat {
                                        lon: 0.5 * (photo.fiche.position.lon + sommet.lon),
                                        lat: 0.5 * (photo.fiche.position.lat + sommet.lat),
                                    };
                                    let (_, zoom_cur) = app.carte.vue_actuelle();
                                    app.carte.centrer_sur(milieu, zoom_cur.max(15.0));
                                }
                            }
                            ModeCadrage::Type(ct) => {
                                if let Some(lacet) = lacet_moyen(&dirs) {
                                    photo.vue.lacet = normaliser_angle(lacet + ct.delta_lacet);
                                    photo.vue.tangage = ct.tangage;
                                    photo.vue.champ_vertical = ct.champ_vertical;
                                }
                                if let Some(carte_ct) = &ct.carte
                                    && let Some(sommet) = obj.premier_sommet()
                                {
                                    app.carte.centrer_avec_decalage(
                                        sommet.lon_lat(),
                                        carte_ct.zoom,
                                        carte_ct.decalage_px,
                                    );
                                }
                            }
                            ModeCadrage::VueActuelle => {}
                        }
                    }
                    app.ctx.request_repaint();
                    prochaine_etape = Some(EtapeObjet::AttendreRendu {
                        debut: Instant::now(),
                        frames_vues: 0,
                        images_propres: 0,
                        lieu: lieu.take(),
                    });
                } else if debut.elapsed() >= DELAI_PHOTO_S {
                    lot.manques.push(format!("{nom_objet} (photo non ouverte)"));
                    return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                } else {
                    app.ctx.request_repaint_after(Duration::from_millis(100));
                    if dessiner_bandeau_attente(
                        app.ctx,
                        app.zone_photo,
                        &format!(
                            "Objet {nom_objet} ({}/{total}) : ouverture de la photo…",
                            lot.index_courant + 1
                        ),
                        true,
                    ) {
                        let (pos_init, zoom_init) = lot.vue_carte_initiale;
                        app.carte.centrer_sur(pos_init, zoom_init);
                        self.message = Some("Export PDF annulé.".to_owned());
                        return (true, None);
                    }
                }
            }
            EtapeObjet::AttendreRendu {
                debut,
                frames_vues,
                images_propres,
                lieu,
            } => {
                *frames_vues = frames_vues.saturating_add(1);
                if app.photo.as_ref().is_some_and(|p| p.erreur.is_some()) {
                    lot.manques
                        .push(format!("{nom_objet} (image indisponible)"));
                    return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                }
                let photo_prete = app.photo.as_ref().is_some_and(|p| {
                    !p.en_chargement() && !p.hd_en_cours() && !p.envois_en_attente()
                });
                let carte_prete = app.disposition == Disposition::Detachee || !app.carte.en_cours();
                let delai_passe = debut.elapsed() >= DELAI_RENDU_S;
                if *images_propres == 0 && delai_passe && !photo_prete {
                    lot.manques.push(format!(
                        "{nom_objet} (photo incomplète après {} s)",
                        DELAI_RENDU_S.as_secs()
                    ));
                    return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                }
                // Une carte incomplète n'empêche pas la fiche, une photo incomplète si.
                if *images_propres > 0
                    || (*frames_vues >= 2 && photo_prete && carte_prete)
                    || delai_passe
                {
                    *images_propres = images_propres.saturating_add(1);
                    app.ctx.request_repaint();
                    if *images_propres >= 2 {
                        let (tx, rx) = channel();
                        let ctx = app.ctx.clone();
                        app.ctx.request_screenshot(move |img| {
                            let _ = tx.send(img);
                            ctx.request_repaint();
                        });
                        prochaine_etape = Some(EtapeObjet::AttendreCapture {
                            debut: Instant::now(),
                            reception: rx,
                            lieu: lieu.take(),
                        });
                    }
                } else {
                    app.ctx.request_repaint_after(Duration::from_millis(100));
                    if dessiner_bandeau_attente(
                        app.ctx,
                        app.zone_photo,
                        &format!(
                            "Objet {nom_objet} ({}/{total}) : chargement de l'image…",
                            lot.index_courant + 1
                        ),
                        true,
                    ) {
                        let (pos_init, zoom_init) = lot.vue_carte_initiale;
                        app.carte.centrer_sur(pos_init, zoom_init);
                        self.message = Some("Export PDF annulé.".to_owned());
                        return (true, None);
                    }
                }
            }
            EtapeObjet::AttendreCapture {
                debut,
                reception,
                lieu,
            } => match reception.try_recv() {
                Ok(img) => {
                    let lieu_capture = lieu.take();
                    let champs = lot.champs.clone();
                    let titre = lot.titre.clone();
                    let nom_couche = lot.nom_couche.clone();
                    let mode = lot.mode.clone();
                    let nb_ids = lot.ids.len();
                    match construire_fiche_depuis_capture(
                        &img,
                        &champs,
                        &titre,
                        &nom_couche,
                        &mode,
                        nb_ids,
                        id_courant,
                        lieu_capture.as_ref(),
                        &app,
                    ) {
                        Ok(fiche) => lot.fiches_pretes.push(fiche),
                        Err(e) => lot.manques.push(format!("{nom_objet} ({e})")),
                    }
                    return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                }
                Err(TryRecvError::Empty) if debut.elapsed() < DELAI_CAPTURE_S => {
                    app.ctx.request_repaint_after(Duration::from_millis(50));
                }
                Err(_) => {
                    lot.manques.push(format!("{nom_objet} (capture expirée)"));
                    return (self.passer_au_suivant_ou_ecrire(lot, &mut app), action);
                }
            },
        }

        if let Some(etape) = prochaine_etape {
            lot.etape = etape;
        }
        (false, action)
    }

    fn passer_au_suivant_ou_ecrire(
        &mut self,
        lot: &mut LotExport,
        app: &mut ContexteFiches<'_>,
    ) -> bool {
        if lot.index_courant + 1 < lot.ids.len() {
            lot.index_courant += 1;
            let suivant = lot.ids[lot.index_courant];
            let tache = self.lancer_resolution_objet(
                app,
                suivant,
                lot.propre_photo,
                lot.sequence_commune.clone(),
                lot.decalage_rang,
                &lot.mode,
            );
            lot.etape = EtapeObjet::ResoudrePhoto(tache);
            return false;
        }

        // Restauration de la carte initiale.
        let (pos_init, zoom_init) = lot.vue_carte_initiale;
        app.carte.centrer_sur(pos_init, zoom_init);

        if lot.fiches_pretes.is_empty() {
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

        let fiches = std::mem::take(&mut lot.fiches_pretes);
        let nb = fiches.len();
        let titre_doc = if nb == 1 {
            format!("Fiche {} — Visura", fiches[0].nom_objet)
        } else {
            format!("{} : fiches de {nb} objets — Visura", lot.titre)
        };
        let chemin = lot.chemin.clone();
        lot.ecriture = Some(Tache::lancer(app.ctx, move || {
            let octets = encoder_fiches_pdf(&fiches, &titre_doc)?;
            ecrire_atomique(&chemin, &octets)?;
            Ok(nb)
        }));
        false
    }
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
    Modal::new(Id::unique("bandeau_fiche_sig"))
        .area(area)
        .backdrop_color(Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(texte).color(theme::COULEUR_ACCENT));
                annulable && ui.button("Annuler").clicked()
            })
            .inner
        })
        .inner
}

#[allow(clippy::too_many_arguments)]
fn construire_fiche_depuis_capture(
    img: &ColorImage,
    champs: &[String],
    titre: &str,
    nom_couche: &str,
    mode: &ModeCadrage,
    nb_ids: usize,
    index_objet: usize,
    lieu: Option<&Lieu>,
    app: &ContexteFiches<'_>,
) -> Result<FicheObjetPdf, String> {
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
        let hauteur_cam = hauteur_camera(app.preparations, &photo.fiche);
        let dirs = directions_objet(
            objet,
            &photo.fiche.id,
            photo.fiche.position,
            photo.fiche.cap_de_mesure().unwrap_or(0.0),
            hauteur_cam,
            app.preparations.calage(),
            &c.altitudes_sol,
        );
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
    let photo_jpeg = encoder_jpeg_rgb(cw, ch, &rgba_vers_rgb(&rgba_photo))?;

    let carte_jpeg = if app.disposition != Disposition::Detachee
        && let Some(zone_carte) = app.carte.derniere_zone()
        && let Some(rect_carte_px) =
            rectangle_en_pixels(zone_carte, ppp, [img.width(), img.height()])
        && let Some((mx, my, mw, mh)) = boite_recadrage(
            rect_carte_px[2] as u32,
            rect_carte_px[3] as u32,
            LARGEUR_CARTE_FICHE / HAUTEUR_CARTE_FICHE,
            Some(LARGEUR_CARTE_FICHE * f64::from(ppp)),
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
        encoder_jpeg_rgb(mw, mh, &rgba_vers_rgb(&rgba_carte)).ok()
    } else {
        None
    };

    let nom_objet = objet.nom_affichage(index_objet);
    let titre_base = if titre.is_empty() {
        nom_couche.to_owned()
    } else {
        titre.to_owned()
    };
    let sous_titre = if nb_ids > 1 {
        format!("Fiche d'objet — {titre_base}, objet {nom_objet}")
    } else {
        format!("Fiche d'objet — {titre_base}")
    };

    let sommet = objet
        .premier_sommet()
        .map_or(photo.fiche.position, |p| p.lon_lat());
    let position_texte = format!(
        "Objet {nom_objet} : {}° N · {}° E",
        format!("{:.5}", sommet.lat).replace('.', ","),
        format!("{:.5}", sommet.lon).replace('.', ",")
    );

    let attributs = attributs_fiche(objet, champs, &c.style);
    let mut methode_precision = vec![mention_hauteur_camera(app.preparations, &photo.fiche)];
    if objet.recalages.contains_key(&photo.fiche.id) {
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
        photo.fiche.date.as_deref(),
        photo.fiche.licence.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");

    let site = app.api.site().trim_end_matches('/');
    let lien_photo = format!("{site}/#focus=pic&pic={}", photo.fiche.id);

    Ok(FicheObjetPdf {
        nom_objet,
        sous_titre,
        date_edition: date_heure_edition(),
        lieu: morceaux_du_lieu(lieu),
        position_texte,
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

fn morceaux_du_lieu(lieu: Option<&Lieu>) -> Vec<MorceauLieu> {
    let Some(lieu) = lieu else {
        return vec![MorceauLieu {
            texte: "Lieu inconnu".to_owned(),
            gras: false,
        }];
    };
    let elements: Vec<(String, bool)> = [
        lieu.voie.clone().map(|v| (v, true)),
        lieu.pr.map(|(n, d)| (texte_pr(n, d), false)),
        lieu.rue.clone().map(|r| (r, false)),
        lieu.veloroute.clone().map(|v| (v, false)),
        lieu.ecluse.clone().map(|e| (e, false)),
        lieu.lieudit.clone().map(|l| (l, false)),
        lieu.commune.clone().map(|c| (c, true)),
    ]
    .into_iter()
    .flatten()
    .collect();

    if elements.is_empty() {
        return vec![MorceauLieu {
            texte: "Lieu inconnu".to_owned(),
            gras: false,
        }];
    }
    let mut morceaux = Vec::new();
    for (i, (texte, gras)) in elements.into_iter().enumerate() {
        if i > 0 {
            morceaux.push(MorceauLieu {
                texte: " – ".to_owned(),
                gras: false,
            });
        }
        morceaux.push(MorceauLieu { texte, gras });
    }
    morceaux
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
    let mut candidats = api.photos_autour(client, position, RAYON_PHOTO_OBJET_M, sequence, 50)?;
    candidats.retain(|p| filtre.accepte_photo(p));
    candidats.sort_by(|a, b| {
        distance_m(a.position, position).total_cmp(&distance_m(b.position, position))
    });
    if let Some(p) = candidats.into_iter().next() {
        return Ok(Some(p));
    }
    if sequence.is_some() {
        let mut repli = api.photos_autour(client, position, RAYON_PHOTO_OBJET_M, None, 50)?;
        repli.retain(|p| filtre.accepte_photo(p));
        repli.sort_by(|a, b| {
            distance_m(a.position, position).total_cmp(&distance_m(b.position, position))
        });
        return Ok(repli.into_iter().next());
    }
    Ok(None)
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
