// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! État de la vue du dessus (conception : `docs/VUE-DU-DESSUS.md`) : interrupteur et cases, lecture du terrain en tâche
//! de fond, pose de la caméra, réglettes, clé du rendu. Aucun calcul ici : la pose, le terrain et le cadre viennent de
//! `coeur::dessus`, le rendu de `rendu_dessus`. Les réglettes sont retenues par séquence (`reglage_dessus`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::dessus::cadre::{Cadre, axe_de_la_route, cadre};
use coeur::dessus::pose::{
    Connu, OrigineHauteur, OrigineInclinaison, PoseDessus, RaisonSolPlat, Reglage, part_du_devers,
    poser, tangage_retenu,
};
use coeur::dessus::profils::{Profil, profil_de};
use coeur::dessus::terrain::{Grille, TerrainDessus};
use eframe::egui::{Context, TextureId};
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme::{nombre, nombre_signe};
use services::ClientWeb;
use services::panoramax::Photo;

use crate::lectures::{est_a_360, lire_terrain_dessus};
use crate::photo::PhotoOuverte;
use crate::preparation::Preparations;
use crate::reglage_dessus::Reglages;
use crate::rendu_dessus::Entrees;
use crate::table_couches::ENTREES_MAX;

/// Grilles de terrain gardées, une par photo (comme le site : les 8 dernières photos).
const GRILLES_GARDEES: usize = 8;
/// Délai minimal entre deux rendus quand seules des tuiles HD arrivent (valeur de départ, à ajuster à l'essai).
const INTERVALLE_RENDU: Duration = Duration::from_millis(250);
/// Plus grande dimension de texture que demande la « Haute résolution » (4 096 px pour 30 m).
pub const TEXTURE_HAUTE_RESOLUTION: u32 = 4096;

/// La photo peut-elle être vue du dessus : à 360° et munie de son cap.
pub fn possible(photo: &PhotoOuverte) -> bool {
    est_a_360(&photo.fiche) && photo.fiche.cap_de_mesure().is_some()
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
}

/// Ce qui est connu de la vue à cette image : pose, cadre et profil retenu.
struct Scene {
    photo: String,
    pose: PoseDessus,
    cadre: Cadre,
    profil: Option<&'static Profil>,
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
}

impl CleRendu {
    /// Même vue, aux tuiles HD près.
    fn meme_vue(&self, autre: &CleRendu) -> bool {
        Self {
            images_hd: autre.images_hd,
            ..self.clone()
        } == *autre
    }
}

/// Que faire du rendu : rien, le refaire, ou le refaire plus tard (tuiles HD qui arrivent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Inutile,
    Maintenant,
    Dans(Duration),
}

