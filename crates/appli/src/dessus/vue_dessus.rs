// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! État de la vue du dessus (conception : `docs/VUE-DU-DESSUS.md`) : interrupteur et cases, lecture du terrain en tâche
//! de fond, pose de la caméra, réglettes, voisines du « Véhicule masqué » (`voisines_dessus`), clé du rendu. Aucun calcul
//! ici : la pose, le terrain et le cadre viennent de `coeur::dessus`, le rendu de `rendu_dessus`. Les réglettes sont
//! retenues par séquence (`reglage_dessus`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::dessus::cadre::{Cadre, axe_de_la_route, cadre};
use coeur::dessus::contour::Contour;
use coeur::dessus::incertitude::{
    erreur_affichee, erreur_affichee_composee, erreur_affichee_recalee,
};
use coeur::dessus::masque::{Accord, Limite};
use coeur::dessus::pose::{
    Connu, OrigineHauteur, OrigineInclinaison, PoseDessus, RaisonSolPlat, Reglage,
    camera_au_dessus_d_un_pont, devers_invraisemblable, part_du_devers, poser,
};
use coeur::dessus::profils::{Profil, profil_de};
use coeur::dessus::source::{PhotoDessus, Photos, Source};
use coeur::dessus::terrain::{Grille, PlanRoute, TerrainDessus};
use coeur::largeur::Droite;
use coeur::repere::PointLocal;
use eframe::egui::{Context, TextureId};
use eframe::egui_wgpu::wgpu;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme::{nombre, nombre_signe};
use services::ClientWeb;
use services::panoramax::Photo;

use crate::dessus::raccords_dessus::{self, Avancement, PhotoARecaler, RaccordsDessus};
use crate::dessus::reglage_dessus::Reglages;
use crate::dessus::rendu_dessus::{Entrees, RenduDessus};
use crate::dessus::rendu_masque::{EntreesDuMasque, Masque};
use crate::dessus::voisines_dessus::{Affichee, CleVoisine, Dessinable, Usages, VoisinesDessus};
use crate::mesures::lectures::{altitude_ngf_de, est_a_360, lire_terrain_dessus};
use crate::mesures::mesure_hauteur::ATTENTE_PREPARATION;
use crate::mesures::preparation::Preparations;
use crate::photo::PhotoOuverte;
use crate::photo::rendu_photo::{Envoi, Image};
use crate::photo::table_couches::ENTREES_MAX;
use crate::photo::telechargement::{Cote, REGROUPEMENT, Resultat};
use crate::photo::voisines::Voisines;

/// Grilles de terrain gardées, une par photo (comme le site : les 8 dernières photos).
const GRILLES_GARDEES: usize = 8;
/// Position de la caméra de la photo affichée : l'origine du repère local de la vue.
const ORIGINE: PointLocal = PointLocal {
    est: 0.0,
    nord: 0.0,
};
/// Délai minimal entre deux rendus quand seules des tuiles HD arrivent, une fois arrivées toutes celles que la vue attend.
const INTERVALLE_RENDU: Duration = Duration::from_millis(250);
/// Le même délai tant qu'il en manque : d'ordinaire elles sont toutes là avant, et la vue ne se redessine qu'une fois. Un rendu
/// peut prendre des dixièmes de seconde sur une petite carte graphique. Valeur de départ, à ajuster à l'essai.
const INTERVALLE_AVANT_LES_DERNIERES: Duration = Duration::from_secs(1);
/// Plus grande dimension de texture que demande la « Haute résolution » (4 096 px pour 30 m).
pub const TEXTURE_HAUTE_RESOLUTION: u32 = 4096;

/// La photo peut-elle être vue du dessus : à 360° et munie de son cap.
pub fn possible(photo: &PhotoOuverte) -> bool {
    est_a_360(&photo.fiche) && photo.fiche.cap_de_mesure().is_some()
}

/// Le contour du véhicule de la photo est relevé : lui seul se masque dans la visionneuse (`rendu_masque`).
fn contour_releve(fiche: &Photo) -> bool {
    matches!(
        Contour::choisir(&fiche.fournisseurs, None),
        Contour::Releve(_)
    )
}

/// Photos suivante puis précédente de `fiche`, si elles sont déjà chargées : leur identifiant et leur position.
fn positions_des_voisines(fiche: &Photo, chargees: &mut Voisines) -> Vec<(String, LonLat)> {
    [&fiche.suivante, &fiche.precedente]
        .into_iter()
        .flatten()
        .filter_map(|lien| {
            let position = chargees.prete(&lien.id)?.fiche.position;
            Some((lien.id.clone(), position))
        })
        .collect()
}

/// Lecture de la grille de terrain d'une photo : identifiant de la photo, tâche.
type Lecture = (String, Tache<Result<Option<Grille>, String>>);

/// Terrain lissé d'une photo, prêt pour la vue.
struct TerrainCalcule {
    photo: String,
    cap: f64,
    /// Change à chaque nouveau calcul : fait partie de la clé du rendu.
    version: u64,
    valeur: TerrainDessus,
    /// Maillage de `valeur`, partagé avec la vue affichée sur la carte (mesures) sans copie à chaque image.
    maillage: Arc<Grille>,
}

/// Ce qui est connu de la vue à cette image : pose, cadre et profil retenu.
struct Scene {
    photo: String,
    /// Image SD de la photo affichée, si elle est gardée.
    sd: Option<Arc<Image>>,
    /// La vue du dessus ou une mesure demande cette scène : terrain, préparation et raccords sont lancés. Sinon elle ne sert
    /// qu'à masquer le véhicule dans la photo : seul le terrain est lu.
    complete: bool,
    /// Pose en usage : celle du recalage retenu, sinon la pose d'origine, penchée de plus par les réglettes.
    pose: PoseDessus,
    reglage: Reglage,
    raccords: Avancement,
    cadre: Cadre,
    profil: Option<&'static Profil>,
    contour: Contour,
    /// Position vérifiée précise et LiDAR HD sous la photo : position relative de 0,05 m au lieu de 0,3 m entre photos
    /// (même condition que `relative_sigma`, `py/web_pose.py:367`).
    positions_verifiees: bool,
    /// Écart médian (m) qui reste entre les photos recalées ; `None` si elles ne le sont pas.
    ecart_restant: Option<f64>,
}

/// Ce qui, s'il change, demande un nouveau rendu.
#[derive(Clone, Debug, PartialEq)]
struct CleRendu {
    photo: String,
    pose: PoseDessus,
    cadre: Cadre,
    /// Version du terrain du maillage ; `None` en sol plat.
    terrain: Option<u64>,
    /// Images HD présentes dans le panorama (tuiles, ou image entière).
    images_hd: usize,
    /// Case « Véhicule masqué ».
    masque: bool,
    /// Voisines tenues (au plus deux) : leur arrivée ou leur changement refait le rendu.
    voisines: Vec<CleVoisine>,
}

impl CleRendu {
    /// Même vue, aux tuiles HD près (de la photo affichée et de ses voisines).
    fn meme_vue(&self, autre: &CleRendu) -> bool {
        if self.voisines.len() != autre.voisines.len() {
            return false;
        }
        let voisines = self
            .voisines
            .iter()
            .zip(&autre.voisines)
            .map(|(a, b)| CleVoisine {
                images_hd: b.images_hd,
                ..a.clone()
            })
            .collect();
        Self {
            images_hd: autre.images_hd,
            voisines,
            ..self.clone()
        } == *autre
    }
}

/// Ce qui change l'accord des couleurs : la photo affichée (pose, SD présente), la pente de la route, les voisines montrées.
#[derive(Clone, Debug, PartialEq)]
struct CleAccords {
    photo: String,
    pose: PoseDessus,
    sd: bool,
    terrain: Option<u64>,
    voisines: Vec<(Cote, PoseDessus, PointLocal)>,
}

/// Que faire du rendu : rien, le refaire, ou le refaire plus tard (tuiles HD qui arrivent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Inutile,
    Maintenant,
    Dans(Duration),
}

/// Décision d'après la clé du dernier rendu, la nouvelle clé et l'instant du dernier rendu : un changement de la vue se
/// rend tout de suite ; une simple arrivée de tuiles attend les dernières (`completes`), sans dépasser
/// [`INTERVALLE_AVANT_LES_DERNIERES`].
fn decider(
    derniere: Option<(&CleRendu, Instant)>,
    cle: &CleRendu,
    completes: bool,
    maintenant: Instant,
) -> Decision {
    let Some((derniere, quand)) = derniere else {
        return Decision::Maintenant;
    };
    if derniere == cle {
        return Decision::Inutile;
    }
    if !derniere.meme_vue(cle) {
        return Decision::Maintenant;
    }
    let ecoule = maintenant.saturating_duration_since(quand);
    let intervalle = if completes {
        INTERVALLE_RENDU
    } else {
        INTERVALLE_AVANT_LES_DERNIERES
    };
    match intervalle.checked_sub(ecoule) {
        Some(reste) if !reste.is_zero() => Decision::Dans(reste),
        _ => Decision::Maintenant,
    }
}

/// La vue du dessus qui est sur la carte : la texture rendue et ses quatre coins (haut-gauche, haut-droite, bas-droite,
/// bas-gauche).
#[derive(Clone, Copy, Debug)]
pub struct VueSurCarte {
    pub texture: TextureId,
    pub coins: [LonLat; 4],
}

/// Une voisine qui a servi au dernier rendu : sa position (m depuis la photo affichée), sa pose et son contour.
#[derive(Clone, Debug, PartialEq)]
pub struct VoisineAffichee {
    pub position: PointLocal,
    pub pose: PoseDessus,
    pub contour: Contour,
}

/// Ce qui a composé le dernier rendu : exactement les photos dessinées, pas celles en attente.
#[derive(Clone, Debug, PartialEq)]
struct Composition {
    contour: Contour,
    voisines: Vec<VoisineAffichee>,
    /// Maillage du rendu ; `None` en sol plat.
    maillage: Option<Arc<Grille>>,
    positions_verifiees: bool,
    /// Écart médian (m) qui reste entre les photos recalées ; `None` si elles ne le sont pas.
    ecart_restant: Option<f64>,
}

/// La vue du dessus telle qu'elle est affichée sur la carte : sa photo (UUID entier), sa pose, son cadre et les photos
/// qui l'ont composée, ceux du dernier rendu. Sert aux mesures de la carte.
#[derive(Clone, Debug, PartialEq)]
pub struct VueAffichee {
    pub photo: String,
    pub pose: PoseDessus,
    pub cadre: Cadre,
    /// Contour du véhicule de la photo affichée.
    pub contour: Contour,
    /// Voisines dessinées (vide : image d'une photo seule).
    pub voisines: Vec<VoisineAffichee>,
    pub maillage: Option<Arc<Grille>>,
    pub positions_verifiees: bool,
    /// Écart médian (m) qui reste entre les photos recalées ; `None` si elles ne le sont pas.
    pub ecart_restant: Option<f64>,
}

