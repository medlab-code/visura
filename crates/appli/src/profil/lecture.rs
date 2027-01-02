// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture de la route et du terrain sous une photo, en tâche de fond : une fois par photo, jusqu'à la plus grande distance
//! de la réglette. Tout le reste se calcule ensuite sans requête.

use std::thread::ScopedJoinHandle;

use coeur::au_sol::HAUTEUR_CAMERA_SUPPOSEE;
use coeur::dessus::cadre::{axe_de_la_route, voisines_de_la_vue};
use coeur::dessus::profils::hauteur_camera;
use coeur::geoide::altitude_ngf;
use coeur::precision::Resultat;
use coeur::profil::{
    Lecture, Lue, Origine, PointDuTablier, PontSousLaPhoto, Route, SansRoute, SurfaceDuTablier,
    Terrain, Troncon,
};
use coeur::repere::{PointLocal, vers_geographique, vers_local};
use geo::Point2;
use geo::geodesie::{LonLat, lambert93_vers_wgs84, wgs84_vers_lambert93};
use services::ClientWeb;
use services::altimetrie::{SourceAltimetrie, altitudes_du_modele};
use services::eau::{self as services_eau};
use services::panoramax::Photo;
use services::voirie::{TronconRoute, troncons_autour};

use crate::mesures::lectures::verifier_position;

/// Rayon où les tronçons de route sont lus (m) : les 60 m de route suivis de chaque côté, et la fin de leurs tronçons.
const RAYON_TRONCONS: f64 = 120.0;
/// Rayon où l'eau est lue (m) : au-delà de la portée du travers, un plan d'eau pouvant le recouvrir sans que son bord
/// en soit proche.
const RAYON_EAU: f64 = 300.0;
/// Rayon où les toponymes « Pont » de la BD TOPO sont lus (m) : de quoi couvrir un grand pont, le toponyme étant posé
/// au milieu de celui-ci.
const RAYON_PONTS: f64 = 300.0;
/// Points du tablier utiles autour de la photo (m) : les travers, à 10 m au plus devant elle et larges de 30 m.
const PORTEE_DU_TABLIER: f64 = 40.0;

/// Ce qui a été lu pour une photo.
pub struct Releve {
    pub photo: Photo,
    pub position: Resultat,
    pub route: Route,
    pub lecture: Lecture,
    pub terrain: Terrain,
    /// Eau de la BD TOPO autour de la photo, en mètres locaux ; vide sans réponse du service.
    pub eau: Lue,
    /// La photo est posée sur un tablier : la route la suit, le terrain reste celui du fond franchi.
    pub sur_un_pont: bool,
    /// Altitude NGF du sol sous la caméra, quand la photo est posée sur un tablier et que sa position est vérifiée
    /// précise avec l'écart RTK − sol de la séquence : l'altitude mesurée du tablier. `None` sinon.
    pub tablier_rtk: Option<f64>,
    /// Le tablier sous la photo, lu dans le nuage par la fiche du pont.
    pub tablier_du_nuage: TablierDuNuage,
}

/// Le tablier sous une photo, que la fiche du pont lit dans le nuage après l'affichage du profil.
pub enum TablierDuNuage {
    Attendu,
    /// `None` : la photo n'est pas au-dessus de ses points.
    Lu(Option<SurfaceDuTablier>),
}

impl Releve {
    /// Ce qui est mesuré du pont sous la photo ; `None` hors d'un pont.
    pub fn pont(&self) -> Option<PontSousLaPhoto<'_>> {
        self.sur_un_pont.then_some(PontSousLaPhoto {
            altitude_rtk: self.tablier_rtk,
            surface: match &self.tablier_du_nuage {
                TablierDuNuage::Attendu => None,
                TablierDuNuage::Lu(surface) => surface.as_ref(),
            },
        })
    }

    /// Retient les points du tablier (Lambert 93), une seule fois ; vrai si le profil en est changé.
    pub fn poser_le_tablier(&mut self, points: &[[f64; 3]]) -> bool {
        if !self.sur_un_pont || matches!(self.tablier_du_nuage, TablierDuNuage::Lu(_)) {
            return false;
        }
        let ici = wgs84_vers_lambert93(self.photo.position);
        let points: Vec<PointDuTablier> = points
            .iter()
            .filter(|[x, y, _]| (x - ici.x).hypot(y - ici.y) <= PORTEE_DU_TABLIER)
            .map(|&[x, y, z]| {
                let p = lambert93_vers_wgs84(Point2 { x, y });
                (vers_local(p, self.photo.position), z)
            })
            .collect();
        let surface = SurfaceDuTablier::lire(&self.lecture, &points);
        let change = surface.is_some();
        self.tablier_du_nuage = TablierDuNuage::Lu(surface);
        change
    }
}