/// Décision d'après la clé du dernier rendu, la nouvelle clé et l'instant du dernier rendu : un changement de la vue se
/// rend tout de suite, une simple arrivée de tuiles au plus toutes les [`INTERVALLE_RENDU`].
fn decider(
    derniere: Option<(&CleRendu, Instant)>,
    cle: &CleRendu,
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
    match INTERVALLE_RENDU.checked_sub(ecoule) {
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

/// La vue du dessus telle qu'elle est affichée sur la carte : sa photo (UUID entier), sa pose et son cadre, ceux du
/// dernier rendu. Sert aux mesures de la carte.
#[derive(Clone, Debug, PartialEq)]
pub struct VueAffichee {
    pub photo: String,
    pub pose: PoseDessus,
    pub cadre: Cadre,
}

/// Ce que montrent les réglettes de l'onglet pour la photo affichée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reglettes {
    pub reglage: Reglage,
    /// Tangage en usage (degrés) : celui des réglettes, sinon celui du profil, sinon 0.
    pub tangage_en_usage: f64,
    /// L'inclinaison vient des verticales de la photo : les réglettes n'ont pas d'effet.
    pub grisees: bool,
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
}

#[derive(Default)]
pub struct VueDuDessus {
    pub allumee: bool,
    pub sol_plat: bool,
    pub image_complete: bool,
    pub haute_resolution: bool,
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
    texture: Option<TextureId>,
    /// Réglettes de tangage et de roulis, retenues par séquence.
    pub reglages: Reglages,
}

impl VueDuDessus {
    /// Allume ou éteint la vue. Éteinte, plus rien n'est lu ni calculé et rien ne reste sur la carte.
    pub fn basculer(&mut self) {
        self.allumee = !self.allumee;
        if !self.allumee {
            self.lecture = None;
            self.echec = None;
            self.scene = None;
            self.cle_en_attente = None;
            self.dernier_rendu = None;
        }
    }

    /// « Haute résolution » effectivement rendue : cochée, et acceptée par la carte graphique.
    fn haute_resolution_effective(&self, limite_texture: u32) -> bool {
        self.haute_resolution && limite_texture >= TEXTURE_HAUTE_RESOLUTION
    }

    /// À chaque image : lance la préparation de la photo et la lecture du terrain, relève leurs résultats, puis pose la
    /// caméra. Éteinte, ou sans photo utilisable, la vue n'a pas de scène.
    pub fn avancer(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        photo: Option<&PhotoOuverte>,
        preparations: &mut Preparations,
        limite_texture: u32,
    ) {
        self.scene = None;
        let Some(photo) = photo.filter(|photo| self.allumee && possible(photo)) else {
            return;
        };
        let (fiche, Some(cap)) = (&photo.fiche, photo.fiche.cap_de_mesure()) else {
            return;
        };
        preparations.preparer(contexte, client, fiche);
        self.relever_la_lecture();
        self.lire_le_terrain(contexte, client, fiche);
        self.calculer_le_terrain(&fiche.id, cap);
        self.scene = Some(self.composer(fiche, cap, preparations, limite_texture));
    }

    /// Garde la grille arrivée : les 8 dernières photos sont conservées.
    fn relever_la_lecture(&mut self) {
        let Some((id, tache)) = &mut self.lecture else {
            return;
        };
        let Some(resultat) = tache.relever() else {
            return;
        };
        let id = std::mem::take(id);
        self.lecture = None;
        match resultat {
            Ok(grille) => {
                if self.grilles.len() >= GRILLES_GARDEES {
                    self.grilles.remove(0);
                }
                self.grilles.push((id, grille));
            }
            Err(raison) => self.echec = Some((id, raison)),
        }
    }

    /// Lance la lecture de la grille de la photo si elle n'est ni gardée, ni en cours, ni échouée.
    fn lire_le_terrain(&mut self, contexte: &Context, client: &Arc<ClientWeb>, fiche: &Photo) {
        let connue = self.grilles.iter().any(|(id, _)| *id == fiche.id);
        let echouee = self.echec.as_ref().is_some_and(|(id, _)| *id == fiche.id);
        if connue || echouee || self.lecture.as_ref().is_some_and(|(id, _)| *id == fiche.id) {
            return;
        }
        // Une lecture en cours pour une autre photo est abandonnée : son résultat serait ignoré.
        let (client, centre) = (Arc::clone(client), fiche.position);
        let tache = Tache::lancer(contexte, move || lire_terrain_dessus(&client, centre));
        self.lecture = Some((fiche.id.clone(), tache));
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
                TerrainCalcule {
                    photo: id.to_owned(),
                    cap,
                    version: self.versions_terrain,
                    valeur: TerrainDessus::calculer(grille, cap),
                }
            });
    }

    /// Vrai quand la lecture du terrain de la photo de la scène est finie : grille gardée (même absente) ou échec.
    pub fn terrain_lu(&self) -> bool {
        let Some(scene) = &self.scene else {
            return false;
        };
        self.grilles.iter().any(|(id, _)| *id == scene.photo)
            || self
                .echec
                .as_ref()
                .is_some_and(|(id, _)| *id == scene.photo)
    }

    /// Terrain de la photo `id`, s'il est entièrement en LiDAR HD et déjà lu.
    fn terrain_de(&self, id: &str) -> Option<&TerrainCalcule> {
        self.terrain.as_ref().filter(|t| t.photo == id)
    }

    /// Pose de la caméra et cadre de l'image d'après tout ce qui est connu de la photo.
    fn composer(
        &self,
        fiche: &Photo,
        cap: f64,
        preparations: &Preparations,
        limite_texture: u32,
    ) -> Scene {
        let calage = preparations.calage().photos.get(&fiche.id);
        let verifiee = preparations.precision(fiche);
        let hauteur_photo = verifiee.and_then(|r| r.hauteur_camera);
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
        let pose = poser(&Connu {
            position: fiche.position,
            cap,
            verticales: calage.and_then(|c| c.verticales.as_ref()),
            verticales_elargies: calage.and_then(|c| c.verticales_elargies.as_ref()),
            profil,
            hauteurs_sequence: &hauteurs_sequence,
            hauteur_photo,
            route: self.terrain_de(&fiche.id).map(|t| &t.valeur.route),
            case_sol_plat: self.sol_plat,
            sur_un_pont: preparations.sur_un_pont(),
            reglage: self.reglages.de(&fiche.id, fiche.sequence.as_deref()),
        });
        let axe = axe_de_la_route(
            fiche.position,
            fiche.precedente.as_ref().map(|v| v.position),
            fiche.suivante.as_ref().map(|v| v.position),
            cap,
        );
        Scene {
            photo: fiche.id.clone(),
            pose,
            cadre: cadre(
                fiche.position,
                axe,
                self.image_complete,
                self.haute_resolution_effective(limite_texture),
            ),
            profil,
        }
    }

    /// Faut-il refaire le rendu maintenant ? À n'appeler que le panorama de la photo étant dans la carte graphique ;
    /// `images_hd` : nombre d'images HD présentes. Si le rendu est à refaire plus tard (tuiles qui arrivent), redemande une
    /// image à ce moment-là.
    pub fn doit_rendre(
        &mut self,
        contexte: &Context,
        images_hd: usize,
        maintenant: Instant,
    ) -> bool {
        let Some(scene) = self.scene.as_ref() else {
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
        };
        let derniere = self
            .dernier_rendu
            .as_ref()
            .map(|(cle, quand)| (cle, *quand));
        match decider(derniere, &cle, maintenant) {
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

    /// Entrées du rendu de la scène courante, avec la table des tuiles HD de la visionneuse ; le terrain du maillage est
    /// absent en sol plat.
    pub fn entrees<'a>(&'a self, table: &'a [i32; ENTREES_MAX]) -> Option<Entrees<'a>> {
        let scene = self.scene.as_ref()?;
        let maillage = self
            .terrain_de(&scene.photo)
            .filter(|_| scene.pose.sol_plat.is_none())
            .map(|t| &t.valeur.maillage);
        Some(Entrees {
            pose: &scene.pose,
            cadre: &scene.cadre,
            maillage,
            table,
        })
    }

    /// Le rendu demandé par `doit_rendre` est fait : il est la référence des prochaines décisions.
    pub fn rendu_fait(&mut self, texture: Option<TextureId>, maintenant: Instant) {
        self.texture = texture;
        if let Some(cle) = self.cle_en_attente.take() {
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
        Some(VueAffichee {
            photo: cle.photo.clone(),
            pose: cle.pose,
            cadre: cle.cadre,
        })
    }

    /// Réglettes de la photo `fiche`, ou `None` si la vue n'a pas de scène pour elle.
    pub fn reglettes(&self, fiche: &Photo) -> Option<Reglettes> {
        let scene = self.scene.as_ref().filter(|s| s.photo == fiche.id)?;
        let reglage = self.reglages.de(&fiche.id, fiche.sequence.as_deref());
        Some(Reglettes {
            reglage,
            tangage_en_usage: tangage_retenu(scene.profil, reglage),
            grisees: matches!(
                scene.pose.origine_inclinaison,
                OrigineInclinaison::Verticales | OrigineInclinaison::VerticalesElargies
            ),
        })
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
            inclinaison: texte_inclinaison(&scene.pose),
            part_du_devers: self.texte_part_du_devers(scene),
        })
    }
}