impl VueAffichee {
    /// Incertitude affichée (deux écarts-types, m) d'une longueur entre `a` et `b` (m depuis la caméra de la photo), avec
    /// l'accélération latérale `acceleration` ; `None` hors de la vue. Composée des photos du rendu si des voisines y
    /// ont servi (avec l'écart restant entre elles si elles sont recalées), celle de la photo seule sinon.
    pub fn erreur_affichee(&self, a: PointLocal, b: PointLocal, acceleration: f64) -> Option<f64> {
        if self.voisines.is_empty() {
            return erreur_affichee(a, b, &self.pose, &self.cadre, acceleration);
        }
        let voisines: Vec<PhotoDessus> = self
            .voisines
            .iter()
            .map(|v| PhotoDessus::nouvelle(v.position, &v.pose, &v.contour))
            .collect();
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(ORIGINE, &self.pose, &self.contour),
            voisines: &voisines,
            sol: self.maillage.as_deref(),
        };
        match self.ecart_restant {
            Some(ecart_restant) => erreur_affichee_recalee(
                a,
                b,
                &photos,
                self.positions_verifiees,
                ecart_restant,
                &self.cadre,
                acceleration,
            ),
            None => erreur_affichee_composee(
                a,
                b,
                &photos,
                self.positions_verifiees,
                &self.cadre,
                acceleration,
            ),
        }
    }
}

/// Lignes de l'onglet « Vue du dessus ».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lignes {
    pub terrain: String,
    pub relief: String,
    pub hauteur: String,
    pub inclinaison: String,
    /// « +0,84° », ou « — » sans LiDAR HD.
    pub part_du_devers: String,
    /// État du recalage des photos : « calcul… », « écart entre photos ramené de 7,2 à 2,8 cm »…
    pub raccords: String,
    pub bilan: Bilan,
}

/// Ce que vaut le calcul de la vue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bilan {
    EnCours,
    /// Photo calée, sur le relief du LiDAR HD.
    Sur,
    /// Ce qui est supposé ou refusé, une phrase chacun.
    Reserves(Vec<String>),
}

/// Où en est le calage de la photo affichée pour mesurer dessus (pose, relief, inclinaison).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtatCalage {
    /// Le terrain n'est pas lu, ou les raccords avec les photos voisines ne sont pas décidés : la pose peut encore changer.
    EnCours,
    /// L'inclinaison vient de la route, des verticales de la photo ou des raccords.
    Calee,
    /// L'inclinaison ne vient ni de la route, ni des verticales, ni des raccords (profil de campagne, caméra de niveau).
    NonCalee,
}

/// État du calage d'après le terrain (lu, ou sa lecture échouée), la décision des raccords et l'origine de l'inclinaison
/// de la pose en usage.
fn etat_du_calage(
    terrain_lu: bool,
    raccords_decides: bool,
    origine: OrigineInclinaison,
) -> EtatCalage {
    if !(terrain_lu && raccords_decides) {
        return EtatCalage::EnCours;
    }
    match origine {
        OrigineInclinaison::Verticales
        | OrigineInclinaison::VerticalesElargies
        | OrigineInclinaison::Route
        | OrigineInclinaison::Raccords => EtatCalage::Calee,
        OrigineInclinaison::Profil | OrigineInclinaison::Niveau => EtatCalage::NonCalee,
    }
}

/// La photo affichée telle que la scène la pose, avec ou sans vue du dessus allumée : de quoi mesurer dessus.
#[derive(Clone, Debug)]
pub struct PhotoCalee {
    /// Identifiant (UUID entier) de la photo.
    pub photo: String,
    /// Pose en usage : celle du recalage retenu, sinon la pose d'origine.
    pub pose: PoseDessus,
    /// Maillage du terrain ; `None` en sol plat.
    pub maillage: Option<Arc<Grille>>,
    pub etat: EtatCalage,
    /// Contour du véhicule de la photo.
    pub contour: Contour,
}

/// Ce que la photo ouverte donne à la vue à cette image.
struct DeLaPhoto<'a> {
    fiche: &'a Photo,
    cap: f64,
    /// Image SD reçue de la photo affichée.
    sd: Option<Arc<Image>>,
    /// Tuiles reçues pour les voisines.
    resultats: Vec<Resultat>,
    /// Voir [`Scene::complete`].
    complete: bool,
}

#[derive(Default)]
pub struct VueDuDessus {
    pub allumee: bool,
    pub sol_plat: bool,
    pub image_complete: bool,
    pub haute_resolution: bool,
    /// Case « Véhicule masqué » : le sol caché par le véhicule vient des photos précédente et suivante.
    pub vehicule_masque: bool,
    /// Bouton « Masquer le véhicule » de la visionneuse, indépendant de la vue du dessus et de sa case. Vue éteinte, la
    /// scène avance tout de suite avec ce qui est déjà connu, sinon le sol plat ; le terrain n'est lu, pour cette photo puis
    /// pour ses voisines, qu'une fois la photo affichée depuis [`ATTENTE_PREPARATION`].
    pub masque_dans_la_photo: bool,
    /// Le véhicule de la photo affichée peut être masqué dans la visionneuse : contour relevé et voisine utilisable.
    masquable: bool,
    /// Accord des couleurs des voisines montrées dans la visionneuse, recalculé seulement si les poses ou elles changent.
    accords: Option<(CleAccords, Vec<Accord>)>,
    /// Un outil de mesure demande le calage de la photo affichée, vue éteinte : la scène avance (préparation, terrain,
    /// pose, voisines déjà en mémoire, recalage) mais rien n'est rendu, rien n'est posé sur la carte et aucune tuile HD
    /// n'est demandée. Posé à chaque image par l'application.
    calage_demande: bool,
    /// Photo affichée et depuis quand : le calage demandé seul n'avance qu'après [`ATTENTE_PREPARATION`].
    affichee_depuis: Option<(String, Instant)>,
    voisines: VoisinesDessus,
    raccords: RaccordsDessus,
    /// Grilles lues (`None` : terrain pas entièrement en LiDAR HD), de la plus ancienne à la plus récente.
    grilles: Vec<(String, Option<Grille>)>,
    lecture: Option<Lecture>,
    /// Photo dont la lecture a échoué, et pourquoi : pas de nouvel essai avant d'éteindre la vue ou de changer de photo.
    echec: Option<(String, String)>,
    terrain: Option<TerrainCalcule>,
    versions_terrain: u64,
    scene: Option<Scene>,
    /// Clé calculée par `doit_rendre`, validée par `rendu_fait`.
    cle_en_attente: Option<CleRendu>,
    dernier_rendu: Option<(CleRendu, Instant)>,
    /// Photos qui ont composé le dernier rendu.
    composition_rendue: Option<Composition>,
    texture: Option<TextureId>,
    /// Réglettes de tangage et de roulis, retenues par séquence.
    pub reglages: Reglages,
}

impl VueDuDessus {
    /// Allume ou éteint la vue. Éteinte, rien ne reste sur la carte, et plus rien n'est lu ni calculé, sauf le calage que
    /// demande un outil de mesure ([`VueDuDessus::demander_le_calage`]) : il ne se perd pas.
    pub fn basculer(&mut self) {
        self.allumee = !self.allumee;
        if self.allumee {
            return;
        }
        self.scene = None;
        self.cle_en_attente = None;
        self.dernier_rendu = None;
        self.composition_rendue = None;
        if !self.calage_demande {
            self.lecture = None;
            self.echec = None;
            self.raccords.abandonner();
        }
    }

    /// Un outil de mesure demande (ou ne demande plus) le calage de la photo affichée : à poser à chaque image, avant
    /// [`VueDuDessus::avancer`].
    pub fn demander_le_calage(&mut self, demande: bool) {
        self.calage_demande = demande;
    }

    /// Mode « Véhicule masqué » actif : vue allumée et case cochée. Les voisines ont leur dessin et demandent leurs tuiles
    /// HD ; la carte ne dessine pas le marqueur de la photo, qui cacherait l'endroit dégagé.
    pub fn masque_le_vehicule(&self) -> bool {
        self.allumee && self.vehicule_masque
    }

    /// La visionneuse masque le véhicule de cette photo : bouton allumé, et rien ne s'y oppose.
    fn masque_la_photo(&self) -> bool {
        self.masque_dans_la_photo && self.masquable
    }

    /// La scène de cette photo doit-elle être complète (préparation, terrain, raccords) ? Toujours vue allumée ; vue éteinte, seulement si le calage est demandé
    /// et que la photo est affichée depuis [`ATTENTE_PREPARATION`] : on ne lit rien en traversant les photos.
    fn doit_tout_lire(&mut self, contexte: &Context, id: &str) -> bool {
        self.noter_la_photo_affichee(id);
        self.allumee || (self.calage_demande && self.photo_regardee(contexte))
    }

    /// Retient depuis quand la photo `id` est affichée ; un échec de lecture ne vaut que pour la photo précédente.
    fn noter_la_photo_affichee(&mut self, id: &str) {
        let deja_notee = self
            .affichee_depuis
            .as_ref()
            .is_some_and(|(affichee, _)| affichee == id);
        if !deja_notee {
            self.affichee_depuis = Some((id.to_owned(), Instant::now()));
            self.echec = None;
        }
    }

    /// La photo est affichée depuis [`ATTENTE_PREPARATION`] : on ne fait pas que la traverser. Sinon, une image est redemandée à
    /// ce moment-là.
    fn photo_regardee(&self, contexte: &Context) -> bool {
        let Some((_, depuis)) = &self.affichee_depuis else {
            return false;
        };
        let reste = reste_a_attendre(depuis.elapsed());
        if let Some(reste) = reste {
            contexte.request_repaint_after(reste);
        }
        reste.is_none()
    }

    /// Ni scène, ni voisines, ni demande de tuiles : la vue n'a rien à faire pour cette image.
    fn mettre_au_repos(&mut self, photo: &mut PhotoOuverte) {
        self.voisines = VoisinesDessus::default();
        self.raccords.abandonner();
        photo.definir_demandes_voisines(Vec::new());
        photo.definir_adresses_d_avance(Vec::new());
    }

    /// « Haute résolution » effectivement rendue : cochée, et acceptée par la carte graphique.
    fn haute_resolution_effective(&self, limite_texture: u32) -> bool {
        self.haute_resolution && limite_texture >= TEXTURE_HAUTE_RESOLUTION
    }

