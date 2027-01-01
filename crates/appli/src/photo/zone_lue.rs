// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos d'une zone plus large que le besoin, demandées une fois et gardées en mémoire : d'une photo à la suivante,
//! quelques mètres plus loin, les alentours se trient ici au lieu d'être redemandés au serveur.

use std::time::{Duration, Instant};

use geo::geodesie::{EmpriseWgs84, LonLat};
use services::panoramax::{Photo, carre_autour};

use crate::filtres::FiltrePhotos;

/// Demi-côté de la zone, en mètres : choix de Visura, une quinzaine de photos d'avance pour une réponse encore légère.
pub const RAYON_ZONE_M: f64 = 150.0;
/// Photos demandées au plus pour la zone. Une réponse qui les atteint est peut-être incomplète : elle ne sert pas.
pub const LIMITE_ZONE: usize = 500;
/// Durée pendant laquelle une zone sert : choix de Visura, une photo publiée entre-temps n'attend pas longtemps.
const DUREE_ZONE: Duration = Duration::from_secs(5 * 60);

pub struct ZoneLue {
    emprise: EmpriseWgs84,
    lue: Instant,
    /// Photos que le filtre accepte ; `None` si la zone en a trop pour une seule réponse.
    photos: Option<Vec<Photo>>,
}

impl ZoneLue {
    /// Zone autour de `centre`, d'après les photos `recues` du serveur, filtre non appliqué.
    pub fn nouvelle(
        centre: LonLat,
        recues: Vec<Photo>,
        criteres: &FiltrePhotos,
        lue: Instant,
    ) -> Self {
        let complete = recues.len() < LIMITE_ZONE;
        Self {
            emprise: carre_autour(centre, RAYON_ZONE_M),
            lue,
            photos: complete.then(|| {
                recues
                    .into_iter()
                    .filter(|photo| criteres.accepte_photo(photo))
                    .collect()
            }),
        }
    }

    /// Vrai si la zone, encore récente, contient `carre` en entier.
    pub fn couvre(&self, carre: EmpriseWgs84, maintenant: Instant) -> bool {
        let coins = [
            LonLat {
                lon: carre.lon_min,
                lat: carre.lat_min,
            },
            LonLat {
                lon: carre.lon_max,
                lat: carre.lat_max,
            },
        ];
        maintenant.saturating_duration_since(self.lue) < DUREE_ZONE
            && coins.into_iter().all(|coin| self.emprise.contient(coin))
    }

    /// Photos du carré, éventuellement d'une seule séquence ; `None` si la zone en a trop pour répondre.
    pub fn photos_dans(&self, carre: EmpriseWgs84, sequence: Option<&str>) -> Option<Vec<Photo>> {
        let voulue = |photo: &&Photo| {
            carre.contient(photo.position)
                && sequence.is_none_or(|s| photo.sequence.as_deref() == Some(s))
        };
        let photos = self.photos.as_ref()?;
        Some(photos.iter().filter(voulue).cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::essais::photo_pour_essai;

    const CENTRE: LonLat = LonLat {
        lon: 5.04,
        lat: 47.32,
    };

    /// `nombre` photos tous les 5 m vers le nord depuis le centre.
    fn photos(nombre: usize) -> Vec<Photo> {
        let modele = photo_pour_essai(None).fiche;
        (0..nombre)
            .map(|rang| Photo {
                id: format!("photo {rang}"),
                position: LonLat {
                    lat: CENTRE.lat + rang as f64 * 5.0 / 111_320.0,
                    ..CENTRE
                },
                sequence: Some(if rang % 2 == 0 { "paire" } else { "impaire" }.to_owned()),
                ..modele.clone()
            })
            .collect()
    }

    fn zone(recues: Vec<Photo>) -> ZoneLue {
        ZoneLue::nouvelle(CENTRE, recues, &FiltrePhotos::default(), Instant::now())
    }

    #[test]
    fn la_zone_rend_les_seules_photos_du_carre_et_de_la_sequence() {
        let zone = zone(photos(20));
        let ids = |rayon, sequence| -> Vec<String> {
            let trouvees = zone.photos_dans(carre_autour(CENTRE, rayon), sequence);
            let trouvees = trouvees.expect("zone complète");
            trouvees.into_iter().map(|p| p.id).collect()
        };
        assert_eq!(ids(12.0, None), ["photo 0", "photo 1", "photo 2"]);
        assert_eq!(ids(12.0, Some("paire")), ["photo 0", "photo 2"]);
        assert_eq!(ids(80.0, None).len(), 17);
    }

    #[test]
    fn la_zone_ne_rend_que_ce_que_le_filtre_accepte() {
        let criteres = FiltrePhotos {
            sequence: Some("impaire".to_owned()),
            ..FiltrePhotos::default()
        };
        let zone = ZoneLue::nouvelle(CENTRE, photos(4), &criteres, Instant::now());
        let trouvees = zone.photos_dans(carre_autour(CENTRE, 80.0), None);
        assert_eq!(trouvees.expect("zone complète").len(), 2);
    }

    #[test]
    fn la_zone_ne_sert_que_recente_et_la_ou_elle_contient_tout_le_carre() {
        let zone = zone(Vec::new());
        let a = |metres: f64| LonLat {
            lat: CENTRE.lat + metres / 111_320.0,
            ..CENTRE
        };
        let maintenant = zone.lue;
        assert!(zone.couvre(carre_autour(CENTRE, 80.0), maintenant));
        assert!(zone.couvre(carre_autour(a(69.0), 80.0), maintenant));
        assert!(!zone.couvre(carre_autour(a(71.0), 80.0), maintenant));
        assert!(!zone.couvre(carre_autour(CENTRE, 80.0), maintenant + DUREE_ZONE));
    }

    #[test]
    fn une_reponse_pleine_ne_sert_pas() {
        let carre = carre_autour(CENTRE, 80.0);
        assert!(zone(photos(LIMITE_ZONE)).photos_dans(carre, None).is_none());
        let presque = zone(photos(LIMITE_ZONE - 1));
        assert!(presque.photos_dans(carre, None).is_some());
    }
}
