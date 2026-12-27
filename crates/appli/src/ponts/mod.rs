// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pont sous la photo affichée : son nom, ce qu'il franchit et sa hauteur de chute, lus en tâche de fond dès que la photo
//! est ouverte. Chaque pont n'est lu qu'une fois, pour toutes ses photos.
//!
//! La chute vient d'abord du terrain, en une seconde, puis du nuage LiDAR HD, plus précis mais plus long à lire.

mod lecture;

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::pont::chute::Tablier as TablierDuNuage;
use coeur::pont::{self, Identite};
use coeur::profil::Troncon;
use coeur::triangulation::{ERREUR_LIDAR, ERREUR_RGE_ALTI};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme::nombre;
use services::ClientWeb;
use services::altimetrie::SourceAltimetrie;
use services::panoramax::{Photo, distance_m};
use services::voirie::{TronconRoute, troncons_autour};

use crate::profil::{sens_de_la_photo, troncon_local};
use lecture::{ChuteLue, RAYON};

/// Une zone de routes sert aux photos à cette distance de son centre (m) ; au-delà de la première, la suivante est lue.
const ZONE_A_RENOUVELER: f64 = 150.0;
const ZONE_UTILE: f64 = 250.0;
const ZONES_GARDEES: usize = 8;
/// Attente avant de relire un pont après l'échec d'un service.
const ATTENTE: Duration = Duration::from_secs(60);
/// ... et avant de relire les routes : en attendant, l'état « sur un pont » de la photo précédente reste retenu.
const ATTENTE_DES_ROUTES: Duration = Duration::from_secs(10);
/// Sous cette hauteur (m), le terrain ne se distingue pas du tablier.
const CHUTE_MIN: f64 = 0.5;
/// Incertitude (m) de la chute lue dans le nuage : tablier et dessous viennent du même relevé, deux lectures LiDAR.
const INCERTITUDE_DU_NUAGE: f64 = ERREUR_LIDAR * std::f64::consts::SQRT_2;
/// Incertitudes (m) de la chute lue dans le terrain, d'après son écart au nuage sur 25 ponts essayés le 22/12/2026 : 0,17 m
/// au plus si le terrain contient le tablier, 0,35 m au plus s'il est déduit de la route de part et d'autre ; arrondies
/// au-dessus.
const INCERTITUDE_TABLIER_LU: f64 = 0.2;
const INCERTITUDE_TABLIER_DEDUIT: f64 = 0.4;
/// S'y ajoute (m), quand le terrain vient du RGE ALTI : une différence de deux altitudes.
const INCERTITUDE_DU_RGE_ALTI: f64 = ERREUR_RGE_ALTI * std::f64::consts::SQRT_2;
/// Longueur (m) au-delà de laquelle le niveau déduit de la route n'est plus qu'une estimation : écart au nuage jusqu'à
/// 1,7 m sur 9 ponts de 57 à 108 m.
const PONT_LONG: f64 = 40.0;

struct Zone {
    centre: LonLat,
    troncons: Vec<TronconRoute>,
}

/// Résultat à lire une fois, ou à relire après un échec.
enum Lecture<T> {
    AFaire,
    Echec(Instant),
    Faite(T),
}

impl<T> Lecture<T> {
    fn est_a_faire(&self) -> bool {
        match self {
            Self::AFaire => true,
            Self::Echec(quand) => quand.elapsed() >= ATTENTE,
            Self::Faite(_) => false,
        }
    }

    /// Temps restant avant de relire, après un échec récent.
    fn reste_avant_essai(&self) -> Option<Duration> {
        match self {
            Self::Echec(quand) => reste(*quand, ATTENTE),
            _ => None,
        }
    }
}

/// Temps restant avant la fin de `attente`, commencée à `debut` ; `None` si elle est finie.
fn reste(debut: Instant, attente: Duration) -> Option<Duration> {
    attente
        .checked_sub(debut.elapsed())
        .filter(|reste| !reste.is_zero())
}

impl<T> From<Result<T, String>> for Lecture<T> {
    fn from(resultat: Result<T, String>) -> Self {
        resultat.map_or_else(|_| Self::Echec(Instant::now()), Self::Faite)
    }
}