/// Pourquoi il n'y a pas de profil.
#[derive(Clone, Debug, PartialEq)]
pub struct Echec {
    pub raison: String,
    /// Une nouvelle lecture peut réussir.
    pub relancable: bool,
    /// La photo est posée sur un tablier, détecté malgré l'échec : sans l'option « Autoriser le profil sur les
    /// ponts », la lecture est refusée mais le fait reste vrai (la vue du dessus s'en sert pour le sol plat).
    pub sur_un_pont: bool,
}

impl Echec {
    fn du_reseau(raison: String) -> Self {
        Self {
            raison,
            relancable: true,
            sur_un_pont: false,
        }
    }

    pub fn definitif(raison: &str) -> Self {
        Self {
            raison: raison.to_owned(),
            relancable: false,
            sur_un_pont: false,
        }
    }
}

impl From<SansRoute> for Echec {
    fn from(raison: SansRoute) -> Self {
        let sur_un_pont = matches!(raison, SansRoute::SurUnPont);
        Self {
            sur_un_pont,
            ..Self::definitif(match raison {
                SansRoute::TropLoin => "Pas de route de la BD TOPO à moins de 15 m de la photo",
                SansRoute::SurUnPont => {
                    "Photo sur un pont : le terrain de l'IGN est celui du fond franchi, pas celui de la route. \
                     Pour le profil quand même, cochez « Autoriser le profil sur les ponts » dans les options"
                }
            })
        }
    }
}

/// Lit la route puis le terrain. `position` : vérification déjà faite de la position de la photo, sinon elle est faite ici.
/// Le terrain dépend de la route et de la position ; tout le reste se lit en même temps.
pub fn lire(
    client: &ClientWeb,
    photo: Photo,
    position: Option<Resultat>,
    ponts_autorises: bool,
) -> Result<Releve, Echec> {
    let (troncons, noms_de_ponts, position, eau) = std::thread::scope(|taches| {
        let noms_de_ponts = taches.spawn(|| lire_les_noms_de_ponts(client, photo.position));
        let position =
            taches.spawn(|| position.unwrap_or_else(|| verifier_position(client, &photo)));
        let eau = taches.spawn(|| lire_l_eau(client, photo.position));
        let troncons = troncons_autour(client, photo.position, RAYON_TRONCONS);
        (
            troncons,
            attendre(noms_de_ponts),
            attendre(position),
            attendre(eau),
        )
    });
    let troncons: Vec<Troncon> = troncons
        .map_err(Echec::du_reseau)?
        .into_iter()
        .map(|t| troncon_local(t, photo.position))
        .collect();
    let sens = sens_de_la_photo(&photo);
    let (route, sur_un_pont) =
        Route::de_la_photo_avec(&troncons, sens, ponts_autorises, &noms_de_ponts)?;
    let origine = if position.precise() {
        Origine::Camera
    } else {
        Origine::Axe
    };
    let lecture = Lecture::preparer(&route, origine);
    let terrain = lire_le_terrain(client, &lecture, photo.position)?;
    let tablier_rtk = altitude_sous_la_camera(&photo, sur_un_pont, &position);
    Ok(Releve {
        photo,
        position,
        route,
        lecture,
        terrain,
        eau,
        sur_un_pont,
        tablier_rtk,
        tablier_du_nuage: TablierDuNuage::Attendu,
    })
}

/// Résultat d'une lecture lancée à côté ; sa panique éventuelle est celle de toute la lecture.
fn attendre<T>(tache: ScopedJoinHandle<'_, T>) -> T {
    tache
        .join()
        .unwrap_or_else(|panique| std::panic::resume_unwind(panique))
}

/// Noms des ponts de la BD TOPO (toponymes « Pont ») : le service peut manquer sans faire échouer la lecture.
fn lire_les_noms_de_ponts(client: &ClientWeb, origine: LonLat) -> Vec<(PointLocal, String)> {
    services::voirie::noms_de_ponts(client, origine, RAYON_PONTS)
        .unwrap_or_default()
        .into_iter()
        .map(|p| (vers_local(p.position, origine), p.nom))
        .collect()
}