    /// À chaque image : lance la préparation de la photo et la lecture du terrain, relève leurs résultats, puis pose la
    /// caméra. Éteinte (sauf calage demandé, après [`ATTENTE_PREPARATION`] d'affichage), ou sans photo utilisable, la vue
    /// n'a pas de scène ; si seul le véhicule de la photo est à masquer, la scène avance en ne
    /// lisant que le terrain, une fois la photo regardée ([`VueDuDessus::photo_regardee`]).
    ///
    /// `chargees` : les photos voisines déjà préparées (fiche et SD). Les tuiles HD que reçoivent les voisines viennent de
    /// `photo`, qui reçoit en échange les demandes de tuiles des voisines (vides si la vue ou la case est éteinte).
    #[allow(clippy::too_many_arguments)]
    pub fn avancer(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        photo: Option<&mut PhotoOuverte>,
        preparations: &mut Preparations,
        chargees: &mut Voisines,
        limite_texture: u32,
    ) {
        self.scene = None;
        self.masquable = false;
        let Some(photo) = photo else {
            self.voisines = VoisinesDessus::default();
            self.raccords.abandonner();
            self.affichee_depuis = None;
            return;
        };
        let resultats = photo.prendre_resultats_voisines();
        let cap = photo.fiche.cap_de_mesure();
        let (true, Some(cap)) = (possible(photo), cap) else {
            self.mettre_au_repos(photo);
            return;
        };
        self.masquable = contour_releve(&photo.fiche)
            && VoisinesDessus::peuvent_servir_a(&photo.fiche, chargees);
        let complete = self.doit_tout_lire(contexte, &photo.fiche.id);
        if !complete && !self.masque_la_photo() {
            self.mettre_au_repos(photo);
            return;
        }
        let fiche = &photo.fiche;
        self.relever_la_lecture();
        if complete {
            preparations.preparer(contexte, client, fiche);
        }
        let d_avance = if self.masque_la_photo() && self.photo_regardee(contexte) {
            Some(positions_des_voisines(fiche, chargees))
        } else {
            complete.then(Vec::new)
        };
        if let Some(d_avance) = d_avance
            && let Some((id, centre)) = self.terrain_a_lire(fiche, d_avance)
        {
            self.lire_le_terrain(contexte, client, id, centre);
        }
        self.calculer_le_terrain(&fiche.id, cap);
        let de_la_photo = DeLaPhoto {
            fiche,
            cap,
            sd: photo.sd_gardee(),
            resultats,
            complete,
        };
        let scene = self.composer(
            contexte,
            de_la_photo,
            preparations,
            chargees,
            limite_texture,
        );
        self.scene = Some(scene);
        photo.definir_demandes_voisines(self.voisines.demandes().to_vec());
        let d_avance = if self.photo_regardee(contexte) && self.terrain_lu_de(&photo.fiche.id) {
            self.voisines.adresses_d_avance(&photo.fiche, chargees)
        } else {
            Vec::new()
        };
        photo.definir_adresses_d_avance(d_avance);
    }

    /// Garde la grille arrivée : les 8 dernières photos sont conservées.
    fn relever_la_lecture(&mut self) {
        let Some((id, tache)) = &mut self.lecture else {
            return;
        };
        let Some(resultat) = tache.relever_l_issue() else {
            return;
        };
        let id = std::mem::take(id);
        self.lecture = None;
        match resultat {
            Ok(grille) => {
                if self.grilles.len() >= GRILLES_GARDEES {
                    self.oublier_une_grille();
                }
                self.grilles.push((id, grille));
            }
            Err(raison) => self.echec = Some((id, raison)),
        }
    }

    /// Oublie la plus ancienne grille, sauf celle de la photo affichée : elle serait relue aussitôt.
    fn oublier_une_grille(&mut self) {
        let affichee = self.affichee_depuis.as_ref().map(|(id, _)| id);
        if let Some(rang) = self.grilles.iter().position(|(id, _)| Some(id) != affichee) {
            self.grilles.remove(rang);
        }
    }

    /// Photo dont le terrain est à lire maintenant (identifiant et position) : la photo affichée, puis celles de `d_avance`, une
    /// à la fois. Après un échec, plus rien n'est lu d'avance.
    fn terrain_a_lire(
        &self,
        affichee: &Photo,
        d_avance: Vec<(String, LonLat)>,
    ) -> Option<(String, LonLat)> {
        let en_cours = self.lecture.as_ref().map(|(id, _)| id);
        if !self.terrain_lu_de(&affichee.id) {
            // Une lecture en cours pour une autre photo est abandonnée.
            return (en_cours != Some(&affichee.id))
                .then(|| (affichee.id.clone(), affichee.position));
        }
        if en_cours.is_some() || self.echec.is_some() {
            return None;
        }
        d_avance.into_iter().find(|(id, _)| !self.terrain_lu_de(id))
    }

    fn lire_le_terrain(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        id: String,
        centre: LonLat,
    ) {
        let client = Arc::clone(client);
        let tache = Tache::lancer(contexte, move || lire_terrain_dessus(&client, centre));
        self.lecture = Some((id, tache));
    }

    /// Terrain lissé de la photo, recalculé seulement si la photo ou son cap ont changé.
    fn calculer_le_terrain(&mut self, id: &str, cap: f64) {
        let a_jour = self
            .terrain
            .as_ref()
            .is_some_and(|t| t.photo == id && t.cap == cap);
        if a_jour {
            return;
        }
        self.terrain = self
            .grilles
            .iter()
            .find(|(autre, _)| autre == id)
            .and_then(|(_, grille)| grille.as_ref())
            .map(|grille| {
                self.versions_terrain += 1;
                let valeur = TerrainDessus::calculer(grille, cap);
                TerrainCalcule {
                    photo: id.to_owned(),
                    cap,
                    version: self.versions_terrain,
                    maillage: Arc::new(valeur.maillage.clone()),
                    valeur,
                }
            });
    }

    /// Vrai quand la lecture du terrain de la photo de la scène est finie : grille gardée (même absente) ou échec.
    pub fn terrain_lu(&self) -> bool {
        self.scene
            .as_ref()
            .is_some_and(|scene| self.terrain_lu_de(&scene.photo))
    }

    /// Vrai quand la lecture du terrain de la photo `id` est finie : grille gardée (même absente) ou échec.
    fn terrain_lu_de(&self, id: &str) -> bool {
        self.grilles.iter().any(|(autre, _)| autre == id)
            || self.echec.as_ref().is_some_and(|(autre, _)| autre == id)
    }

    /// Terrain de la photo `id`, s'il est entièrement en LiDAR HD et déjà lu.
    fn terrain_de(&self, id: &str) -> Option<&TerrainCalcule> {
        self.terrain.as_ref().filter(|t| t.photo == id)
    }

    /// Pose de la caméra et cadre de l'image d'après tout ce qui est connu de la photo, puis mise à jour des voisines
    /// du « Véhicule masqué » avec ce qui a posé la photo.
    fn composer(
        &mut self,
        contexte: &Context,
        de_la_photo: DeLaPhoto,
        preparations: &Preparations,
        chargees: &mut Voisines,
        limite_texture: u32,
    ) -> Scene {
        let DeLaPhoto {
            fiche,
            cap,
            sd,
            resultats,
            complete,
        } = de_la_photo;
        let calage = preparations.calage().photos.get(&fiche.id);
        let verifiee = preparations.precision(fiche);
        let hauteur_photo = verifiee.and_then(|r| r.hauteur_camera_verifiee());
        // Une séquence vérifiée donne sa médiane et le nombre de photos retenues : autant de hauteurs égales.
        let hauteurs_sequence = match (verifiee, hauteur_photo) {
            (Some(resultat), Some(hauteur)) => vec![hauteur; resultat.nombre_photos],
            _ => Vec::new(),
        };
        let profil = profil_de(
            &fiche.fournisseurs,
            fiche.sequence.as_deref(),
            fiche.date.as_deref(),
        );
        let terrain = self.terrain.as_ref().filter(|t| t.photo == fiche.id);
        // Seulement masquer le véhicule : rien n'a cherché si la photo est sur un pont, où le LiDAR donne le sol franchi.
        let pont_suppose = !complete
            && terrain.is_some_and(|t| {
                altitude_ngf_de(fiche).is_some_and(|altitude| {
                    camera_au_dessus_d_un_pont(altitude, t.valeur.route.niveau)
                })
            });
        let connu = Connu {
            position: fiche.position,
            cap,
            verticales: calage.and_then(|c| c.verticales.as_ref()),
            verticales_elargies: calage.and_then(|c| c.verticales_elargies.as_ref()),
            profil,
            hauteurs_sequence: &hauteurs_sequence,
            hauteur_photo,
            route: terrain.map(|t| &t.valeur.route),
            case_sol_plat: self.sol_plat,
            sur_un_pont: preparations.sur_un_pont(&fiche.id) || pont_suppose,
        };
        let reglage = self.reglages.de(&fiche.id, fiche.sequence.as_deref());
        let pose = poser(&connu);
        let axe = axe_de_la_route(
            fiche.position,
            fiche.precedente.as_ref().map(|v| v.position),
            fiche.suivante.as_ref().map(|v| v.position),
            cap,
        );
        let cadre = cadre(
            fiche.position,
            axe,
            self.image_complete,
            self.haute_resolution_effective(limite_texture),
        );
        let contour = Contour::choisir(&fiche.fournisseurs, profil);
        let affichee = Affichee {
            fiche,
            pose: &pose,
            connu: &connu,
            contour,
            cadre: &cadre,
            terrain: terrain.map(|t| (&t.valeur, t.version)),
        };
        self.voisines.mettre_a_jour(
            Usages {
                vue: self.masque_le_vehicule(),
                photo: self.masque_la_photo(),
            },
            Some(&affichee),
            chargees,
            limite_texture,
            resultats,
        );
        let entree = raccords_dessus::entree(
            self.terrain_lu_de(&fiche.id),
            self.voisines.en_chargement(),
            sd.clone().map(|sd| PhotoARecaler {
                id: fiche.id.clone(),
                pose,
                position: ORIGINE,
                contour,
                sd,
            }),
            self.voisines.a_recaler(),
            terrain
                .filter(|_| pose.sol_plat.is_none())
                .map(|t| Arc::clone(&t.maillage)),
        );
        let raccords = if complete {
            self.raccords.avancer(contexte, Instant::now(), entree)
        } else {
            self.raccords.deja_connu(entree)
        };
        self.voisines.utiliser(&affichee, &raccords, reglage);
        let recalage = raccords.recalage();
        Scene {
            photo: fiche.id.clone(),
            sd,
            complete,
            pose: recalage
                .map_or(pose, |recalage| recalage.affichee)
                .reglee(reglage),
            reglage,
            ecart_restant: recalage.map(|recalage| recalage.ecart_apres),
            raccords,
            cadre,
            profil,
            contour,
            positions_verifiees: verifiee.is_some_and(|resultat| !resultat.degrade()),
        }
    }

    /// Faut-il refaire le rendu maintenant ? À n'appeler que le panorama de la photo étant dans la carte graphique ;
    /// `images_hd` : nombre d'images HD du sol présentes, `sol_complet` : il n'en manque plus. Si le rendu est à refaire plus tard (tuiles qui arrivent), redemande une
    /// image à ce moment-là.
    pub fn doit_rendre(
        &mut self,
        contexte: &Context,
        images_hd: usize,
        sol_complet: bool,
        maintenant: Instant,
    ) -> bool {
        let Some(scene) = self.scene.as_ref().filter(|_| self.allumee) else {
            return false;
        };
        let cle = CleRendu {
            photo: scene.photo.clone(),
            pose: scene.pose,
            cadre: scene.cadre,
            terrain: self
                .terrain_de(&scene.photo)
                .filter(|_| scene.pose.sol_plat.is_none())
                .map(|t| t.version),
            images_hd,
            masque: self.vehicule_masque,
            voisines: if self.vehicule_masque {
                self.voisines.cles()
            } else {
                Vec::new()
            },
        };
        let derniere = self
            .dernier_rendu
            .as_ref()
            .map(|(cle, quand)| (cle, *quand));
        let voisines_completes = !self.vehicule_masque
            || !(self.voisines.hd_en_cours() || self.voisines.envois_en_attente());
        match decider(
            derniere,
            &cle,
            sol_complet && voisines_completes,
            maintenant,
        ) {
            Decision::Inutile => false,
            Decision::Dans(reste) => {
                contexte.request_repaint_after(reste);
                false
            }
            Decision::Maintenant => {
                self.cle_en_attente = Some(cle);
                true
            }
        }
    }

