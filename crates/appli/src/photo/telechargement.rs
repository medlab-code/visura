// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Téléchargement et décodage des images d'une photo (SD, HD entière, tuiles HD) sur quelques fils. Les dernières
//! restent en mémoire (`memoire_images`), rien n'est écrit sur disque. Chaque demande remplace la file : ce qui ne concerne
//! plus la photo ou la vue courante est abandonné avant de partir (un téléchargement déjà commencé va à son terme, son
//! résultat est ignoré).

use std::collections::{HashSet, VecDeque};
use std::io::Cursor;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eframe::egui::Context;
use image::ImageDecoder;
use image::codecs::jpeg::JpegDecoder;
use services::ClientWeb;
use services::panoramax::octets;

use crate::photo::memoire_images::MemoireImages;
use crate::photo::rendu_photo::Image;

const FILS: usize = 4;
/// Pixels au plus d'une image décodée (8192 × 8192, la plus grande HD entière affichée) : au-delà, on ne décode pas.
const PIXELS_MAX: u64 = 8192 * 8192;

/// Lit les octets de l'image d'une adresse, de la mémoire ou du réseau ; à appeler hors du fil de l'interface.
pub type LireUneImage = Arc<dyn Fn(&str) -> Result<Arc<Vec<u8>>, String> + Send + Sync>;

/// Côté d'une photo voisine de la photo affichée, dans le sens de la séquence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cote {
    Precedente,
    Suivante,
}