/// Lecture en cours pour un pont, une seule à la fois.
struct Atelier<T>(Option<(usize, Tache<Result<T, String>>)>);

impl<T: Send + 'static> Atelier<T> {
    /// Vrai si aucune tâche n'est en cours dans l'atelier.
    fn est_libre(&self) -> bool {
        self.0.is_none()
    }

    /// Lance `calcul` pour le pont de rang `rang`, si rien n'est en cours.
    fn lancer(
        &mut self,
        contexte: &Context,
        rang: usize,
        calcul: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        if self.0.is_none() {
            self.0 = Some((rang, Tache::lancer(contexte, calcul)));
        }
    }

    /// Abandonne la lecture en cours si elle porte sur le pont de rang `rang`.
    fn oublier(&mut self, rang: usize) {
        if self.0.as_ref().is_some_and(|(lu, _)| *lu == rang) {
            self.0 = None;
        }
    }

    /// Rang du pont et résultat, quand la lecture a fini.
    fn relever(&mut self) -> Option<(usize, Result<T, String>)> {
        let (rang, tache) = self.0.as_mut()?;
        let issue = (*rang, tache.relever_l_issue()?);
        self.0 = None;
        Some(issue)
    }
}

/// Pont rencontré pendant la session.
pub struct Pont {
    lignes: Vec<Vec<LonLat>>,
    /// Lignes des autres ponts des environs : leur tablier n'est pas le sien.
    voisins: Vec<Vec<LonLat>>,
    /// Largeur type de la chaussée (m).
    largeur: f64,
    /// Nom et franchissement connus à ce jour : incomplets tant que leur lecture n'est pas faite.
    identite: Option<Identite>,
    lecture_de_l_identite: Lecture<()>,
    terrain: Lecture<ChuteLue>,
    /// Le tablier lu dans le nuage et sa chute ; `None` si le nuage n'a pas de points de pont.
    nuage: Lecture<Option<TablierDuNuage>>,
    /// La chute a été demandée ; pendant que la séquence défile, elle ne l'est pas.
    mesure_demandee: bool,
}

/// Ce que l'on sait de la hauteur de chute.
#[derive(Clone, Debug, PartialEq)]
pub enum Chute {
    /// Pas encore demandée : la séquence défile.
    Inconnue,
    EnCours,
    /// Lue dans le terrain, le nuage la précisera.
    Provisoire(f64),
    Mesuree {
        hauteur: f64,
        /// `None` : simple estimation.
        incertitude: Option<f64>,
        methode: String,
    },
    /// Le terrain sous le pont ne se distingue pas du tablier.
    TropFaible,
    Injoignable,
}

enum Situation {
    Hors,
    /// Rang du pont dans [`Ponts::connus`].
    Sur(usize),
}

pub struct Ponts {
    client: Arc<ClientWeb>,
    zones: Vec<Zone>,
    zone_en_lecture: Option<Tache<Result<Zone, String>>>,
    echec_de_zone: Option<Instant>,
    /// Photo affichée, avec le sens de la route ; `None` pour la situation tant que les routes ne sont pas lues.
    photo: Option<(String, Option<f64>, Option<Situation>)>,
    connus: Vec<Pont>,
    identites: Atelier<(Identite, bool)>,
    terrains: Atelier<ChuteLue>,
    nuages: Atelier<Option<TablierDuNuage>>,
}

impl Ponts {
    pub fn new(client: Arc<ClientWeb>) -> Self {
        Self {
            client,
            zones: Vec::new(),
            zone_en_lecture: None,
            echec_de_zone: None,
            photo: None,
            connus: Vec::new(),
            identites: Atelier(None),
            terrains: Atelier(None),
            nuages: Atelier(None),
        }
    }

    /// La photo `id` est-elle posée sur un pont ? `None` tant que les routes autour d'elle ne sont pas lues.
    pub fn sur_un_pont(&self, id: &str) -> Option<bool> {
        self.situation(id)
            .map(|situation| matches!(situation, Situation::Sur(_)))
    }