    /// Envois de textures des voisines à appliquer à cette image, côté par côté (même budget que la visionneuse), vides
    /// s'il n'en reste pas : à faire avant [`VueDuDessus::doit_rendre`], [`VueDuDessus::entrees`] et
    /// [`VueDuDessus::entrees_du_masque`], qui ne montrent que ce qui est envoyé.
    fn envois_des_voisines(&mut self) -> Vec<(Cote, Vec<Envoi>)> {
        if !self.voisines.envois_en_attente() {
            return Vec::new();
        }
        self.voisines.prendre_les_envois()
    }

    /// Envoie à la carte graphique les photos voisines, pour la vue du dessus comme pour la visionneuse, puis rend de quoi
    /// masquer le véhicule dès que les voisines tenues y sont, sans attendre le rendu de la vue du dessus. Ni la photo affichée : elle
    /// ne s'envoie qu'au dessin, et montrerait son véhicule le temps d'une image à chaque changement de photo.
    pub fn masque_de_cette_image(
        &mut self,
        contexte: &Context,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        rendu: &mut RenduDessus,
        droite: Option<&Droite>,
    ) -> Option<Masque> {
        for (cote, envois) in self.envois_des_voisines() {
            rendu.appliquer_aux_voisines(device, queue, cote, envois);
            contexte.request_repaint_after(REGROUPEMENT);
        }
        let entrees = self.entrees_du_masque(droite)?;
        rendu.masque_de_la_visionneuse(queue, &entrees)
    }

    /// Même principe que [`Self::masque_de_cette_image`], mais sans exiger que le bouton « Masquer le véhicule »
    /// soit activé dans la visionneuse : utilisé pour l'export PDF du profil en travers.
    pub fn masque_pour_export(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        rendu: &mut RenduDessus,
    ) -> Option<Masque> {
        for (cote, envois) in self.envois_des_voisines() {
            rendu.appliquer_aux_voisines(device, queue, cote, envois);
        }
        let entrees = self.entrees_du_masque_avec(None, true)?;
        rendu.masque_de_la_visionneuse(queue, &entrees)
    }

    /// Voisines que la vue du dessus compose : aucune, case décochée, même si la visionneuse s'en sert.
    fn voisines_composees(&self) -> Vec<Dessinable<'_>> {
        if self.vehicule_masque {
            self.voisines.dessinables()
        } else {
            Vec::new()
        }
    }

    /// Côtés dont une voisine est tenue : les panoramas graphiques des autres sont à libérer.
    pub fn cotes_des_voisines(&self) -> Vec<Cote> {
        self.voisines.cotes_tenus()
    }

    /// Entrées du rendu de la scène courante, avec la table des tuiles HD de la visionneuse ; le terrain du maillage est
    /// absent en sol plat. Les voisines sont celles dont la base est dans la carte graphique.
    pub fn entrees<'a>(&'a self, table: &'a [i32; ENTREES_MAX]) -> Option<Entrees<'a>> {
        let scene = self.scene.as_ref()?;
        let sol = self.maillage_de(scene);
        let dessinables = self.voisines_composees();
        let tables_voisines = dessinables.iter().map(|d| (d.cote, d.table)).collect();
        let deformations = dessinables.iter().map(|d| d.deformation).collect();
        Some(Entrees {
            affichee: PhotoDessus::nouvelle(ORIGINE, &scene.pose, &scene.contour),
            voisines: dessinables.into_iter().map(|d| d.photo).collect(),
            sol,
            cadre: &scene.cadre,
            table,
            tables_voisines,
            deformations,
        })
    }

    /// De quoi masquer le véhicule dans la visionneuse ; `None` si son bouton est éteint, ou si les voisines tenues ne sont
    /// pas encore toutes dans la carte graphique. `droite` : la droite de largeur que montre la photo ([`EntreesDuMasque::limite`]).
    pub fn entrees_du_masque(&mut self, droite: Option<&Droite>) -> Option<EntreesDuMasque<'_>> {
        self.entrees_du_masque_avec(droite, false)
    }

    fn entrees_du_masque_avec(
        &mut self,
        droite: Option<&Droite>,
        forcer: bool,
    ) -> Option<EntreesDuMasque<'_>> {
        let a_jour = {
            let scene = self.scene.as_ref()?;
            let dessinables = self.voisines.dessinables();
            if (!forcer && !self.masque_la_photo())
                || dessinables.is_empty()
                || self.voisines.nappe().is_none()
            {
                None
            } else {
                let terrain = self
                    .terrain_de(&scene.photo)
                    .filter(|_| scene.pose.sol_plat.is_none())
                    .map(|t| t.version);
                let deja_valide = self.accords.as_ref().is_some_and(|(ancienne, _)| {
                    ancienne.photo == scene.photo
                        && ancienne.pose == scene.pose
                        && ancienne.sd == scene.sd.is_some()
                        && ancienne.terrain == terrain
                        && ancienne.voisines.len() == dessinables.len()
                        && ancienne.voisines.iter().zip(&dessinables).all(|(a, d)| {
                            a.0 == d.cote && a.1 == *d.photo.pose && a.2 == d.photo.position
                        })
                });
                if deja_valide {
                    Some(None)
                } else {
                    let cle = CleAccords {
                        photo: scene.photo.clone(),
                        pose: scene.pose,
                        sd: scene.sd.is_some(),
                        terrain,
                        voisines: dessinables
                            .iter()
                            .map(|d| (d.cote, *d.photo.pose, d.photo.position))
                            .collect(),
                    };
                    let nappe = Arc::clone(self.voisines.nappe()?);
                    let entrees = EntreesDuMasque {
                        nappe,
                        affichee: PhotoDessus::nouvelle(ORIGINE, &scene.pose, &scene.contour),
                        sol: self.maillage_de(scene),
                        limite: None,
                        accords: Vec::new(),
                        tables: Vec::new(),
                        voisines: dessinables.iter().map(|d| d.photo).collect(),
                    };
                    let accords = match &scene.sd {
                        Some(affichee) => entrees.sous_le_vehicule().accords(|source, place| {
                            match source {
                                Source::Affichee => affichee.as_ref(),
                                Source::Voisine(rang) => dessinables[rang].sd,
                            }
                            .couleur_autour(place)
                        }),
                        None => vec![Accord::default(); dessinables.len()],
                    };
                    Some(Some((cle, accords)))
                }
            }
        };
        match a_jour {
            None => {
                self.accords = None;
                return None;
            }
            Some(Some(nouveaux)) => self.accords = Some(nouveaux),
            Some(None) => {}
        }
        let camera = self.scene.as_ref()?.pose.position;
        let (_, accords) = self.accords.as_ref()?;
        let mut entrees = self.entrees_du_masque_sans_accord()?;
        entrees.accords = accords.clone();
        entrees.limite = droite.map(|droite| Limite::avant_la_droite(droite, camera));
        Some(entrees)
    }

    fn entrees_du_masque_sans_accord(&self) -> Option<EntreesDuMasque<'_>> {
        let dessinables = self.voisines.dessinables();
        if !self.masque_la_photo() || dessinables.is_empty() {
            return None;
        }
        let scene = self.scene.as_ref()?;
        let nappe = Arc::clone(self.voisines.nappe()?);
        Some(EntreesDuMasque {
            nappe,
            affichee: PhotoDessus::nouvelle(ORIGINE, &scene.pose, &scene.contour),
            sol: self.maillage_de(scene),
            limite: None,
            accords: Vec::new(),
            tables: dessinables.iter().map(|d| (d.cote, d.table)).collect(),
            voisines: dessinables.into_iter().map(|d| d.photo).collect(),
        })
    }

    /// Le véhicule de la photo affichée peut être masqué dans la visionneuse.
    pub fn masquable(&self) -> bool {
        self.masquable
    }

    /// La visionneuse masque le véhicule de la photo `id` : bouton allumé, et une voisine au moins dans la carte graphique.
    /// Les poses peuvent encore changer, quand le terrain ou le recalage de la vue du dessus arrivent.
    pub fn masque_pret_pour(&self, id: &str) -> bool {
        self.masque_la_photo()
            && self.scene.as_ref().is_some_and(|scene| scene.photo == id)
            && self.voisines.nappe().is_some()
            && self.voisines.a_une_dessinable()
    }

    /// La photo de la scène, posée, avec l'état de son calage ; `None` sans scène (photo qui ne se prête pas à la vue,
    /// calage demandé depuis moins de [`ATTENTE_PREPARATION`]) ou si elle ne sert qu'à masquer le véhicule. L'état n'est jamais « en cours » sans fin : le terrain
    /// est lu ou sa lecture a échoué, et les raccords sont décidés dès qu'il n'y a pas de voisine utilisable, que leur
    /// chargement est fini (ou a échoué) et que le calcul est terminé.
    pub fn photo_calee(&self) -> Option<PhotoCalee> {
        let scene = self.scene.as_ref().filter(|scene| scene.complete)?;
        Some(PhotoCalee {
            photo: scene.photo.clone(),
            pose: scene.pose,
            contour: scene.contour,
            maillage: self
                .terrain_de(&scene.photo)
                .filter(|_| scene.pose.sol_plat.is_none())
                .map(|t| Arc::clone(&t.maillage)),
            etat: etat_du_calage(
                self.terrain_lu_de(&scene.photo),
                scene.raccords.decide(),
                scene.pose.origine_inclinaison,
            ),
        })
    }

    /// Maillage du terrain de la scène ; absent en sol plat.
    fn maillage_de(&self, scene: &Scene) -> Option<&Grille> {
        self.terrain_de(&scene.photo)
            .filter(|_| scene.pose.sol_plat.is_none())
            .map(|t| &*t.maillage)
    }

    /// Photos qui composent l'image que le rendu vient de dessiner.
    fn composition_actuelle(&self) -> Option<Composition> {
        let scene = self.scene.as_ref()?;
        let maillage = self
            .terrain_de(&scene.photo)
            .filter(|_| scene.pose.sol_plat.is_none())
            .map(|t| Arc::clone(&t.maillage));
        Some(Composition {
            contour: scene.contour,
            voisines: self
                .voisines_composees()
                .into_iter()
                .map(|d| VoisineAffichee {
                    position: d.photo.position,
                    pose: *d.photo.pose,
                    contour: *d.photo.contour,
                })
                .collect(),
            maillage,
            positions_verifiees: scene.positions_verifiees,
            ecart_restant: scene.ecart_restant,
        })
    }

    /// Le rendu demandé par `doit_rendre` est fait : il est la référence des prochaines décisions, avec les photos qui
    /// l'ont composé.
    pub fn rendu_fait(&mut self, texture: Option<TextureId>, maintenant: Instant) {
        self.texture = texture;
        if let Some(cle) = self.cle_en_attente.take() {
            self.composition_rendue = self.composition_actuelle();
            self.dernier_rendu = Some((cle, maintenant));
        }
    }

    /// Vue à poser sur la carte : la dernière rendue, à sa place. Elle reste en place pendant qu'on passe à la photo
    /// suivante, jusqu'à ce que celle-ci soit rendue.
    pub fn sur_la_carte(&self) -> Option<VueSurCarte> {
        let (cle, _) = self.dernier_rendu.as_ref()?;
        Some(VueSurCarte {
            texture: self.texture.filter(|_| self.allumee)?,
            coins: cle.cadre.coins,
        })
    }

    /// Vue affichée sur la carte, avec sa pose et son cadre : les mêmes que `sur_la_carte`.
    pub fn vue_affichee(&self) -> Option<VueAffichee> {
        self.sur_la_carte()?;
        let (cle, _) = self.dernier_rendu.as_ref()?;
        let composition = self.composition_rendue.as_ref()?;
        Some(VueAffichee {
            photo: cle.photo.clone(),
            pose: cle.pose,
            cadre: cle.cadre,
            contour: composition.contour,
            voisines: composition.voisines.clone(),
            maillage: composition.maillage.clone(),
            positions_verifiees: composition.positions_verifiees,
            ecart_restant: composition.ecart_restant,
        })
    }

    /// La case « Véhicule masqué » a un effet : une photo voisine au moins sert ou peut encore servir.
    pub fn vehicule_masque_possible(&self) -> bool {
        self.voisines.peut_servir()
    }

    /// Ligne d'état de la case « Véhicule masqué » cochée : l'état de chaque voisine, et le chargement de leurs tuiles
    /// HD. `None` si la case est décochée ou si la vue n'a pas de scène.
    pub fn ligne_voisines(&self) -> Option<String> {
        if !self.vehicule_masque || self.scene.is_none() {
            return None;
        }
        let [precedente, suivante] = self.voisines.etats();
        let mut ligne = format!(
            "Photos voisines : précédente {}, suivante {}",
            precedente.texte(),
            suivante.texte()
        );
        if self.voisines.hd_en_cours() {
            ligne.push_str(" (haute définition en chargement)");
        }
        Some(ligne)
    }

    /// Réglettes de la photo `fiche`, ou `None` si la vue n'a pas de scène pour elle.
    pub fn reglage(&self, fiche: &Photo) -> Option<Reglage> {
        let scene = self.scene.as_ref().filter(|s| s.photo == fiche.id)?;
        Some(scene.reglage)
    }

    /// Retient le réglage des réglettes pour la séquence de `fiche` (pour la photo seule si elle n'a pas de séquence) :
    /// la pose, donc la clé du rendu, change à l'image suivante.
    pub fn regler(&mut self, fiche: &Photo, reglage: Reglage) {
        self.reglages
            .definir(&fiche.id, fiche.sequence.as_deref(), reglage);
    }

    /// Texte de la ligne « Terrain ».
    fn texte_terrain(&self, scene: &Scene) -> String {
        let lecture_en_cours = self
            .lecture
            .as_ref()
            .is_some_and(|(id, _)| *id == scene.photo);
        let echec = self
            .echec
            .as_ref()
            .filter(|(id, _)| *id == scene.photo)
            .map(|(_, raison)| raison.as_str());
        match (scene.pose.sol_plat, lecture_en_cours, echec) {
            (None, _, _) => "LiDAR HD lissé".to_owned(),
            (Some(RaisonSolPlat::TerrainNonLidarHd), true, _) => "lecture…".to_owned(),
            (Some(RaisonSolPlat::TerrainNonLidarHd), false, Some(raison)) => {
                format!("Sol supposé plat : terrain illisible ({raison})")
            }
            (Some(raison), _, _) => format!("Sol supposé plat : {}", texte_raison(raison)),
        }
    }

    /// Texte de la ligne « Part du dévers » : le roulis dû au dévers du LiDAR HD, « — » sans lui.
    fn texte_part_du_devers(&self, scene: &Scene) -> String {
        let route = self.terrain_de(&scene.photo).map(|t| &t.valeur.route);
        match part_du_devers(route, scene.pose.sol_plat) {
            Some(degres) => format!("{}°", nombre_signe(degres, 2)),
            None => "—".to_owned(),
        }
    }

    /// Lignes de l'onglet pour la photo `fiche`, ou `None` si la vue n'a pas de scène pour elle.
    pub fn lignes(&self, preparations: &Preparations, fiche: &Photo) -> Option<Lignes> {
        let scene = self.scene.as_ref().filter(|s| s.photo == fiche.id)?;
        Some(Lignes {
            terrain: self.texte_terrain(scene),
            relief: texte_relief(preparations, fiche),
            hauteur: texte_hauteur(&scene.pose, scene.profil),
            inclinaison: texte_inclinaison_reglee(&scene.pose, scene.reglage),
            part_du_devers: self.texte_part_du_devers(scene),
            raccords: scene.raccords.texte(),
            bilan: self.bilan(scene, preparations, fiche),
        })
    }

    fn bilan(&self, scene: &Scene, preparations: &Preparations, fiche: &Photo) -> Bilan {
        let calage = etat_du_calage(
            self.terrain_lu_de(&scene.photo),
            scene.raccords.decide(),
            scene.pose.origine_inclinaison,
        );
        let sol_plat = scene.pose.sol_plat.map(|_| self.texte_terrain(scene));
        let relief = preparations
            .calage()
            .photos
            .get(&fiche.id)
            .and_then(|photo| photo.relief.as_ref())
            .filter(|relief| !relief.raisons.is_empty())
            .map(|relief| format!("Relief : {}", relief.raisons.join(", ")));
        let route = self.terrain_de(&scene.photo).map(|t| &t.valeur.route);
        let devers = texte_devers_invraisemblable(&scene.pose, route);
        let terrain = [sol_plat, devers, relief];
        let raccords = reserve_des_raccords(&scene.raccords, self.masque_le_vehicule());
        bilan_du_calcul(calage, &scene.pose, terrain, raccords)
    }
}

