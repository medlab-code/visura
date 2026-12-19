// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture de la route et du terrain sous une photo, en tâche de fond : une fois par photo, jusqu'à la plus grande distance
//! de la réglette. Tout le reste se calcule ensuite sans requête.

use coeur::dessus::cadre::axe_de_la_route;
use coeur::precision::Resultat;
use coeur::profil::{Lecture, Lue, Origine, Route, SansRoute, Terrain, Troncon};
use coeur::repere::{vers_geographique, vers_local};
use geo::geodesie::LonLat;
use services::ClientWeb;
use services::altimetrie::{SourceAltimetrie, altitudes_du_modele};
use services::eau::{self as services_eau};
use services::panoramax::Photo;
use services::voirie::{TronconRoute, troncons_autour};

use crate::lectures::verifier_position;

/// Rayon où les tronçons de route sont lus (m) : les 60 m de route suivis de chaque côté, et la fin de leurs tronçons.
const RAYON_TRONCONS: f64 = 120.0;
/// Rayon où l'eau est lue (m) : au-delà de la portée du travers, un plan d'eau pouvant le recouvrir sans que son bord
/// en soit proche.
const RAYON_EAU: f64 = 300.0;

/// Ce qui a été lu pour une photo.
pub struct Releve {
    pub photo: Photo,
    pub position: Resultat,
    pub route: Route,
    pub lecture: Lecture,
    pub terrain: Terrain,
    /// Eau de la BD TOPO autour de la photo, en mètres locaux ; vide sans réponse du service.
    pub eau: Lue,
}

/// Pourquoi il n'y a pas de profil.
#[derive(Clone, Debug, PartialEq)]
pub struct Echec {
    pub raison: String,
    /// Une nouvelle lecture peut réussir.
    pub relancable: bool,
}

impl Echec {
    fn du_reseau(raison: String) -> Self {
        Self {
            raison,
            relancable: true,
        }
    }

    pub fn definitif(raison: &str) -> Self {
        Self {
            raison: raison.to_owned(),
            relancable: false,
        }
    }
}

impl From<SansRoute> for Echec {
    fn from(raison: SansRoute) -> Self {
        Self::definitif(match raison {
            SansRoute::TropLoin => "Pas de route de la BD TOPO à moins de 15 m de la photo",
            SansRoute::SurUnPont => {
                "Photo sur un pont : le terrain de l'IGN est celui du fond franchi, pas celui de la route"
            }
        })
    }
}

/// Lit la route puis le terrain. `position` : vérification déjà faite de la position de la photo, sinon elle est faite ici.
pub fn lire(client: &ClientWeb, photo: Photo, position: Option<Resultat>) -> Result<Releve, Echec> {
    let troncons =
        troncons_autour(client, photo.position, RAYON_TRONCONS).map_err(Echec::du_reseau)?;
    let troncons: Vec<Troncon> = troncons
        .into_iter()
        .map(|t| troncon_local(t, photo.position))
        .collect();
    let route = Route::de_la_photo(&troncons, sens_de_la_photo(&photo))?;
    let position = position.unwrap_or_else(|| verifier_position(client, &photo));
    let origine = if position.precise() {
        Origine::Camera
    } else {
        Origine::Axe
    };
    let lecture = Lecture::preparer(&route, origine);
    let terrain = lire_le_terrain(client, &lecture, photo.position)?;
    let eau = lire_l_eau(client, photo.position);
    Ok(Releve {
        photo,
        position,
        route,
        lecture,
        terrain,
        eau,
    })
}

/// Direction du déplacement d'après les photos voisines, sinon cap de la photo (degrés).
fn sens_de_la_photo(photo: &Photo) -> Option<f64> {
    let voisines = [&photo.precedente, &photo.suivante].map(|v| v.as_ref().map(|v| v.position));
    photo
        .cap_de_mesure()
        .map(|cap| axe_de_la_route(photo.position, voisines[0], voisines[1], cap))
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

fn troncon_local(troncon: TronconRoute, origine: LonLat) -> Troncon {
    Troncon {
        ligne: troncon
            .ligne
            .into_iter()
            .map(|p| vers_local(p, origine))
            .collect(),
        nom: troncon.nom,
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
        let releve = lire(&client, photo, None).unwrap_or_else(|echec| panic!("{}", echec.raison));
        assert_eq!(releve.route.nom.as_deref(), Some("D70"));
        assert_eq!(releve.terrain.lidar_hd.len(), releve.lecture.points().len());
        assert!(releve.terrain.lidar_hd.iter().all(Option::is_some));
    }
}