    /// Le pont sous la photo `id`, une fois nommé.
    pub fn sous(&self, id: &str) -> Option<&Pont> {
        match self.situation(id)? {
            Situation::Hors => None,
            Situation::Sur(rang) => Some(&self.connus[*rang]).filter(|p| p.identite.is_some()),
        }
    }

    /// Points du tablier sous la photo `id` (Lambert 93, altitude IGN69), une fois lus dans le nuage.
    pub fn points_du_tablier(&self, id: &str) -> Option<&[[f64; 3]]> {
        let Situation::Sur(rang) = self.situation(id)? else {
            return None;
        };
        match &self.connus[*rang].nuage {
            Lecture::Faite(Some(tablier)) => Some(&tablier.points),
            _ => None,
        }
    }

    fn situation(&self, id: &str) -> Option<&Situation> {
        let (photo, _, situation) = self.photo.as_ref()?;
        situation.as_ref().filter(|_| photo == id)
    }

    /// À chaque image : relève les lectures et lance la suivante pour la photo affichée. Pendant que la séquence défile,
    /// les ponts sont nommés mais pas mesurés.
    pub fn avancer(&mut self, contexte: &Context, photo: Option<&Photo>, defilement: bool) {
        self.relever();
        let Some(photo) = photo else {
            self.photo = None;
            return;
        };
        self.lire_les_routes(contexte, photo.position);
        self.situer(photo);
        if let Some((_, _, Some(Situation::Sur(rang)))) = self.photo {
            self.lire_le_pont(contexte, photo.position, rang, defilement);
        }
        // Rien d'autre ne réveillerait l'interface au repos.
        if let Some(reste) = self.reste_avant_essai() {
            contexte.request_repaint_after(reste);
        }
    }

    /// Temps restant avant le prochain essai d'une lecture qui a échoué, pour la photo affichée.
    fn reste_avant_essai(&self) -> Option<Duration> {
        let routes = self
            .echec_de_zone
            .and_then(|quand| reste(quand, ATTENTE_DES_ROUTES));
        let pont = match self.photo {
            Some((_, _, Some(Situation::Sur(rang)))) => {
                let pont = &self.connus[rang];
                [
                    pont.lecture_de_l_identite.reste_avant_essai(),
                    pont.terrain.reste_avant_essai(),
                    pont.nuage.reste_avant_essai(),
                ]
            }
            _ => [None; 3],
        };
        pont.into_iter().chain([routes]).flatten().min()
    }

    fn relever(&mut self) {
        if let Some(resultat) = self
            .zone_en_lecture
            .as_mut()
            .and_then(Tache::relever_l_issue)
        {
            self.zone_en_lecture = None;
            match resultat {
                Ok(zone) => {
                    self.echec_de_zone = None;
                    self.garder_la_zone(zone);
                }
                Err(_) => self.echec_de_zone = Some(Instant::now()),
            }
        }
        if let Some((rang, resultat)) = self.identites.relever() {
            let pont = &mut self.connus[rang];
            pont.lecture_de_l_identite = match resultat {
                Ok((identite, complet)) => {
                    pont.identite = Some(identite);
                    Lecture::from(complet.then_some(()).ok_or_else(String::new))
                }
                Err(raison) => Lecture::from(Err(raison)),
            };
        }
        if let Some((rang, resultat)) = self.terrains.relever() {
            self.connus[rang].terrain = resultat.into();
        }
        if let Some((rang, resultat)) = self.nuages.relever() {
            self.connus[rang].nuage = resultat.into();
        }
    }

    fn garder_la_zone(&mut self, zone: Zone) {
        if self.zones.len() >= ZONES_GARDEES {
            self.zones.remove(0);
        }
        self.zones.push(zone);
        // Elle peut trancher pour la photo affichée.
        if let Some((_, _, situation)) = &mut self.photo {
            *situation = None;
        }
    }