/// Réserve sur les raccords : recalage en échec, ou réussi avec une seule voisine alors que l'autre, restée à sa pose
/// d'origine, peut fournir le sol sous le véhicule masqué.
fn reserve_des_raccords(raccords: &Avancement, vehicule_masque: bool) -> Option<String> {
    if raccords.echoue() {
        return Some(format!("Raccords {}", raccords.texte()));
    }
    let une_seule = raccords
        .recalage()
        .is_some_and(|recalage| recalage.seule_voisine.is_some());
    (une_seule && vehicule_masque).then(|| {
        "Une photo voisine n'est pas recalée : sol peut-être décalé sous le véhicule".to_owned()
    })
}

/// Réserve sur un dévers invraisemblable lu sous le véhicule, s'il sert à l'inclinaison (sol pas supposé plat, inclinaison
/// qui ne vient pas des verticales de la photo).
fn texte_devers_invraisemblable(pose: &PoseDessus, route: Option<&PlanRoute>) -> Option<String> {
    let des_verticales = matches!(
        pose.origine_inclinaison,
        OrigineInclinaison::Verticales | OrigineInclinaison::VerticalesElargies
    );
    if pose.sol_plat.is_some() || des_verticales {
        return None;
    }
    let devers = devers_invraisemblable(route?)?;
    Some(format!(
        "Dévers lu sur le terrain invraisemblable ({} %) : inclinaison et largeurs douteuses",
        nombre(devers.abs() * 100.0, 0)
    ))
}

/// Bilan d'après le calage, la pose, et les réserves déjà écrites sur le terrain (sol plat, dévers, relief) et les raccords.
fn bilan_du_calcul(
    calage: EtatCalage,
    pose: &PoseDessus,
    terrain: [Option<String>; 3],
    raccords: Option<String>,
) -> Bilan {
    if calage == EtatCalage::EnCours {
        return Bilan::EnCours;
    }
    let non_calee = (calage == EtatCalage::NonCalee)
        .then(|| "Photo non calée : inclinaison supposée".to_owned());
    let hauteur = (pose.origine_hauteur == OrigineHauteur::Supposee)
        .then(|| "Hauteur de la caméra supposée".to_owned());
    let reserves: Vec<String> = std::iter::once(non_calee)
        .chain(terrain)
        .chain([hauteur, raccords])
        .flatten()
        .collect();
    if reserves.is_empty() {
        Bilan::Sur
    } else {
        Bilan::Reserves(reserves)
    }
}

/// Durée qu'il reste à attendre après `ecoule` d'affichage avant de lire quoi que ce soit ; `None` si elle est écoulée.
fn reste_a_attendre(ecoule: Duration) -> Option<Duration> {
    ATTENTE_PREPARATION
        .checked_sub(ecoule)
        .filter(|reste| !reste.is_zero())
}

pub fn texte_raison(raison: RaisonSolPlat) -> &'static str {
    match raison {
        RaisonSolPlat::Case => "« Sol plat » allumé",
        RaisonSolPlat::SurUnPont => "photo prise sur un pont",
        RaisonSolPlat::TerrainNonLidarHd => "terrain pas entièrement en LiDAR HD",
    }
}

/// Raisons du diagnostic du relief devant la caméra, ou « normal ».
fn texte_relief(preparations: &Preparations, fiche: &Photo) -> String {
    let relief = preparations
        .calage()
        .photos
        .get(&fiche.id)
        .and_then(|c| c.relief.as_ref());
    match relief {
        Some(diagnostic) if diagnostic.raisons.is_empty() => "normal".to_owned(),
        Some(diagnostic) => diagnostic.raisons.join(", "),
        None if preparations.en_cours(&fiche.id) => "lecture…".to_owned(),
        None => "non lu".to_owned(),
    }
}

/// Hauteur de la caméra de la pose de la photo `fiche`, comme la ligne « Hauteur » de l'onglet.
pub fn texte_hauteur_de_la_photo(pose: &PoseDessus, fiche: &Photo) -> String {
    let profil = profil_de(
        &fiche.fournisseurs,
        fiche.sequence.as_deref(),
        fiche.date.as_deref(),
    );
    texte_hauteur(pose, profil)
}

/// « 2,07 m (CD21 2025, Renault Captur bleu) » ou « 2,00 m (supposée) ».
fn texte_hauteur(pose: &PoseDessus, profil: Option<&Profil>) -> String {
    let origine = match (pose.origine_hauteur, profil) {
        (OrigineHauteur::Profil, Some(profil)) => profil.libelle.clone(),
        (OrigineHauteur::Profil, None) => "profil de campagne".to_owned(),
        (OrigineHauteur::MedianeSequence, _) => "médiane de la séquence".to_owned(),
        (OrigineHauteur::VerifieePhoto, _) => "vérifiée sur la photo".to_owned(),
        (OrigineHauteur::Supposee, _) => "supposée".to_owned(),
    };
    format!("{} m ({origine})", nombre(pose.hauteur, 2))
}

/// « tangage +1,2° ± 0,5°, roulis −0,5° ± 1,0° (plan de la route) » (écarts-types) : le tangage est positif avant relevé, le roulis positif
/// véhicule penché à droite.
pub fn texte_inclinaison(pose: &PoseDessus) -> String {
    let (tangage, roulis) = pose.tangage_et_roulis();
    let origine = match pose.origine_inclinaison {
        OrigineInclinaison::Verticales => "verticales de la photo",
        OrigineInclinaison::VerticalesElargies => "verticales, seuil élargi",
        OrigineInclinaison::Route => "plan de la route",
        OrigineInclinaison::Raccords => "lue sur les raccords",
        OrigineInclinaison::Profil => "profil de campagne",
        OrigineInclinaison::Niveau => "caméra de niveau",
    };
    format!(
        "tangage {}° ± {}°, roulis {}° ± {}° ({origine})",
        nombre_signe(tangage, 1),
        nombre(pose.sigma_inclinaison.tangage, 1),
        nombre_signe(roulis, 1),
        nombre(pose.sigma_inclinaison.roulis, 1),
    )
}