/// Altitude NGF du sol sous la caméra, quand la photo est posée sur un tablier et que sa position est vérifiée
/// précise : hauteur du profil de campagne en priorité, sinon écart RTK − sol de la séquence, sinon 2,0 m. L'écart de la
/// photo seule ne sert pas : le sol lu sous elle peut être le fond franchi.
fn altitude_sous_la_camera(photo: &Photo, sur_un_pont: bool, position: &Resultat) -> Option<f64> {
    if !sur_un_pont || !position.precise() {
        return None;
    }
    let altitude = altitude_ngf(
        photo.position.lon,
        photo.position.lat,
        photo.altitude_ellipsoidale?,
    )?;
    let hauteur = hauteur_camera(
        &photo.fournisseurs,
        photo.sequence.as_deref(),
        photo.date.as_deref(),
        position
            .hauteur_camera
            .filter(|_| position.nombre_photos > 0),
    )
    .unwrap_or(HAUTEUR_CAMERA_SUPPOSEE);
    Some(altitude - hauteur)
}

/// Direction de la route dans le sens de la photo, d'après les photos voisines, sinon cap de la photo (degrés).
pub(crate) fn sens_de_la_photo(photo: &Photo) -> Option<f64> {
    let cap = photo.cap_de_mesure()?;
    let [precedente, suivante] =
        [&photo.precedente, &photo.suivante].map(|v| v.as_ref().map(|v| v.position));
    let [derriere, devant] = voisines_de_la_vue(photo.position, precedente, suivante, cap);
    Some(axe_de_la_route(photo.position, derriere, devant, cap))
}

/// Eau de la BD TOPO, en mètres locaux autour de la photo. Un échec du service n'empêche pas le profil :
/// l'eau n'est qu'un complément qualitatif, le profil part sans elle.
fn lire_l_eau(client: &ClientWeb, origine: LonLat) -> Lue {
    let (troncons, surfaces) = services_eau::autour(client, origine, RAYON_EAU).unwrap_or_default();
    let lignes = troncons
        .into_iter()
        .map(|t| coeur::profil::LigneEau {
            ligne: t
                .ligne
                .into_iter()
                .map(|p| vers_local(p, origine))
                .collect(),
            nom: t.nom,
            nature: t.nature,
            niveau: t.niveau,
            fictif: t.fictif,
        })
        .collect();
    let surfaces = surfaces
        .into_iter()
        .map(|s| coeur::profil::SurfaceEau {
            anneaux: s
                .anneaux
                .into_iter()
                .map(|anneau| anneau.into_iter().map(|p| vers_local(p, origine)).collect())
                .collect(),
            nom: s.nom,
            nature: s.nature,
            niveau: s.niveau,
            fictif: s.fictif,
        })
        .collect();
    Lue { lignes, surfaces }
}

pub(crate) fn troncon_local(troncon: TronconRoute, origine: LonLat) -> Troncon {
    Troncon {
        ligne: troncon
            .ligne
            .into_iter()
            .map(|p| vers_local(p, origine))
            .collect(),
        nom: troncon.nom,
        rue: troncon.rue,
        nature: troncon.nature,
        importance: troncon.importance,
        niveau: troncon.niveau,
        carrossable: troncon.carrossable,
    }
}

/// LiDAR HD, puis RGE ALTI seulement s'il manque un point au premier.
fn lire_le_terrain(
    client: &ClientWeb,
    lecture: &Lecture,
    origine: LonLat,
) -> Result<Terrain, Echec> {
    let points: Vec<LonLat> = lecture
        .points()
        .into_iter()
        .map(|p| vers_geographique(p, origine))
        .collect();
    let lire = |modele| altitudes_du_modele(client, &points, modele).map_err(Echec::du_reseau);
    let lidar_hd = lire(SourceAltimetrie::LidarHd)?;
    let manque = lidar_hd.iter().any(Option::is_none);
    let rge_alti = manque
        .then(|| lire(SourceAltimetrie::RgeAlti))
        .transpose()?;
    Ok(Terrain { lidar_hd, rge_alti })
}

#[cfg(test)]
mod tests {
    use services::Application;
    use services::panoramax::photo_par_id;

    use super::*;