    /// Zone de routes la plus proche de `position`, et sa distance (m).
    fn zone(&self, position: LonLat) -> Option<(&Zone, f64)> {
        self.zones
            .iter()
            .map(|zone| (zone, distance_m(zone.centre, position)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn lire_les_routes(&mut self, contexte: &Context, centre: LonLat) {
        let deja_lues = self
            .zone(centre)
            .is_some_and(|(_, distance)| distance <= ZONE_A_RENOUVELER);
        let echec_recent = self
            .echec_de_zone
            .is_some_and(|quand| reste(quand, ATTENTE_DES_ROUTES).is_some());
        if deja_lues || echec_recent || self.zone_en_lecture.is_some() {
            return;
        }
        let client = Arc::clone(&self.client);
        self.zone_en_lecture = Some(Tache::lancer(contexte, move || {
            let troncons = troncons_autour(&client, centre, RAYON)?;
            Ok(Zone { centre, troncons })
        }));
    }

    /// Cherche le pont sous la photo, si elle, son sens ou les routes connues ont changé.
    fn situer(&mut self, photo: &Photo) {
        let sens = sens_de_la_photo(photo);
        if let Some((id, deja, Some(_))) = &self.photo
            && *id == photo.id
            && *deja == sens
        {
            return;
        }
        let situation = self
            .zone(photo.position)
            .filter(|(_, distance)| *distance <= ZONE_UTILE)
            .map(|(zone, _)| pont_de_la_zone(zone, photo.position, sens))
            .map(|pont| pont.map_or(Situation::Hors, |pont| Situation::Sur(self.retenir(pont))));
        self.photo = Some((photo.id.clone(), sens, situation));
    }

    /// Rang du pont parmi les ponts connus ; ajouté s'il est nouveau, complété si cette vue en montre une autre partie : un
    /// long viaduc ne tient pas dans une seule zone de routes.
    fn retenir(&mut self, mut pont: Pont) -> usize {
        let connu = self
            .connus
            .iter()
            .position(|connu| connu.lignes.iter().any(|l| pont.lignes.contains(l)));
        match connu {
            Some(rang) => {
                let connues = &self.connus[rang].lignes;
                if pont.lignes.iter().any(|l| !connues.contains(l)) {
                    let deja_vues: Vec<_> = connues
                        .iter()
                        .filter(|l| !pont.lignes.contains(l))
                        .cloned()
                        .collect();
                    let anciens_voisins: Vec<_> = self.connus[rang]
                        .voisins
                        .iter()
                        .filter(|l| !pont.lignes.contains(l) && !pont.voisins.contains(l))
                        .cloned()
                        .collect();
                    pont.voisins.retain(|l| !deja_vues.contains(l));
                    pont.voisins.extend(anciens_voisins);
                    pont.lignes.extend(deja_vues);
                    self.connus[rang] = pont;
                    // Ce qui est en train d'être lu ne vaut que pour la partie déjà vue.
                    self.identites.oublier(rang);
                    self.terrains.oublier(rang);
                    self.nuages.oublier(rang);
                }
                rang
            }
            None => {
                self.connus.push(pont);
                self.connus.len() - 1
            }
        }
    }

    /// Lance ce qui manque sur le pont affiché, vu depuis la photo prise en `position`.
    fn lire_le_pont(
        &mut self,
        contexte: &Context,
        position: LonLat,
        rang: usize,
        defilement: bool,
    ) {
        let pont = &self.connus[rang];
        if pont.lecture_de_l_identite.est_a_faire()
            && self.identites.est_libre()
            && let Some((zone, _)) = self.zone(position)
        {
            let troncons = troncons_locaux(zone, position);
            let client = Arc::clone(&self.client);
            let sens = self.photo.as_ref().and_then(|(_, sens, _)| *sens);
            self.identites.lancer(contexte, rang, move || {
                let (alentours, complet) = lecture::alentours(&client, position);
                let pont = pont::sous_la_photo(&troncons, sens).ok_or("hors du pont")?;
                Ok((pont::identifier(&troncons, &pont, &alentours), complet))
            });
        }
        if defilement {
            return;
        }
        self.connus[rang].mesure_demandee = true;
        let pont = &self.connus[rang];
        if pont.terrain.est_a_faire() && self.terrains.est_libre() {
            let client = Arc::clone(&self.client);
            let (lignes, largeur) = (pont.lignes.clone(), pont.largeur);
            self.terrains.lancer(contexte, rang, move || {
                lecture::chute_du_terrain(&client, position, &lignes, largeur)
            });
        }
        let pont = &self.connus[rang];
        if pont.nuage.est_a_faire() && self.nuages.est_libre() {
            let client = Arc::clone(&self.client);
            let (lignes, voisins) = (pont.lignes.clone(), pont.voisins.clone());
            self.nuages.lancer(contexte, rang, move || {
                lecture::tablier_du_nuage(&client, position, &lignes, &voisins)
            });
        }
    }
}

fn troncons_locaux(zone: &Zone, origine: LonLat) -> Vec<Troncon> {
    zone.troncons
        .iter()
        .map(|troncon| troncon_local(troncon.clone(), origine))
        .collect()
}

/// Pont sous la photo prise en `position`, encore à lire.
fn pont_de_la_zone(zone: &Zone, position: LonLat, sens: Option<f64>) -> Option<Pont> {
    let troncons = troncons_locaux(zone, position);
    let rangs = pont::sous_la_photo(&troncons, sens)?;
    Some(Pont {
        lignes: rangs
            .iter()
            .map(|&i| zone.troncons[i].ligne.clone())
            .collect(),
        voisins: (0..troncons.len())
            .filter(|i| troncons[*i].niveau > 0 && !rangs.contains(i))
            .map(|i| zone.troncons[i].ligne.clone())
            .collect(),
        largeur: troncons[rangs[0]].largeur_type(),
        identite: None,
        lecture_de_l_identite: Lecture::AFaire,
        terrain: Lecture::AFaire,
        nuage: Lecture::AFaire,
        mesure_demandee: false,
    })
}

impl Pont {
    /// « Pont Joly (D954) ».
    pub fn nom(&self) -> &str {
        self.identite.as_ref().map_or("Pont", |i| &i.nom)
    }

    /// « Au-dessus de l'Armançon ».
    pub fn franchi(&self) -> Option<&str> {
        self.identite.as_ref()?.franchi.as_deref()
    }

    /// La chute lue dans le nuage, sinon dans le terrain.
    pub fn chute(&self) -> Chute {
        let nuage_attendu = matches!(self.nuage, Lecture::AFaire);
        if let Lecture::Faite(Some(TablierDuNuage {
            chute: Some(chute), ..
        })) = &self.nuage
        {
            return mesuree(
                chute.hauteur,
                Some(INCERTITUDE_DU_NUAGE),
                "nuage LiDAR HD".to_owned(),
            );
        }
        match &self.terrain {
            Lecture::AFaire if !self.mesure_demandee => Chute::Inconnue,
            Lecture::AFaire => Chute::EnCours,
            // Sous le seuil, une première valeur ne dit rien : le nuage tranchera.
            Lecture::Faite(lue) if nuage_attendu && lue.chute.hauteur < CHUTE_MIN => Chute::EnCours,
            Lecture::Faite(lue) if nuage_attendu => Chute::Provisoire(lue.chute.hauteur),
            Lecture::Faite(lue) => mesuree_dans_le_terrain(lue),
            Lecture::Echec(_) if nuage_attendu => Chute::EnCours,
            Lecture::Echec(_) => Chute::Injoignable,
        }
    }
}

fn mesuree_dans_le_terrain(lue: &ChuteLue) -> Chute {
    let (incertitude, tablier) = if lue.chute.tablier_lu {
        (Some(INCERTITUDE_TABLIER_LU), "qui contient le tablier")
    } else if lue.chute.longueur > PONT_LONG {
        (None, "simple estimation à 2 m près car le pont est long")
    } else {
        (
            Some(INCERTITUDE_TABLIER_DEDUIT),
            "niveau du tablier déduit de la route",
        )
    };
    let (modele, incertitude) = match lue.source {
        SourceAltimetrie::LidarHd => ("terrain LiDAR HD", incertitude),
        SourceAltimetrie::RgeAlti => (
            "terrain RGE ALTI, moins précis que le LiDAR HD",
            incertitude.map(|i| i.hypot(INCERTITUDE_DU_RGE_ALTI)),
        ),
    };
    mesuree(
        lue.chute.hauteur,
        incertitude,
        format!("{modele}, {tablier}"),
    )
}

fn mesuree(hauteur: f64, incertitude: Option<f64>, methode: String) -> Chute {
    if hauteur < CHUTE_MIN {
        return Chute::TropFaible;
    }
    Chute::Mesuree {
        hauteur,
        incertitude,
        methode,
    }
}

impl Chute {
    /// « 12,4 m ± 0,1 m », « ≈ 12,3 m », sinon pourquoi elle manque.
    pub fn texte(&self) -> String {
        match self {
            Self::Inconnue => "à l'arrêt de la lecture".to_owned(),
            Self::EnCours => "calcul en cours…".to_owned(),
            Self::Provisoire(hauteur)
            | Self::Mesuree {
                hauteur,
                incertitude: None,
                ..
            } => format!("≈ {} m", nombre(*hauteur, 1)),
            Self::Mesuree {
                hauteur,
                incertitude: Some(incertitude),
                ..
            } => format!("{} m ± {} m", nombre(*hauteur, 1), nombre(*incertitude, 1)),
            Self::TropFaible => "non mesurable".to_owned(),
            Self::Injoignable => "altitude non reçue".to_owned(),
        }
    }

    /// Explication, pour une infobulle.
    pub fn explication(&self) -> String {
        match self {
            Self::Inconnue => "Elle n'est pas lue pendant que la séquence défile".to_owned(),
            Self::EnCours => "Lecture du terrain sous le pont".to_owned(),
            Self::Provisoire(_) => {
                "Première valeur, d'après le terrain ; le nuage LiDAR HD la précise en quelques secondes"
                    .to_owned()
            }
            Self::Mesuree { methode, .. } => format!(
                "Plus grande hauteur entre le tablier et ce qui est dessous, sur toute la longueur du pont et jusqu'à 5 m de \
                 son bord, sans le garde-corps. Méthode : {methode}. Au-dessus de l'eau : niveau le jour du relevé, pas le \
                 fond."
            ),
            Self::TropFaible => {
                "Le terrain sous le pont ne se distingue pas du tablier : buse ou végétation".to_owned()
            }
            Self::Injoignable => {
                "L'IGN n'a pas donné l'altitude du terrain sous le pont ; nouvel essai dans une minute".to_owned()
            }
        }
    }
}

#[cfg(test)]
pub mod essais {
    use coeur::pont::terrain::ChuteDuTerrain;
    use services::Application;

    use super::*;

    /// Pont mesuré par le nuage.
    pub fn pont_joly() -> Pont {
        Pont {
            lignes: Vec::new(),
            voisins: Vec::new(),
            largeur: 6.0,
            identite: Some(Identite {
                nom: "Pont Joly (D954)".to_owned(),
                franchi: Some("Au-dessus de l'Armançon".to_owned()),
            }),
            lecture_de_l_identite: Lecture::Faite(()),
            terrain: Lecture::AFaire,
            nuage: Lecture::Faite(Some(TablierDuNuage {
                cases: Vec::new(),
                points: Vec::new(),
                chute: Some(coeur::pont::chute::Chute {
                    hauteur: 12.4,
                    dessous: coeur::pont::chute::Dessous::Sol,
                }),
            })),
            mesure_demandee: true,
        }
    }

    fn du_terrain(hauteur: f64, tablier_lu: bool, longueur: f64) -> ChuteLue {
        ChuteLue {
            chute: ChuteDuTerrain {
                hauteur,
                tablier_lu,
                longueur,
            },
            source: SourceAltimetrie::LidarHd,
        }
    }

    #[test]
    fn la_chute_du_terrain_attend_celle_du_nuage_puis_la_remplace_a_defaut() {
        let mut pont = pont_joly();
        assert_eq!(pont.chute().texte(), "12,4 m ± 0,1 m");
        pont.nuage = Lecture::AFaire;
        assert_eq!(pont.chute(), Chute::EnCours);
        pont.terrain = Lecture::Faite(du_terrain(12.1, false, 20.0));
        assert_eq!(pont.chute().texte(), "≈ 12,1 m");
        pont.terrain = Lecture::Faite(du_terrain(-0.2, false, 20.0));
        assert_eq!(pont.chute(), Chute::EnCours, "le nuage tranchera");
        pont.terrain = Lecture::Faite(du_terrain(12.1, false, 20.0));
        for nuage in [Lecture::Faite(None), Lecture::Echec(Instant::now())] {
            pont.nuage = nuage;
            assert_eq!(pont.chute().texte(), "12,1 m ± 0,4 m");
        }
        pont.terrain = Lecture::Faite(du_terrain(6.2, false, 74.0));
        assert_eq!(pont.chute().texte(), "≈ 6,2 m", "pont long");
        pont.terrain = Lecture::Faite(du_terrain(4.6, true, 20.0));
        assert_eq!(pont.chute().texte(), "4,6 m ± 0,2 m");
        pont.terrain = Lecture::Faite(du_terrain(0.2, true, 20.0));
        assert_eq!(pont.chute(), Chute::TropFaible);
        pont.terrain = Lecture::Echec(Instant::now());
        assert_eq!(pont.chute(), Chute::Injoignable);
    }

    #[test]
    fn le_rge_alti_est_nomme_et_elargit_l_incertitude() {
        let mut pont = pont_joly();
        pont.nuage = Lecture::Faite(None);
        for (tablier_lu, attendu) in [(true, "4,6 m ± 0,5 m"), (false, "4,6 m ± 0,6 m")] {
            pont.terrain = Lecture::Faite(ChuteLue {
                source: SourceAltimetrie::RgeAlti,
                ..du_terrain(4.6, tablier_lu, 20.0)
            });
            let chute = pont.chute();
            assert_eq!(chute.texte(), attendu);
            assert!(chute.explication().contains("RGE ALTI"));
        }
    }

    #[test]
    fn apres_un_echec_le_prochain_essai_est_programme() {
        let mut ponts = ponts();
        assert_eq!(ponts.reste_avant_essai(), None);
        ponts.connus.push(Pont {
            terrain: Lecture::Echec(Instant::now()),
            ..pont_joly()
        });
        ponts.photo = Some(("a".to_owned(), None, Some(Situation::Sur(0))));
        let pont = ponts.reste_avant_essai().expect("relecture du pont");
        assert!(pont > ATTENTE_DES_ROUTES && pont <= ATTENTE);
        ponts.echec_de_zone = Some(Instant::now());
        let routes = ponts.reste_avant_essai().expect("relecture des routes");
        assert!(routes <= ATTENTE_DES_ROUTES);
    }

    #[test]
    fn la_chute_n_est_pas_annoncee_tant_que_la_sequence_defile() {
        let mut pont = pont_joly();
        (pont.nuage, pont.mesure_demandee) = (Lecture::AFaire, false);
        assert_eq!(pont.chute(), Chute::Inconnue);
    }

    fn ponts() -> Ponts {
        let application = Application {
            dossier_cache: "visura-essais",
            agent: "Visura/essais",
        };
        Ponts::new(Arc::new(ClientWeb::avec_cache_defaut(application).0))
    }

    /// Route nord-sud autour de 47° N : un pont de 20 m entre deux tronçons au sol.
    fn zone() -> Zone {
        let troncon = |de: f64, a: f64, niveau: i32| TronconRoute {
            ligne: [de, a]
                .map(|m| LonLat {
                    lon: 5.0,
                    lat: 47.0 + m / 111_200.0,
                })
                .to_vec(),
            nom: Some("D954".to_owned()),
            rue: None,
            nature: "Route à 1 chaussée".to_owned(),
            importance: "4".to_owned(),
            niveau,
            carrossable: true,
        };
        Zone {
            centre: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            troncons: vec![
                troncon(-80.0, -10.0, 0),
                troncon(-10.0, 10.0, 1),
                troncon(10.0, 80.0, 0),
            ],
        }
    }

    #[test]
    fn les_photos_voisines_partagent_les_routes_et_le_pont_deja_lus() {
        let mut ponts = ponts();
        let photo = |id: &str, m: f64| {
            let mut fiche = crate::photo::essais::photo_pour_essai(Some(0.0)).fiche;
            id.clone_into(&mut fiche.id);
            fiche.position.lon = 5.0;
            fiche.position.lat = 47.0 + m / 111_200.0;
            fiche
        };
        let premiere = photo("a", -5.0);
        ponts.situer(&premiere);
        assert_eq!(ponts.sur_un_pont("a"), None, "routes pas encore lues");
        ponts.garder_la_zone(zone());
        for (fiche, attendu) in [
            (premiere, true),
            (photo("b", 5.0), true),
            (photo("c", 50.0), false),
        ] {
            ponts.situer(&fiche);
            assert_eq!(ponts.sur_un_pont(&fiche.id), Some(attendu));
        }
        assert_eq!(ponts.connus.len(), 1);
        assert_eq!(
            ponts.sur_un_pont("a"),
            None,
            "réponse de la seule photo affichée"
        );
        // Trop loin de la zone lue : on ne tranche pas.
        ponts.situer(&photo("d", 400.0));
        assert_eq!(ponts.sur_un_pont("d"), None);
    }

    #[test]
    fn la_mesure_d_un_pont_vu_en_partie_est_oubliee_quand_il_est_vu_en_entier() {
        let ligne = |lat: f64| vec![LonLat { lon: 5.0, lat }; 2];
        let pont = |lignes: Vec<Vec<LonLat>>| Pont {
            lignes,
            ..pont_joly()
        };
        let mut ponts = ponts();
        let rang = ponts.retenir(pont(vec![ligne(47.0)]));
        ponts
            .terrains
            .lancer(&Context::default(), rang, || Err(String::new()));
        assert_eq!(ponts.retenir(pont(vec![ligne(47.0)])), rang);
        assert!(ponts.terrains.0.is_some(), "même pont : la mesure continue");
        assert_eq!(ponts.retenir(pont(vec![ligne(47.0), ligne(47.1)])), rang);
        assert!(ponts.terrains.0.is_none());
        // Autre moitié d'un viaduc : les deux vues sont réunies, et la première n'enlève plus rien.
        assert_eq!(ponts.retenir(pont(vec![ligne(47.2), ligne(47.1)])), rang);
        assert_eq!(ponts.connus[rang].lignes.len(), 3);
        assert_eq!(ponts.retenir(pont(vec![ligne(47.0), ligne(47.1)])), rang);
        assert_eq!(ponts.connus[rang].lignes.len(), 3);
    }

    #[test]
    fn retenir_conserve_les_anciens_voisins_lors_de_la_fusion() {
        let ligne = |lat: f64| vec![LonLat { lon: 5.0, lat }; 2];
        let pont = |lignes: Vec<Vec<LonLat>>, voisins: Vec<Vec<LonLat>>| Pont {
            lignes,
            voisins,
            ..pont_joly()
        };
        let mut ponts = ponts();
        let voisin_ancien = ligne(48.0);
        let voisin_nouveau = ligne(48.1);
        let rang = ponts.retenir(pont(vec![ligne(47.0)], vec![voisin_ancien.clone()]));
        assert_eq!(
            ponts.retenir(pont(
                vec![ligne(47.0), ligne(47.1)],
                vec![voisin_nouveau.clone()]
            )),
            rang
        );
        let voisins = &ponts.connus[rang].voisins;
        assert!(voisins.contains(&voisin_ancien));
        assert!(voisins.contains(&voisin_nouveau));
    }

    /// Vrai sur les tabliers, faux sur la D70.
    #[test]
    #[ignore = "réseau : Panoramax et BD TOPO"]
    fn les_photos_reelles_sur_un_pont_sont_reconnues() {
        let client = ponts().client;
        for (id, attendu) in [
            ("e549b0f5-c0f6-4a0b-9839-0139ff84eb0f", true),
            ("5017dfed-3442-4b65-96c1-0ab1b7c1b9f9", true),
            ("7af95369-e007-4f15-b189-a908a82a78c7", false),
        ] {
            let photo = services::panoramax::photo_par_id(&client, id).expect("fiche");
            let zone = Zone {
                centre: photo.position,
                troncons: troncons_autour(&client, photo.position, RAYON).expect("routes"),
            };
            let pont = pont_de_la_zone(&zone, photo.position, sens_de_la_photo(&photo));
            assert_eq!(pont.is_some(), attendu, "photo {id}");
        }
    }
}