/// Ce que contient un téléchargement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Contenu {
    Sd,
    HdEntiere,
    /// Tuile HD (colonne, ligne) de la photo affichée.
    Tuile(u32, u32),
    /// Tuile HD (colonne, ligne) d'une photo voisine, pour la vue du dessus (« Véhicule masqué »).
    TuileVoisine(Cote, u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Demande {
    pub contenu: Contenu,
    pub url: String,
}

pub struct Resultat {
    /// Photo à laquelle appartient le résultat (voir [`Telechargeur::demander`]).
    pub generation: u64,
    pub contenu: Contenu,
    pub image: Result<Image, String>,
}

#[derive(Default)]
struct Etat {
    generation: u64,
    file: VecDeque<Demande>,
    /// Téléchargements commencés : (génération, contenu).
    en_vol: HashSet<(u64, Contenu)>,
    /// Adresses à garder en mémoire pour la photo d'après, quand la file est vide.
    d_avance: VecDeque<String>,
    /// Adresses déjà mises dans `d_avance` pour cette photo : un échec n'est pas retenté.
    d_avance_vues: HashSet<String>,
    arret: bool,
}

/// Travail d'un fil.
#[derive(Debug, PartialEq)]
enum Travail {
    /// Image à rendre, et la génération qui la demande.
    Rendre(u64, Demande),
    /// Adresse à garder en mémoire, sans la décoder.
    Garder(String),
}

impl Etat {
    /// Remplace la file par `demandes` (sans celles déjà en cours dans la même génération). Vrai si la génération ou
    /// la file ont changé : sinon il n'y a rien de nouveau pour les fils.
    fn remplacer_file(&mut self, generation: u64, demandes: Vec<Demande>) -> bool {
        let en_vol = &self.en_vol;
        let nouvelle: VecDeque<Demande> = demandes
            .into_iter()
            .filter(|d| !en_vol.contains(&(generation, d.contenu)))
            .collect();
        let change = generation != self.generation || nouvelle != self.file;
        if generation != self.generation {
            self.d_avance.clear();
            self.d_avance_vues.clear();
        }
        self.generation = generation;
        self.file = nouvelle;
        change
    }

    /// Ajoute les `adresses` pas encore vues pour cette photo. Vrai s'il y en a.
    fn ajouter_d_avance(&mut self, adresses: Vec<String>) -> bool {
        let avant = self.d_avance.len();
        for adresse in adresses {
            if self.d_avance_vues.insert(adresse.clone()) {
                self.d_avance.push_back(adresse);
            }
        }
        self.d_avance.len() > avant
    }

    /// Prend le travail le plus urgent : dans la file, d'abord une image `en_memoire`, qui n'a pas à attendre le réseau ;
    /// la file vide, ce qui se garde d'avance.
    fn prendre(&mut self, en_memoire: impl Fn(&str) -> bool) -> Option<Travail> {
        let rang = self.file.iter().position(|d| en_memoire(&d.url));
        if let Some(demande) = self.file.remove(rang.unwrap_or(0)) {
            self.en_vol.insert((self.generation, demande.contenu));
            return Some(Travail::Rendre(self.generation, demande));
        }
        self.d_avance.pop_front().map(Travail::Garder)
    }
}

/// Attente entre l'arrivée d'une tuile et le dessin suivant : les tuiles arrivent par dizaines à chaque photo, et chacune
/// ferait sinon redessiner toute la fenêtre, ce que ne suit pas une petite carte graphique. Valeur de départ, à ajuster à
/// l'essai.
pub const REGROUPEMENT: Duration = Duration::from_millis(40);

/// Une photo entière se montre tout de suite ; une tuile attend celles qui la suivent de près.
fn attente_avant_dessin(contenu: Contenu) -> Duration {
    match contenu {
        Contenu::Sd | Contenu::HdEntiere => Duration::ZERO,
        Contenu::Tuile(..) | Contenu::TuileVoisine(..) => REGROUPEMENT,
    }
}

struct Partage {
    etat: Mutex<Etat>,
    reveil: Condvar,
    client: Arc<ClientWeb>,
    contexte: Context,
    memoire: Mutex<MemoireImages>,
}

fn verrouiller<T>(verrou: &Mutex<T>) -> MutexGuard<'_, T> {
    verrou.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Telechargeur {
    partage: Arc<Partage>,
    reception: Receiver<Resultat>,
}

impl Telechargeur {
    pub fn new(client: Arc<ClientWeb>, contexte: Context) -> Self {
        let (envoi, reception) = channel();
        let partage = Arc::new(Partage {
            etat: Mutex::new(Etat::default()),
            reveil: Condvar::new(),
            client,
            contexte,
            memoire: Mutex::default(),
        });
        for _ in 0..FILS {
            let partage = Arc::clone(&partage);
            let envoi = envoi.clone();
            std::thread::spawn(move || partage.boucle(envoi));
        }
        Self { partage, reception }
    }

    /// Remplace la file par `demandes`, de la plus urgente à la moins urgente. Un changement de `generation` (une
    /// nouvelle photo) écarte aussi les téléchargements en cours : leurs résultats ne seront pas rendus. Ce qui est
    /// déjà en cours dans la même génération n'est pas redemandé.
    pub fn demander(&self, generation: u64, demandes: Vec<Demande>) {
        let change = verrouiller(&self.partage.etat).remplacer_file(generation, demandes);
        if change {
            self.partage.reveil.notify_all();
        }
    }

    /// Télécharge les images de ces `adresses` une fois la file vide, et les garde en mémoire pour la photo d'après. À
    /// appeler après [`Telechargeur::demander`] : un changement de photo abandonne celles qui ne sont pas parties.
    pub fn garder_d_avance(&self, adresses: Vec<String>) {
        let ajoutees = verrouiller(&self.partage.etat).ajouter_d_avance(adresses);
        if ajoutees {
            self.partage.reveil.notify_all();
        }
    }

    /// De quoi lire une image (et la garder en mémoire) depuis un autre fil.
    pub fn lecteur(&self) -> LireUneImage {
        let partage = Arc::clone(&self.partage);
        Arc::new(move |url| partage.octets(url))
    }

    /// Résultats arrivés depuis le dernier appel.
    pub fn relever(&self) -> Vec<Resultat> {
        self.reception.try_iter().collect()
    }
}

impl Drop for Telechargeur {
    fn drop(&mut self) {
        verrouiller(&self.partage.etat).arret = true;
        self.partage.reveil.notify_all();
    }
}

impl Partage {
    /// Octets de l'image de l'adresse `url`, de la mémoire si elle y est encore, même si la photo qui la demandait a été
    /// quittée avant son arrivée.
    fn octets(&self, url: &str) -> Result<Arc<Vec<u8>>, String> {
        if let Some(gardee) = verrouiller(&self.memoire).lire(url) {
            return Ok(gardee);
        }
        let recue = Arc::new(octets(&self.client, url)?);
        verrouiller(&self.memoire).garder(url.to_owned(), Arc::clone(&recue));
        Ok(recue)
    }

    fn boucle(&self, envoi: Sender<Resultat>) {
        loop {
            let travail = {
                let mut etat = verrouiller(&self.etat);
                loop {
                    if etat.arret {
                        return;
                    }
                    let travail = {
                        let memoire = verrouiller(&self.memoire);
                        etat.prendre(|url| memoire.contient(url))
                    };
                    if let Some(travail) = travail {
                        break travail;
                    }
                    etat = self
                        .reveil
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            match travail {
                Travail::Rendre(generation, demande) => self.rendre(&envoi, generation, &demande),
                // Un échec ne se signale pas : la tuile sera redemandée si elle sert.
                Travail::Garder(adresse) => {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        drop(self.octets(&adresse));
                    }));
                }
            }
        }
    }

    /// Télécharge et décode l'image demandée, puis la rend si la photo n'a pas changé entre-temps.
    fn rendre(&self, envoi: &Sender<Resultat>, generation: u64, demande: &Demande) {
        let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let octets = self.octets(&demande.url)?;
            // Évite de décoder une image dont la photo a déjà été quittée.
            if verrouiller(&self.etat).generation != generation {
                return Ok(None);
            }
            decoder(&octets, demande.contenu).map(Some)
        }))
        .unwrap_or_else(|_| Err("téléchargement interrompu".to_owned()));
        let encore_utile = {
            let mut etat = verrouiller(&self.etat);
            etat.en_vol.remove(&(generation, demande.contenu));
            etat.generation == generation
        };
        if encore_utile && let Some(image) = image.transpose() {
            let resultat = Resultat {
                generation,
                contenu: demande.contenu,
                image,
            };
            let _ = envoi.send(resultat);
            self.contexte
                .request_repaint_after(attente_avant_dessin(demande.contenu));
        }
    }
}