    #[test]
    #[ignore = "réseau : Panoramax, BD TOPO et altimétrie de la Géoplateforme"]
    fn le_releve_d_une_photo_reelle_donne_sa_route_et_tout_son_terrain() {
        let application = Application {
            dossier_cache: "visura",
            agent: "Visura/essais",
        };
        let (client, _) = ClientWeb::avec_cache_defaut(application);
        let photo = photo_par_id(&client, "7af95369-e007-4f15-b189-a908a82a78c7")
            .expect("fiche de la photo");
        let releve =
            lire(&client, photo, None, false).unwrap_or_else(|echec| panic!("{}", echec.raison));
        assert_eq!(releve.route.nom.as_deref(), Some("D70"));
        assert_eq!(releve.terrain.lidar_hd.len(), releve.lecture.points().len());
        assert!(releve.terrain.lidar_hd.iter().all(Option::is_some));
    }

    /// Un ouvrage réel : la route doit y poser un tablier (droite des culées ou pente de l'approche), garder le
    /// fond franchi à part et dire s'il y a de l'eau dessous. Deux ponts : un court et un plus long.
    #[test]
    #[ignore = "réseau : Panoramax, BD TOPO et altimétrie de la Géoplateforme"]
    fn le_pont_reel_donne_un_tablier_et_son_fond() {
        use crate::profil::etat::calculer_le_releve;
        use crate::profil::preferences::Preferences;
        use crate::profil::recalage::Recalage;

        let application = Application {
            dossier_cache: "visura",
            agent: "Visura/essais",
        };
        let (client, _) = ClientWeb::avec_cache_defaut(application);
        for id in [
            "e549b0f5-c0f6-4a0b-9839-0139ff84eb0f",
            "5017dfed-3442-4b65-96c1-0ab1b7c1b9f9",
        ] {
            let photo = photo_par_id(&client, id).expect("fiche de la photo");
            // Sans l'option, la lecture est refusée : la photo est posée sur un tablier.
            let Err(echec) = lire(&client, photo.clone(), None, false) else {
                panic!("photo sur un pont : lecture refusée sans l'option");
            };
            eprintln!("refus sans l'option : {}", echec.raison);
            let releve =
                lire(&client, photo, None, true).unwrap_or_else(|echec| panic!("{}", echec.raison));
            assert!(releve.sur_un_pont, "la photo est posée sur le tablier");
            eprintln!(
                "route {:?}, abords_de_pont : {}",
                releve.route.nom, releve.route.abords_de_pont
            );
            let preferences = Preferences::default();
            let calcule = calculer_le_releve(&releve, &preferences, &Recalage::default())
                .expect("profil complet");
            let long = calcule.profil.en_long.as_ref().expect("profil en long");
            eprintln!(
                "pente {:.1} %, la plus forte {:?}, {} points",
                long.pente,
                long.la_plus_forte,
                long.points.len()
            );
            for o in &long.ouvrages {
                eprintln!(
                    "ouvrage {:?} de {} à {} m, nom {:?}, tablier {:?}, fond {:?}, {} points de relief",
                    o.genre,
                    o.de,
                    o.a,
                    o.nom,
                    o.tablier,
                    o.fond,
                    o.relief.len()
                );
            }
            assert!(long.ouvrages.iter().any(|o| o.tablier.is_some()));
        }
    }

    /// Un pont réel de plus : quel tablier lui est posé (source et ancres), et quel relief l'entoure.
    #[test]
    #[ignore = "réseau : Panoramax, BD TOPO et altimétrie de la Géoplateforme"]
    fn le_pont_reel_du_diagnostic_rend_son_tablier() {
        use crate::profil::etat::calculer_le_releve;
        use crate::profil::preferences::Preferences;
        use crate::profil::recalage::Recalage;

        let application = Application {
            dossier_cache: "visura",
            agent: "Visura/essais",
        };
        let (client, _) = ClientWeb::avec_cache_defaut(application);
        let id = "8b2c8422-3467-4b43-bce8-067916b9487c";
        let photo = photo_par_id(&client, id).expect("fiche de la photo");
        let releve =
            lire(&client, photo, None, true).unwrap_or_else(|echec| panic!("{}", echec.raison));
        eprintln!(
            "route {:?}, sur_un_pont : {}",
            releve.route.nom, releve.sur_un_pont
        );
        let preferences = Preferences::default();
        let calcule = calculer_le_releve(&releve, &preferences, &Recalage::default())
            .expect("profil complet");
        let long = calcule.profil.en_long.as_ref().expect("profil en long");
        eprintln!("pente {:.1} %", long.pente);
        for o in &long.ouvrages {
            eprintln!(
                "ouvrage {:?} de {} à {} m, tablier {:?}, fond {:?}, {} points de relief",
                o.genre,
                o.de,
                o.a,
                o.tablier,
                o.fond,
                o.relief.len()
            );
            let relief = o.relief.iter().map(|&(_, z)| z).collect::<Vec<_>>();
            if let (Some(bas), Some(haut)) = (
                relief.iter().cloned().reduce(f64::min),
                relief.iter().cloned().reduce(f64::max),
            ) {
                eprintln!("  relief de {bas:.2} à {haut:.2} m");
            }
        }
        let fenetre = long.points.to_vec();
        eprintln!(
            "points : {} de {:?} à {:?}",
            fenetre.len(),
            fenetre.first(),
            fenetre.last()
        );
        // Terrain brut le long de la route (lectures LiDAR, distance −50 + 2k m) autour des deux culées
        let brut: Vec<(f64, Option<f64>)> = releve
            .terrain
            .lidar_hd
            .iter()
            .enumerate()
            .map(|(k, z)| (-50.0 + 2.0 * k as f64, *z))
            .collect();
        for côté in [12.0, -40.0] {
            eprintln!("terrain brut de {} à {} m :", côté, côté + 28.0);
            for &(d, z) in brut.iter().skip(((côté + 50.0) / 2.0) as usize).take(15) {
                eprintln!(
                    "  d = {d:.0} m, z = {:?}",
                    z.map(|z| (z * 100.0).round() / 100.0)
                );
            }
        }
    }