fn texte_raison(raison: RaisonSolPlat) -> &'static str {
    match raison {
        RaisonSolPlat::Case => "case « Sol plat » cochée",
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
fn texte_inclinaison(pose: &PoseDessus) -> String {
    let (tangage, roulis) = pose.tangage_et_roulis();
    let origine = match pose.origine_inclinaison {
        OrigineInclinaison::Verticales => "verticales de la photo",
        OrigineInclinaison::VerticalesElargies => "verticales, seuil élargi",
        OrigineInclinaison::Route => "plan de la route",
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

#[cfg(test)]
mod tests {
    use super::*;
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

    fn cle(images_hd: usize) -> CleRendu {
        CleRendu {
            photo: "photo".to_owned(),
            pose: pose(),
            cadre: cadre(POSITION, 90.0, false, false),
            terrain: Some(1),
            images_hd,
        }
    }

    #[test]
    fn le_premier_rendu_se_fait_tout_de_suite() {
        assert_eq!(decider(None, &cle(0), Instant::now()), Decision::Maintenant);
    }

    #[test]
    fn sans_changement_le_rendu_n_est_pas_refait() {
        let (avant, maintenant) = (cle(3), Instant::now());
        assert_eq!(
            decider(Some((&avant, maintenant)), &cle(3), maintenant),
            Decision::Inutile
        );
        // Même longtemps après
        assert_eq!(
            decider(
                Some((&avant, maintenant)),
                &cle(3),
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
                decider(Some((&avant, maintenant)), &changee, maintenant),
                Decision::Maintenant
            );
        }
    }

    #[test]
    fn l_arrivee_de_tuiles_attend_250_ms_depuis_le_dernier_rendu() {
        let (avant, depart) = (cle(3), Instant::now());
        let apres_100_ms = depart + Duration::from_millis(100);
        assert_eq!(
            decider(Some((&avant, depart)), &cle(4), apres_100_ms),
            Decision::Dans(Duration::from_millis(150))
        );
        let apres_250_ms = depart + INTERVALLE_RENDU;
        assert_eq!(
            decider(Some((&avant, depart)), &cle(4), apres_250_ms),
            Decision::Maintenant
        );
    }

    #[test]
    fn un_reglage_change_la_pose_donc_la_cle_et_le_rendu_est_refait_tout_de_suite() {
        let plan = coeur::dessus::terrain::PlanRoute {
            pente: 0.0,
            devers: 0.02,
            niveau: 250.0,
        };
        let poser_avec = |reglage| {
            poser(&Connu {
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
                reglage,
            })
        };
        let cle_avec = |reglage| CleRendu {
            pose: poser_avec(reglage),
            ..cle(3)
        };
        let (avant, maintenant) = (cle_avec(Reglage::default()), Instant::now());
        for regle in [
            Reglage {
                tangage: Some(0.0),
                roulis: 0.0,
            },
            Reglage {
                tangage: None,
                roulis: 0.5,
            },
        ] {
            assert_eq!(
                decider(Some((&avant, maintenant)), &cle_avec(regle), maintenant),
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
}