/// Décode un JPEG en RGBA. L'orientation EXIF est appliquée aux photos entières (l'original HD peut être pivoté) ;
/// les tuiles sont déjà dans le bon sens.
pub fn decoder(octets: &[u8], contenu: Contenu) -> Result<Image, String> {
    let mut decodeur =
        JpegDecoder::new(Cursor::new(octets)).map_err(|e| format!("JPEG illisible : {e}"))?;
    let (largeur, hauteur) = decodeur.dimensions();
    if u64::from(largeur) * u64::from(hauteur) > PIXELS_MAX {
        return Err(format!("image trop grande ({largeur} × {hauteur})"));
    }
    let orientation = decodeur
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image =
        image::DynamicImage::from_decoder(decodeur).map_err(|e| format!("JPEG illisible : {e}"))?;
    if !matches!(contenu, Contenu::Tuile(..) | Contenu::TuileVoisine(..)) {
        image.apply_orientation(orientation);
    }
    let rgba = image.into_rgba8();
    Ok(Image {
        largeur: rgba.width(),
        hauteur: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JPEG de `largeur` × `hauteur` pixels, de couleur unie.
    fn jpeg(largeur: u32, hauteur: u32) -> Vec<u8> {
        let mut octets = Vec::new();
        let image = image::RgbImage::from_pixel(largeur, hauteur, image::Rgb([200, 30, 30]));
        image::codecs::jpeg::JpegEncoder::new(&mut octets)
            .encode_image(&image)
            .expect("encodage");
        octets
    }

    #[test]
    fn un_jpeg_est_decode_avec_ses_dimensions() {
        let image = decoder(&jpeg(40, 24), Contenu::Sd).expect("JPEG valide");
        assert_eq!((image.largeur, image.hauteur), (40, 24));
        assert_eq!(image.rgba.len(), 4 * 40 * 24);
        assert_eq!(image.rgba[3], 255);
        assert!(image.rgba[0] > 180 && image.rgba[1] < 60);
    }

    #[test]
    fn des_octets_qui_ne_sont_pas_un_jpeg_donnent_une_erreur() {
        assert!(decoder(b"<html>erreur</html>", Contenu::Sd).is_err());
        assert!(decoder(&[], Contenu::Tuile(0, 0)).is_err());
    }

    fn demande(i: u32) -> Demande {
        Demande {
            contenu: Contenu::Tuile(i, 0),
            url: format!("http://exemple/{i}"),
        }
    }

    #[test]
    fn une_demande_identique_ne_change_rien() {
        let mut etat = Etat::default();
        assert!(etat.remplacer_file(1, vec![demande(1), demande(2)]));
        assert!(
            !etat.remplacer_file(1, vec![demande(1), demande(2)]),
            "même file"
        );
        assert!(etat.remplacer_file(1, vec![demande(2)]), "file différente");
        assert!(etat.remplacer_file(2, vec![demande(2)]), "autre génération");
        assert!(!etat.remplacer_file(2, vec![demande(2)]));
    }

    #[test]
    fn ce_qui_se_garde_d_avance_passe_apres_la_file_et_une_seule_fois() {
        let adresses = || vec!["a".to_owned(), "b".to_owned()];
        let garder = |adresse: &str| Some(Travail::Garder(adresse.to_owned()));
        let mut etat = Etat::default();
        etat.remplacer_file(1, vec![demande(1)]);
        assert!(etat.ajouter_d_avance(adresses()));
        assert_eq!(
            etat.prendre(|_| false),
            Some(Travail::Rendre(1, demande(1)))
        );
        assert_eq!(etat.prendre(|_| false), garder("a"));
        assert!(!etat.ajouter_d_avance(adresses()), "déjà vues");
        // Changement de photo : « b », pas encore partie, est abandonnée.
        etat.remplacer_file(2, Vec::new());
        assert_eq!(etat.prendre(|_| false), None);
        assert!(etat.ajouter_d_avance(adresses()), "une autre photo");
    }

    #[test]
    fn une_image_en_memoire_passe_avant_celles_a_telecharger() {
        let mut etat = Etat::default();
        etat.remplacer_file(1, vec![demande(1), demande(2), demande(3)]);
        let en_memoire = |url: &str| url == demande(2).url;
        let ordre: Vec<_> = std::iter::from_fn(|| etat.prendre(en_memoire)).collect();
        let attendu = [2, 1, 3].map(|i| Travail::Rendre(1, demande(i)));
        assert_eq!(ordre, attendu);
    }

    #[test]
    fn une_demande_deja_en_vol_n_entre_pas_dans_la_file() {
        let mut etat = Etat::default();
        etat.remplacer_file(1, vec![demande(1)]);
        etat.en_vol.insert((1, Contenu::Tuile(1, 0)));
        assert!(etat.remplacer_file(1, vec![demande(1)]), "la file se vide");
        assert!(etat.file.is_empty());
        assert!(!etat.remplacer_file(1, vec![demande(1)]));
    }

    #[test]
    fn la_file_est_une_seule_liste_ou_les_voisines_suivent_la_photo() {
        let voisine = |c| Demande {
            contenu: Contenu::TuileVoisine(Cote::Suivante, c, 3),
            url: format!("http://exemple/v{c}"),
        };
        let mut etat = Etat::default();
        let liste = vec![demande(1), voisine(1), demande(2), voisine(2)];
        assert!(etat.remplacer_file(1, liste.clone()));
        assert_eq!(
            Vec::from(etat.file.clone()),
            liste,
            "l'ordre est celui de la liste"
        );
        // Deux tuiles de même colonne et de même ligne, de la photo et d'une voisine, sont deux demandes distinctes
        assert_ne!(
            Contenu::Tuile(1, 3),
            Contenu::TuileVoisine(Cote::Suivante, 1, 3)
        );
        assert_ne!(
            Contenu::TuileVoisine(Cote::Precedente, 1, 3),
            Contenu::TuileVoisine(Cote::Suivante, 1, 3)
        );
        // Une demande sans les voisines les retire de la file
        assert!(etat.remplacer_file(1, vec![demande(1), demande(2)]));
        assert!(
            etat.file
                .iter()
                .all(|d| matches!(d.contenu, Contenu::Tuile(..)))
        );
    }

    #[test]
    fn le_resultat_d_une_tuile_de_voisine_d_une_photo_abandonnee_est_ecarte() {
        let telechargeur = telechargeur();
        telechargeur.demander(
            1,
            vec![Demande {
                contenu: Contenu::TuileVoisine(Cote::Precedente, 4, 3),
                url: adresse_morte("voisine"),
            }],
        );
        // Changement de photo aussitôt : la demande en cours ne rendra rien
        telechargeur.demander(2, Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(1200));
        assert!(telechargeur.relever().is_empty());
    }

    fn telechargeur() -> Telechargeur {
        let client = Arc::new(ClientWeb::new(
            services::Application {
                dossier_cache: "essai",
                agent: "essai",
            },
            None,
        ));
        Telechargeur::new(client, Context::default())
    }

    /// Adresse locale où personne n'écoute : la connexion est refusée aussitôt.
    fn adresse_morte(nom: &str) -> String {
        format!("http://127.0.0.1:9/{nom}.jpg")
    }

    fn attendre_resultats(telechargeur: &Telechargeur, nombre: usize) -> Vec<Resultat> {
        let limite = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut resultats = Vec::new();
        while resultats.len() < nombre && std::time::Instant::now() < limite {
            resultats.extend(telechargeur.relever());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        resultats
    }

    #[test]
    fn une_panne_reseau_revient_en_erreur_de_la_bonne_photo() {
        let telechargeur = telechargeur();
        telechargeur.demander(
            7,
            vec![
                Demande {
                    contenu: Contenu::Sd,
                    url: adresse_morte("sd"),
                },
                Demande {
                    contenu: Contenu::Tuile(2, 1),
                    url: adresse_morte("tuile"),
                },
            ],
        );
        let resultats = attendre_resultats(&telechargeur, 2);
        assert_eq!(resultats.len(), 2);
        assert!(
            resultats
                .iter()
                .all(|r| r.generation == 7 && r.image.is_err())
        );
        let message = resultats
            .iter()
            .find(|r| r.contenu == Contenu::Sd)
            .and_then(|r| r.image.as_ref().err())
            .expect("erreur de la SD");
        assert!(message.contains("injoignable"), "{message}");
    }

    #[test]
    fn les_tuiles_se_montrent_par_groupes_et_une_photo_tout_de_suite() {
        for contenu in [
            Contenu::Tuile(1, 2),
            Contenu::TuileVoisine(Cote::Suivante, 1, 2),
        ] {
            assert_eq!(attente_avant_dessin(contenu), REGROUPEMENT);
        }
        for contenu in [Contenu::Sd, Contenu::HdEntiere] {
            assert_eq!(attente_avant_dessin(contenu), Duration::ZERO);
        }
    }

    #[test]
    fn une_image_deja_recue_ressert_sans_reseau_meme_pour_une_autre_photo() {
        let telechargeur = telechargeur();
        verrouiller(&telechargeur.partage.memoire)
            .garder(adresse_morte("tuile"), Arc::new(jpeg(16, 8)));
        telechargeur.demander(
            3,
            vec![Demande {
                contenu: Contenu::TuileVoisine(Cote::Precedente, 2, 1),
                url: adresse_morte("tuile"),
            }],
        );
        let resultats = attendre_resultats(&telechargeur, 1);
        let image = resultats[0].image.as_ref().expect("gardée en mémoire");
        assert_eq!((image.largeur, image.hauteur), (16, 8));
    }

    #[test]
    fn le_resultat_d_une_photo_abandonnee_est_ecarte() {
        let telechargeur = telechargeur();
        telechargeur.demander(
            1,
            vec![Demande {
                contenu: Contenu::Sd,
                url: adresse_morte("ancienne"),
            }],
        );
        // Changement de photo aussitôt : la demande en cours ne rendra rien, la nouvelle rendra son résultat.
        telechargeur.demander(
            2,
            vec![Demande {
                contenu: Contenu::Sd,
                url: adresse_morte("nouvelle"),
            }],
        );
        let resultats = attendre_resultats(&telechargeur, 1);
        assert!(
            resultats.iter().all(|r| r.generation == 2),
            "génération 1 écartée"
        );
        // Laisse à l'ancienne le temps de finir (reprises comprises) pour vérifier qu'elle ne rend rien.
        std::thread::sleep(std::time::Duration::from_millis(1200));
        assert!(telechargeur.relever().iter().all(|r| r.generation == 2));
    }

    #[test]
    fn une_nouvelle_demande_remplace_la_file() {
        let telechargeur = telechargeur();
        // Plus de demandes que de fils : les dernières attendent dans la file, puis sont abandonnées.
        let nombreuses = (0..20)
            .map(|i| Demande {
                contenu: Contenu::Tuile(i, 0),
                url: adresse_morte(&format!("t{i}")),
            })
            .collect();
        telechargeur.demander(1, nombreuses);
        telechargeur.demander(1, Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let rendus = telechargeur.relever().len();
        assert!(
            rendus <= FILS,
            "{rendus} résultats : seules les demandes déjà parties vont à leur terme"
        );
    }

    #[test]
    fn rendre_nettoie_en_vol_et_ignore_le_decodage_apres_changement_de_generation() {
        let telechargeur = telechargeur();
        let url = "https://exemple.invalid/perimee.jpg";
        let demande = Demande {
            contenu: Contenu::Sd,
            url: url.to_owned(),
        };
        // Octets invalides : si decoder() était appelé, il renverrait une erreur.
        verrouiller(&telechargeur.partage.memoire).garder(url.to_owned(), Arc::new(vec![0, 1, 2]));
        {
            let mut etat = verrouiller(&telechargeur.partage.etat);
            etat.generation = 2;
            etat.en_vol.insert((1, Contenu::Sd));
        }
        let (envoi, reception) = channel();
        telechargeur.partage.rendre(&envoi, 1, &demande);
        assert!(verrouiller(&telechargeur.partage.etat).en_vol.is_empty());
        assert!(reception.try_recv().is_err());
    }
}