    /// À Marseille, la caméra regarde vers l'arrière du véhicule : la gauche du profil doit rester celle de la photo.
    #[test]
    fn le_profil_suit_le_sens_de_la_photo_et_non_celui_du_vehicule() {
        use crate::photo::essais::fiche_a_360;
        use services::panoramax::Voisine;

        let lieu = |lon, lat| LonLat { lon, lat };
        let voisine = |position| {
            Some(Voisine {
                id: String::new(),
                position,
            })
        };
        let photo = Photo {
            position: lieu(5.374893569, 43.290351568),
            precedente: voisine(lieu(5.374956024, 43.290357792)),
            suivante: voisine(lieu(5.374831476, 43.290345485)),
            ..fiche_a_360(Some(79.53))
        };
        let sens = sens_de_la_photo(&photo).expect("cap");
        assert!((sens - 82.3).abs() < 0.5, "{sens}");
    }

    #[test]
    fn altitude_sous_la_camera_privilegie_le_profil_puis_rtk_puis_deux_metres() {
        use crate::photo::essais::fiche_a_360;
        use coeur::precision::Terrain;
        use coeur::sol_vehicule::SourceSol;

        let mut photo = Photo {
            position: LonLat {
                lon: 4.8,
                lat: 47.3,
            },
            precision_declaree: Some(0.05),
            correction_differentielle: true,
            altitude_ellipsoidale: Some(300.0),
            ..fiche_a_360(Some(0.0))
        };
        let altitude = altitude_ngf(4.8, 47.3, 300.0).expect("géoïde");
        let position_sans_hauteur = Resultat {
            precision: Some(0.05),
            terrain: Terrain::Connu(SourceSol::LidarHd),
            nombre_photos: 5,
            dispersion: Some(0.02),
            hauteur_camera: None,
            motif: String::new(),
            provisoire: false,
        };
        assert_eq!(
            altitude_sous_la_camera(&photo, true, &position_sans_hauteur),
            Some(altitude - HAUTEUR_CAMERA_SUPPOSEE)
        );

        let position_rtk = Resultat {
            hauteur_camera: Some(2.3),
            ..position_sans_hauteur.clone()
        };
        assert_eq!(
            altitude_sous_la_camera(&photo, true, &position_rtk),
            Some(altitude - 2.3)
        );

        // Photo seule : 3 m au-dessus du fond franchi ne disent rien du tablier
        let photo_seule = Resultat {
            hauteur_camera: Some(3.0),
            nombre_photos: 0,
            ..position_sans_hauteur
        };
        assert_eq!(
            altitude_sous_la_camera(&photo, true, &photo_seule),
            Some(altitude - HAUTEUR_CAMERA_SUPPOSEE)
        );

        let profil = &coeur::dessus::profils::profils()[0];
        photo.fournisseurs = vec![profil.producteur.clone()];
        photo.date = Some(profil.premier_jour.clone());
        photo.sequence = profil.sequences.first().cloned();
        assert_eq!(
            altitude_sous_la_camera(&photo, true, &position_rtk),
            Some(altitude - profil.hauteur)
        );
    }
}