/// [`texte_inclinaison`], en disant si les réglettes l'ont changée.
fn texte_inclinaison_reglee(pose: &PoseDessus, reglage: Reglage) -> String {
    let suite = if reglage == Reglage::default() {
        ""
    } else {
        ", réglée à la main"
    };
    format!("{}{suite}", texte_inclinaison(pose))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::voisines_dessus::essais::{fiche_affichee, fiche_voisine, voisines_pretes};
    use crate::photo::panorama::creer_disposition;
    use crate::photo::rendu_photo::hors_ecran::{image, peripherique};
    use crate::planche_barres::client;
    use coeur::dessus::pose::{OrigineHauteur, OrigineInclinaison, OrigineSigmaSol};

    const POSITION: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    fn pose() -> PoseDessus {
        PoseDessus {
            position: POSITION,
            cap: 90.0,
            hauteur: 2.07,
            origine_hauteur: OrigineHauteur::Profil,
            hauteur_sigma: 0.04,
            verticale_vraie: [0.0, 0.0, 1.0],
            sigma_inclinaison: coeur::dessus::pose::SIGMA_ROUTE,
            origine_inclinaison: OrigineInclinaison::Route,
            sol_plat: None,
            niveau_sol: Some(250.0),
            sigma_sol: 0.02,
            origine_sigma_sol: OrigineSigmaSol::LidarHd,
        }
    }

    #[test]
    fn le_bilan_dit_tout_ce_qui_est_suppose() {
        let bilan = |calage, pose: &PoseDessus, sol_plat: Option<&str>| {
            let sol_plat = sol_plat.map(str::to_owned);
            bilan_du_calcul(calage, pose, [sol_plat, None, None], None)
        };
        let mut pose = pose();
        assert_eq!(bilan(EtatCalage::Calee, &pose, None), Bilan::Sur);
        assert_eq!(bilan(EtatCalage::EnCours, &pose, None), Bilan::EnCours);
        pose.origine_hauteur = OrigineHauteur::Supposee;
        let Bilan::Reserves(reserves) = bilan(EtatCalage::NonCalee, &pose, Some("Sol plat")) else {
            panic!("des réserves étaient attendues");
        };
        assert_eq!(
            reserves,
            [
                "Photo non calée : inclinaison supposée",
                "Sol plat",
                "Hauteur de la caméra supposée"
            ]
        );
        let interrompu = Avancement::Termine(crate::dessus::raccords_dessus::Issue::Interrompu);
        assert_eq!(
            bilan_du_calcul(
                EtatCalage::Calee,
                &super::tests::pose(),
                [None, None, None],
                reserve_des_raccords(&interrompu, false)
            ),
            Bilan::Reserves(vec!["Raccords non recalés : calcul interrompu".to_owned()])
        );
    }

    #[test]
    fn une_voisine_non_recalee_se_dit_si_elle_peut_fournir_le_sol() {
        let une_seule = crate::dessus::raccords_dessus::tests::retenu_sur_une_seule_voisine();
        let reserve = reserve_des_raccords(&une_seule, true).expect("une réserve");
        assert!(reserve.contains("n'est pas recalée"), "{reserve}");
        assert_eq!(
            reserve_des_raccords(&une_seule, false),
            None,
            "sans véhicule masqué, les voisines ne sont pas dessinées"
        );
        let toutes = crate::dessus::raccords_dessus::tests::retenu(0.0724, 0.0281);
        assert_eq!(reserve_des_raccords(&toutes, true), None);
        assert_eq!(reserve_des_raccords(&Avancement::SansVoisine, true), None);
    }

    #[test]
    fn un_devers_invraisemblable_se_dit_s_il_sert_a_l_inclinaison() {
        let route = |devers| PlanRoute {
            pente: 0.0,
            devers,
            niveau: 250.0,
        };
        let mut pose = pose();
        assert_eq!(
            texte_devers_invraisemblable(&pose, Some(&route(-0.4))).as_deref(),
            Some(
                "Dévers lu sur le terrain invraisemblable (40 %) : inclinaison et largeurs douteuses"
            )
        );
        assert_eq!(
            texte_devers_invraisemblable(&pose, Some(&route(0.07))),
            None
        );
        pose.origine_inclinaison = OrigineInclinaison::Verticales;
        assert_eq!(
            texte_devers_invraisemblable(&pose, Some(&route(-0.4))),
            None
        );
    }

    fn cle(images_hd: usize) -> CleRendu {
        CleRendu {
            photo: "photo".to_owned(),
            pose: pose(),
            cadre: cadre(POSITION, 90.0, false, false),
            terrain: Some(1),
            images_hd,
            masque: false,
            voisines: Vec::new(),
        }
    }

    #[test]
    fn le_premier_rendu_se_fait_tout_de_suite() {
        assert_eq!(
            decider(None, &cle(0), true, Instant::now()),
            Decision::Maintenant
        );
    }

    #[test]
    fn sans_changement_le_rendu_n_est_pas_refait() {
        let (avant, maintenant) = (cle(3), Instant::now());
        assert_eq!(
            decider(Some((&avant, maintenant)), &cle(3), true, maintenant),
            Decision::Inutile
        );
        // Même longtemps après
        assert_eq!(
            decider(
                Some((&avant, maintenant)),
                &cle(3),
                true,
                maintenant + Duration::from_secs(60)
            ),
            Decision::Inutile
        );
    }

    #[test]
    fn un_changement_de_la_vue_se_rend_tout_de_suite_meme_juste_apres_un_rendu() {
        let (avant, maintenant) = (cle(3), Instant::now());
        let autre_pose = CleRendu {
            pose: PoseDessus {
                hauteur: 2.2,
                ..pose()
            },
            ..cle(3)
        };
        for changee in [
            autre_pose,
            CleRendu {
                photo: "autre".to_owned(),
                ..cle(3)
            },
            CleRendu {
                terrain: Some(2),
                ..cle(3)
            },
            CleRendu {
                cadre: cadre(POSITION, 90.0, true, false),
                ..cle(3)
            },
        ] {
            assert_eq!(
                decider(Some((&avant, maintenant)), &changee, true, maintenant),
                Decision::Maintenant
            );
        }
    }

    #[test]
    fn les_dernieres_tuiles_attendent_250_ms_depuis_le_dernier_rendu_les_autres_une_seconde() {
        let (avant, depart) = (cle(3), Instant::now());
        let decision = |completes, apres_ms| {
            let maintenant = depart + Duration::from_millis(apres_ms);
            decider(Some((&avant, depart)), &cle(4), completes, maintenant)
        };
        assert_eq!(
            decision(true, 100),
            Decision::Dans(Duration::from_millis(150))
        );
        assert_eq!(decision(true, 250), Decision::Maintenant);
        assert_eq!(
            decision(false, 250),
            Decision::Dans(Duration::from_millis(750))
        );
        assert_eq!(decision(false, 1000), Decision::Maintenant);
    }

    #[test]
    fn un_reglage_change_la_pose_donc_la_cle_et_le_rendu_est_refait_tout_de_suite() {
        let plan = coeur::dessus::terrain::PlanRoute {
            pente: 0.0,
            devers: 0.02,
            niveau: 250.0,
        };
        let pose = poser(&Connu {
            position: POSITION,
            cap: 90.0,
            verticales: None,
            verticales_elargies: None,
            profil: None,
            hauteurs_sequence: &[],
            hauteur_photo: None,
            route: Some(&plan),
            case_sol_plat: false,
            sur_un_pont: false,
        });
        let cle_avec = |reglage| CleRendu {
            pose: pose.reglee(reglage),
            ..cle(3)
        };
        let (avant, maintenant) = (cle_avec(Reglage::default()), Instant::now());
        for regle in [
            Reglage {
                tangage: 0.5,
                roulis: 0.0,
            },
            Reglage {
                tangage: 0.0,
                roulis: 0.5,
            },
        ] {
            assert_eq!(
                decider(
                    Some((&avant, maintenant)),
                    &cle_avec(regle),
                    true,
                    maintenant
                ),
                Decision::Maintenant
            );
        }
    }

    #[test]
    fn le_terrain_et_la_hauteur_se_lisent_avec_leur_origine() {
        let profil = coeur::dessus::profils::profils()
            .iter()
            .find(|p| p.id == "cd21-2025-renault-captur-bleu")
            .expect("profil du site");
        assert_eq!(
            texte_hauteur(&pose(), Some(profil)),
            "2,07 m (CD21 2025, Renault Captur bleu)"
        );
        let supposee = PoseDessus {
            hauteur: 2.0,
            origine_hauteur: OrigineHauteur::Supposee,
            ..pose()
        };
        assert_eq!(texte_hauteur(&supposee, None), "2,00 m (supposée)");
        assert_eq!(
            texte_raison(RaisonSolPlat::SurUnPont),
            "photo prise sur un pont"
        );
    }

    #[test]
    fn l_inclinaison_donne_tangage_et_roulis_signes_a_la_virgule() {
        // Verticale penchée de 1,2° vers l'avant (cap est) et de 0,5° vers la droite : le véhicule penche à gauche
        let verticale = coeur::inclinaison::verticale_depuis_composantes(1.2, 0.5, 90.0);
        let pose = PoseDessus {
            verticale_vraie: verticale,
            ..pose()
        };
        assert_eq!(
            texte_inclinaison(&pose),
            "tangage +1,2° ± 0,5°, roulis −0,5° ± 1,0° (plan de la route)"
        );
    }

    fn voisine(images_hd: usize) -> CleVoisine {
        CleVoisine {
            id: "voisine".to_owned(),
            pose: pose(),
            position: PointLocal {
                est: 0.0,
                nord: -5.0,
            },
            deformee: false,
            prete: true,
            images_hd,
        }
    }

    #[test]
    fn la_case_ou_l_arrivee_d_une_voisine_se_rend_tout_de_suite() {
        let (avant, maintenant) = (cle(3), Instant::now());
        let case_cochee = CleRendu {
            masque: true,
            ..cle(3)
        };
        let voisine_arrivee = CleRendu {
            voisines: vec![voisine(0)],
            ..cle(3)
        };
        for changee in [case_cochee, voisine_arrivee] {
            assert_eq!(
                decider(Some((&avant, maintenant)), &changee, true, maintenant),
                Decision::Maintenant
            );
        }
        // Une autre voisine, ou une voisine posée autrement, de même
        let (avec, autre) = (
            CleRendu {
                voisines: vec![voisine(2)],
                ..cle(3)
            },
            CleRendu {
                voisines: vec![CleVoisine {
                    position: PointLocal {
                        est: 0.1,
                        nord: -5.0,
                    },
                    ..voisine(2)
                }],
                ..cle(3)
            },
        );
        assert_eq!(
            decider(Some((&avec, maintenant)), &autre, true, maintenant),
            Decision::Maintenant
        );
    }

    #[test]
    fn une_tuile_de_voisine_qui_arrive_attend_250_ms_comme_celles_de_la_photo() {
        let (depart, apres_100_ms) = (Instant::now(), Instant::now() + Duration::from_millis(100));
        let avec = |images_hd| CleRendu {
            voisines: vec![voisine(images_hd)],
            ..cle(3)
        };
        assert_eq!(
            decider(Some((&avec(2), depart)), &avec(3), true, apres_100_ms),
            Decision::Dans(Duration::from_millis(250) - apres_100_ms.duration_since(depart))
        );
        assert_eq!(
            decider(
                Some((&avec(2), depart)),
                &avec(3),
                true,
                depart + INTERVALLE_RENDU
            ),
            Decision::Maintenant
        );
    }

    /// Vue de la photo en `pose()`, de cap 90°, composée ou non avec une voisine à 5 m derrière.
    fn vue_affichee(avec_voisine: bool) -> VueAffichee {
        let voisine = PoseDessus {
            hauteur: 2.4,
            sigma_inclinaison: coeur::dessus::pose::SigmaInclinaison::egale(2.0),
            ..pose()
        };
        VueAffichee {
            photo: "photo".to_owned(),
            pose: pose(),
            cadre: cadre(POSITION, 0.0, false, false),
            contour: Contour::Ellipse,
            voisines: if avec_voisine {
                vec![VoisineAffichee {
                    position: PointLocal {
                        est: 0.0,
                        nord: -5.0,
                    },
                    pose: voisine,
                    contour: Contour::Ellipse,
                }]
            } else {
                Vec::new()
            },
            maillage: None,
            positions_verifiees: true,
            ecart_restant: None,
        }
    }

    #[test]
    fn l_incertitude_n_est_composee_que_si_des_voisines_ont_servi() {
        let (a, b) = (
            PointLocal {
                est: -0.4,
                nord: 1.0,
            },
            PointLocal {
                est: 0.4,
                nord: 2.0,
            },
        );
        let seule = vue_affichee(false);
        let attendue =
            coeur::dessus::incertitude::erreur_affichee(a, b, &pose(), &seule.cadre, 1.0);
        assert_eq!(seule.erreur_affichee(a, b, 1.0), attendue);
        assert!(attendue.is_some());
        // Les deux bouts sont sous le véhicule de la photo affichée : la voisine, plus haute et moins sûre, les fournit
        let composee = vue_affichee(true)
            .erreur_affichee(a, b, 1.0)
            .expect("dans la vue");
        assert_ne!(Some(composee), attendue);
        // Hors du véhicule, la photo affichée garde ses points : seule la position relative s'ajoute... aux seuls
        // points de la voisine, donc rien ne change pour des points loin devant
        let (loin_a, loin_b) = (
            PointLocal {
                est: -0.4,
                nord: 9.0,
            },
            PointLocal {
                est: 0.4,
                nord: 10.0,
            },
        );
        assert_eq!(
            vue_affichee(true).erreur_affichee(loin_a, loin_b, 1.0),
            seule.erreur_affichee(loin_a, loin_b, 1.0)
        );
    }

    #[test]
    fn la_case_est_grisee_sans_voisine_possible_et_la_ligne_d_etat_suit_la_case() {
        let mut vue = VueDuDessus::default();
        assert!(!vue.vehicule_masque_possible(), "rien à composer");
        assert_eq!(vue.ligne_voisines(), None);
        vue.vehicule_masque = true;
        assert_eq!(vue.ligne_voisines(), None, "pas de scène : pas de ligne");
    }

    /// Vue composée d'une voisine, dont les poses ont cette origine d'inclinaison, avec cet écart restant.
    fn vue_recalee(origine: OrigineInclinaison, ecart_restant: Option<f64>) -> VueAffichee {
        let mut vue = vue_affichee(true);
        vue.pose.origine_inclinaison = origine;
        vue.voisines[0].pose.origine_inclinaison = origine;
        VueAffichee {
            ecart_restant,
            ..vue
        }
    }

    #[test]
    fn l_incertitude_recalee_ne_sert_qu_avec_des_voisines_recalees() {
        // Un bout sous le véhicule (la voisine le fournit), l'autre loin devant (la photo affichée)
        let (a, b) = (
            PointLocal {
                est: -0.4,
                nord: 1.0,
            },
            PointLocal {
                est: 0.4,
                nord: 9.0,
            },
        );
        let recalee = vue_recalee(OrigineInclinaison::Raccords, Some(0.03));
        let voisines: Vec<PhotoDessus> = recalee
            .voisines
            .iter()
            .map(|v| PhotoDessus::nouvelle(v.position, &v.pose, &v.contour))
            .collect();
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(ORIGINE, &recalee.pose, &recalee.contour),
            voisines: &voisines,
            sol: None,
        };
        let attendue = erreur_affichee_recalee(a, b, &photos, true, 0.03, &recalee.cadre, 1.0);
        assert!(attendue.is_some());
        assert_eq!(recalee.erreur_affichee(a, b, 1.0), attendue);
        // Sans recalage (pas d'écart restant), la composition d'avant
        let non_recalee = vue_recalee(OrigineInclinaison::Raccords, None);
        assert_ne!(non_recalee.erreur_affichee(a, b, 1.0), attendue);
        // Photo seule : l'écart restant ne change rien, la pose en usage sert
        let seule = VueAffichee {
            ecart_restant: Some(0.03),
            ..vue_affichee(false)
        };
        assert_eq!(
            seule.erreur_affichee(a, b, 1.0),
            vue_affichee(false).erreur_affichee(a, b, 1.0)
        );
    }

    #[test]
    fn les_reglettes_servent_aussi_quand_l_inclinaison_est_lue_sur_les_raccords() {
        let fiche = crate::photo::essais::fiche_a_360(Some(0.0));
        let mut scene = scene_d_essai(
            &fiche.id,
            Avancement::SansVoisine,
            OrigineInclinaison::Raccords,
        );
        scene.reglage = Reglage {
            tangage: 0.0,
            roulis: 0.5,
        };
        assert!(
            texte_inclinaison_reglee(&scene.pose, scene.reglage)
                .ends_with("(lue sur les raccords), réglée à la main")
        );
        assert!(
            texte_inclinaison_reglee(&scene.pose, Reglage::default())
                .ends_with("(lue sur les raccords)")
        );
        let vue = VueDuDessus {
            scene: Some(scene),
            ..VueDuDessus::default()
        };
        assert_eq!(vue.reglage(&fiche).map(|r| r.roulis), Some(0.5));
    }

    impl VueDuDessus {
        /// Vue allumée, avec la pose de `photo` et une correction du tangage à la main.
        pub fn allumee_pour_essai(photo: &str) -> Self {
            let mut scene =
                scene_d_essai(photo, Avancement::SansVoisine, OrigineInclinaison::Route);
            scene.reglage.tangage = 0.45;
            VueDuDessus {
                allumee: true,
                scene: Some(scene),
                ..VueDuDessus::default()
            }
        }
    }

    fn scene_d_essai(photo: &str, raccords: Avancement, origine: OrigineInclinaison) -> Scene {
        Scene {
            photo: photo.to_owned(),
            sd: None,
            complete: true,
            pose: PoseDessus {
                origine_inclinaison: origine,
                ..pose()
            },
            reglage: Reglage::default(),
            raccords,
            cadre: cadre(POSITION, 90.0, false, false),
            profil: None,
            contour: Contour::Ellipse,
            positions_verifiees: false,
            ecart_restant: None,
        }
    }

    #[test]
    fn le_calage_est_en_cours_tant_que_le_terrain_ou_les_raccords_ne_sont_pas_decides() {
        for origine in [OrigineInclinaison::Route, OrigineInclinaison::Niveau] {
            assert_eq!(etat_du_calage(false, true, origine), EtatCalage::EnCours);
            assert_eq!(etat_du_calage(true, false, origine), EtatCalage::EnCours);
            assert_eq!(etat_du_calage(false, false, origine), EtatCalage::EnCours);
        }
    }

    #[test]
    fn le_calage_fini_est_cale_ou_non_selon_l_origine_de_l_inclinaison() {
        for origine in [
            OrigineInclinaison::Verticales,
            OrigineInclinaison::VerticalesElargies,
            OrigineInclinaison::Route,
            OrigineInclinaison::Raccords,
        ] {
            assert_eq!(etat_du_calage(true, true, origine), EtatCalage::Calee);
        }
        for origine in [OrigineInclinaison::Profil, OrigineInclinaison::Niveau] {
            assert_eq!(etat_du_calage(true, true, origine), EtatCalage::NonCalee);
        }
    }

    #[test]
    fn la_photo_calee_n_existe_qu_avec_une_scene_et_suit_le_terrain_et_les_raccords() {
        let mut vue = VueDuDessus::default();
        assert!(vue.photo_calee().is_none());
        vue.scene = Some(scene_d_essai(
            "a",
            Avancement::SansVoisine,
            OrigineInclinaison::Route,
        ));
        // Terrain pas lu : en cours
        let calee = vue.photo_calee().expect("scène");
        assert_eq!(calee.photo, "a");
        assert_eq!(calee.etat, EtatCalage::EnCours);
        // Lecture échouée : terminal, l'inclinaison de la pose décide
        vue.echec = Some(("a".to_owned(), "panne".to_owned()));
        assert_eq!(vue.photo_calee().expect("scène").etat, EtatCalage::Calee);
        assert!(vue.photo_calee().expect("scène").maillage.is_none());
        // Pas de voisine utilisable, terrain lu en sol plat : terminal aussi, non calée sans inclinaison de la route
        vue.scene = Some(scene_d_essai(
            "a",
            Avancement::SansVoisine,
            OrigineInclinaison::Niveau,
        ));
        assert_eq!(vue.photo_calee().expect("scène").etat, EtatCalage::NonCalee);
        // Raccords encore en cours : la pose peut changer
        vue.scene = Some(scene_d_essai(
            "a",
            Avancement::EnAttente,
            OrigineInclinaison::Route,
        ));
        assert_eq!(vue.photo_calee().expect("scène").etat, EtatCalage::EnCours);
        // Terrain d'une autre photo : pas lu pour celle-ci
        vue.echec = Some(("b".to_owned(), "panne".to_owned()));
        vue.scene = Some(scene_d_essai(
            "a",
            Avancement::SansVoisine,
            OrigineInclinaison::Route,
        ));
        assert_eq!(vue.photo_calee().expect("scène").etat, EtatCalage::EnCours);
    }

    #[test]
    fn le_calage_seul_attend_l_affichage_avant_d_avancer() {
        let contexte = Context::default();
        let mut vue = VueDuDessus::default();
        // Ni vue ni demande : rien n'avance
        assert!(!vue.doit_tout_lire(&contexte, "a"));
        // Demande seule : on attend la durée d'affichage
        vue.demander_le_calage(true);
        assert!(!vue.doit_tout_lire(&contexte, "a"));
        vue.affichee_depuis = Some((
            "a".to_owned(),
            Instant::now() - ATTENTE_PREPARATION - Duration::from_millis(5),
        ));
        assert!(vue.doit_tout_lire(&contexte, "a"));
        // Une autre photo repart de zéro
        assert!(!vue.doit_tout_lire(&contexte, "b"));
        // La vue allumée n'attend pas
        vue.allumee = true;
        vue.affichee_depuis = None;
        assert!(vue.doit_tout_lire(&contexte, "c"));
        vue.demander_le_calage(false);
        assert!(vue.doit_tout_lire(&contexte, "c"));
    }

    #[test]
    fn le_delai_d_attente_est_celui_de_la_mesure_de_hauteur() {
        assert_eq!(reste_a_attendre(Duration::ZERO), Some(ATTENTE_PREPARATION));
        assert_eq!(reste_a_attendre(ATTENTE_PREPARATION), None);
        assert_eq!(reste_a_attendre(ATTENTE_PREPARATION * 2), None);
        assert_eq!(ATTENTE_PREPARATION, Duration::from_millis(700));
    }

    #[test]
    fn le_calage_seul_ne_rend_rien_et_ne_demande_pas_de_tuiles_hd() {
        let mut vue = VueDuDessus {
            scene: Some(scene_d_essai(
                "a",
                Avancement::SansVoisine,
                OrigineInclinaison::Route,
            )),
            vehicule_masque: true,
            ..VueDuDessus::default()
        };
        vue.demander_le_calage(true);
        // Vue éteinte, même case « Véhicule masqué » cochée : pas de dessin des voisines (donc pas de tuiles HD), pas de rendu
        assert!(!vue.masque_le_vehicule());
        let contexte = Context::default();
        assert!(!vue.doit_rendre(&contexte, 0, true, Instant::now()));
        assert!(vue.photo_calee().is_some(), "le calage reste disponible");
        vue.allumee = true;
        assert!(vue.masque_le_vehicule());
        vue.vehicule_masque = false;
        assert!(!vue.masque_le_vehicule());
        assert!(vue.doit_rendre(&contexte, 0, true, Instant::now()));
    }

    #[test]
    fn une_scene_qui_ne_sert_qu_a_masquer_le_vehicule_ne_donne_pas_de_photo_calee() {
        let vue = VueDuDessus {
            masque_dans_la_photo: true,
            scene: Some(Scene {
                complete: false,
                ..scene_d_essai("a", Avancement::NonDemande, OrigineInclinaison::Profil)
            }),
            ..VueDuDessus::default()
        };
        assert!(vue.photo_calee().is_none());
    }

    /// Photo du CD21 et ses deux voisines à 5 m, fiches et SD déjà en mémoire : la vue avance de quelques images, sans
    /// réseau tant que la scène n'est pas complète.
    struct BancDuMasque {
        vue: VueDuDessus,
        photo: PhotoOuverte,
        voisines: Voisines,
        preparations: Preparations,
        client: Arc<ClientWeb>,
    }

    impl BancDuMasque {
        fn nouveau(fournisseur: &str) -> Self {
            let fiche = Photo {
                fournisseurs: vec![fournisseur.to_owned()],
                ..fiche_affichee()
            };
            Self {
                vue: VueDuDessus::default(),
                photo: PhotoOuverte::ouvrir(fiche, 1, 2048, None),
                voisines: voisines_pretes(vec![
                    fiche_voisine("prec", -5.0),
                    fiche_voisine("suiv", 5.0),
                ]),
                preparations: Preparations::default(),
                client: client(),
            }
        }

        fn avancer(&mut self) {
            self.vue.avancer(
                &Context::default(),
                &self.client,
                Some(&mut self.photo),
                &mut self.preparations,
                &mut self.voisines,
                2048,
            );
        }
    }

    #[test]
    fn vue_eteinte_le_vehicule_se_masque_tout_de_suite_sans_rien_lire() {
        let mut banc = BancDuMasque::nouveau(coeur::dessus::contour::PRODUCTEUR_CD21);
        let table = [-1; ENTREES_MAX];
        banc.avancer();
        assert!(banc.vue.masquable() && banc.vue.scene.is_none(), "éteint");
        banc.vue.masque_dans_la_photo = true;
        banc.avancer();
        let id = banc.photo.fiche.id.clone();
        assert!(!banc.vue.masque_pret_pour(&id), "textures pas envoyées");
        assert_eq!(banc.vue.envois_des_voisines().len(), 2);
        assert!(banc.vue.masque_pret_pour(&id));
        assert!(!banc.vue.masque_pret_pour("autre"));
        assert!(!banc.vue.voisines.demandes().is_empty(), "tuiles HD");
        assert!(banc.vue.lecture.is_none(), "terrain pas demandé");
        assert!(
            !banc
                .vue
                .doit_rendre(&Context::default(), 0, true, Instant::now())
        );
        // Vue allumée, sa case décochée : elle ne compose pas les voisines, la visionneuse oui
        banc.vue.allumee = true;
        assert!(banc.vue.entrees(&table).unwrap().voisines.is_empty());
        assert_eq!(banc.vue.entrees_du_masque(None).unwrap().voisines.len(), 2);
        // Et l'inverse : sa case cochée, le bouton éteint
        (banc.vue.vehicule_masque, banc.vue.masque_dans_la_photo) = (true, false);
        assert_eq!(banc.vue.entrees(&table).unwrap().voisines.len(), 2);
        assert!(banc.vue.entrees_du_masque(None).is_none());
    }

    /// Grille lue sur une route qui monte de 5 % vers le nord, à `niveau` m sous la photo.
    fn grille_en_pente(niveau: f64) -> Grille {
        let cote = coeur::dessus::terrain::COTE_LECTURE;
        let altitude = |k: usize| niveau + 0.05 * ((k / cote) as f64 - (cote / 2) as f64);
        Grille::nouvelle(cote, (0..cote * cote).map(altitude).collect()).expect("grille")
    }

    /// Photo affichée depuis assez longtemps pour être regardée.
    fn regardee(id: &str) -> Option<(String, Instant)> {
        let depuis = Instant::now() - ATTENTE_PREPARATION - Duration::from_millis(5);
        Some((id.to_owned(), depuis))
    }

    #[test]
    fn le_terrain_se_lit_une_fois_la_photo_regardee_puis_celui_des_voisines() {
        let contexte = Context::default();
        let banc = BancDuMasque::nouveau(coeur::dessus::contour::PRODUCTEUR_CD21);
        let (mut vue, fiche, mut chargees) = (banc.vue, banc.photo.fiche.clone(), banc.voisines);
        vue.noter_la_photo_affichee(&fiche.id);
        assert!(!vue.photo_regardee(&contexte), "photo traversée");
        vue.affichee_depuis = regardee(&fiche.id);
        assert!(vue.photo_regardee(&contexte));
        vue.noter_la_photo_affichee("autre");
        assert!(
            !vue.photo_regardee(&contexte),
            "une autre photo repart de zéro"
        );
        let mut a_lire = |vue: &VueDuDessus| {
            vue.terrain_a_lire(&fiche, positions_des_voisines(&fiche, &mut chargees))
                .map(|(id, _)| id)
        };
        assert_eq!(a_lire(&vue).as_deref(), Some("affichee"));
        let en_cours = |id: &str| Some((id.to_owned(), Tache::lancer(&contexte, || Ok(None))));
        vue.lecture = en_cours("affichee");
        assert_eq!(a_lire(&vue), None);
        vue.lecture = en_cours("suiv");
        assert_eq!(
            a_lire(&vue).as_deref(),
            Some("affichee"),
            "elle passe devant"
        );
        vue.grilles.push(("affichee".to_owned(), None));
        assert_eq!(a_lire(&vue), None, "une lecture à la fois");
        vue.lecture = None;
        assert_eq!(a_lire(&vue).as_deref(), Some("suiv"));
        vue.grilles.push(("suiv".to_owned(), None));
        assert_eq!(a_lire(&vue).as_deref(), Some("prec"));
        vue.echec = Some(("prec".to_owned(), "panne".to_owned()));
        assert_eq!(a_lire(&vue), None, "pas de nouvel essai");
        vue.noter_la_photo_affichee("prec");
        assert!(vue.echec.is_none(), "sauf si elle s'affiche");
    }

    #[test]
    fn la_grille_de_la_photo_affichee_n_est_jamais_oubliee() {
        let mut vue = VueDuDessus::default();
        vue.noter_la_photo_affichee("a");
        vue.grilles = ["a", "b", "c"].map(|id| (id.to_owned(), None)).to_vec();
        vue.oublier_une_grille();
        let restantes: Vec<&str> = vue.grilles.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(restantes, ["a", "c"]);
    }

    #[test]
    fn vue_eteinte_le_vehicule_masque_suit_le_relief_lu_sauf_sur_un_pont() {
        let mut banc = BancDuMasque::nouveau(coeur::dessus::contour::PRODUCTEUR_CD21);
        banc.vue.masque_dans_la_photo = true;
        banc.photo.fiche.altitude_ellipsoidale = Some(350.0);
        let altitude = altitude_ngf_de(&banc.photo.fiche).expect("géoïde");
        let id = banc.photo.fiche.id.clone();
        for (au_dessus, pont) in [(2.0, false), (12.0, true)] {
            let grille = grille_en_pente(altitude - au_dessus);
            banc.vue.grilles = [id.as_str(), "prec", "suiv"]
                .map(|id| (id.to_owned(), Some(grille.clone())))
                .to_vec();
            banc.vue.terrain = None;
            banc.avancer();
            banc.vue.envois_des_voisines();
            let entrees = banc.vue.entrees_du_masque(None).expect("masque");
            let devant = PointLocal {
                est: 0.0,
                nord: 4.0,
            };
            let attendue = if pont { 0.0 } else { 0.2 };
            let hauteur = entrees.sous_le_vehicule().hauteur_du_sol(devant);
            assert!(
                (hauteur - attendue).abs() < 1e-6,
                "{au_dessus} m : {hauteur}"
            );
        }
    }

    #[test]
    fn au_changement_de_photo_le_vehicule_est_masque_des_la_premiere_image() {
        let Some((device, queue)) = peripherique() else {
            println!("aucun adaptateur graphique : essai non exécuté");
            return;
        };
        let mut banc = BancDuMasque::nouveau(coeur::dessus::contour::PRODUCTEUR_CD21);
        banc.photo = banc
            .photo
            .avec_sd(Some(image(64, 32, |_, _| [200, 150, 100])));
        banc.vue.masque_dans_la_photo = true;
        banc.avancer();
        assert!(
            banc.photo.panorama_pret().is_none(),
            "la photo s'envoie au dessin, après"
        );
        let mut rendu = RenduDessus::new(&device, &creer_disposition(&device), false, &queue);
        let masque = banc.vue.masque_de_cette_image(
            &Context::default(),
            (&device, &queue),
            &mut rendu,
            None,
        );
        assert!(masque.is_some());
        let (_, accords) = banc.vue.accords.expect("accords");
        assert!(
            accords.iter().all(|accord| *accord != Accord::default()),
            "couleurs accordées dès cette image : {accords:?}"
        );
    }

    #[test]
    fn sans_contour_releve_le_vehicule_ne_se_masque_pas_dans_la_photo() {
        let mut banc = BancDuMasque::nouveau("autre");
        banc.vue.masque_dans_la_photo = true;
        banc.avancer();
        assert!(!banc.vue.masquable() && banc.vue.scene.is_none());
    }

    #[test]
    fn eteindre_la_vue_garde_le_calage_demande_et_le_perd_sinon() {
        let mut vue = VueDuDessus::default();
        vue.demander_le_calage(true);
        vue.basculer();
        vue.echec = Some(("a".to_owned(), "panne".to_owned()));
        vue.scene = Some(scene_d_essai(
            "a",
            Avancement::SansVoisine,
            OrigineInclinaison::Route,
        ));
        vue.basculer();
        assert!(!vue.allumee);
        assert!(
            vue.scene.is_none(),
            "la scène est refaite à l'image suivante"
        );
        assert!(vue.echec.is_some(), "le calage demandé garde ce qui est lu");
        vue.basculer();
        vue.demander_le_calage(false);
        vue.basculer();
        assert!(vue.echec.is_none());
    }
}
