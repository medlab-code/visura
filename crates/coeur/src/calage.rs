// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Calage de l'inclinaison des photos : quelle inclinaison retenir pour une photo.
//!
//! Une caméra 360° est rarement de niveau (1 à 3° mesurés sur l'imajbox). `Calage` garde, pour chaque photo, ce qui a
//! été lu ou calculé (verticales, sol sous le véhicule, relief) et rend l'inclinaison retenue, dans l'ordre :
//!
//! 1. les **verticales** de la photo ([`crate::verticales`]) ;
//! 2. le **LiDAR HD** sous le véhicule, par le modèle de la séquence (voir [`crate::sol_vehicule`]) : seulement si la
//!    séquence a montré que la caméra penche avec le véhicule, avec un sol LiDAR HD et un relief non douteux, et
//!    jamais sur un pont (le LiDAR décrit le sol sous l'ouvrage, pas le tablier) ;
//! 3. les **verticales à seuil élargi** (incertitude au-delà de [`crate::verticales::SIGMA_MAX`]) ;
//!
//! sinon rien : la photo est non calée, d'une inclinaison de [`NON_CALEE`] près. Les corrections s'appliquent dans cet
//! ordre : inclinaison, puis cap.
//!
//! Porté de `web-measures` (`py/core/calibration.py`, classe `Calibration` : `tilt`, `auto_tilt`, `_lidar_entry_ok`,
//! `untilted` ; `web_pose._loose_tilt`), réduit à l'inclinaison : ni cache, ni repères, ni hauteur de caméra, ni
//! confiance de l'inclinaison.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inclinaison::{incliner, redresser, unitaire, verticale_depuis_composantes};
use crate::points::Vecteur;
use crate::relief::Diagnostic;
use crate::sol_vehicule::{
    ModeleSequence, Observation, SolVehicule, SourceSol, modele_sequence, roulis_depuis_devers,
};
use crate::verticales::Verticales;

/// Incertitude (degrés) de l'inclinaison d'une photo non calée : 1 à 3° mesurés sur l'imajbox.
pub const NON_CALEE: f64 = 2.0;

/// D'où vient l'inclinaison retenue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceInclinaison {
    Verticales,
    /// Pente et dévers du LiDAR HD sous le véhicule, corrigés du décalage de la séquence.
    LidarHd,
    VerticalesSeuilElargi,
}

impl SourceInclinaison {
    /// Nom de la source, comme dans `web-measures`.
    pub fn nom(self) -> &'static str {
        match self {
            Self::Verticales => "verticales",
            Self::LidarHd => "lidar",
            Self::VerticalesSeuilElargi => "verticales (seuil élargi)",
        }
    }
}

/// Inclinaison retenue d'une photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inclinaison {
    /// Verticale vraie vue de la caméra `[est, nord, haut]` (voir [`crate::inclinaison`]).
    pub verticale_vraie: Vecteur,
    /// Inclinaison (degrés).
    pub inclinaison: f64,
    /// Cap vers lequel la caméra penche (degrés).
    pub vers_cap: f64,
    /// Incertitude (degrés).
    pub sigma: f64,
    pub source: SourceInclinaison,
}

/// Cap vers lequel penche une verticale vraie (degrés).
fn cap_vers_lequel_elle_penche(verticale_vraie: Vecteur) -> f64 {
    verticale_vraie[0]
        .atan2(verticale_vraie[1])
        .to_degrees()
        .rem_euclid(360.0)
}

impl Inclinaison {
    /// Inclinaison d'une verticale vraie : l'angle avec le zénith.
    fn depuis_verticale(verticale_vraie: Vecteur, sigma: f64, source: SourceInclinaison) -> Self {
        Self {
            verticale_vraie,
            inclinaison: verticale_vraie[2].clamp(-1.0, 1.0).acos().to_degrees(),
            vers_cap: cap_vers_lequel_elle_penche(verticale_vraie),
            sigma,
            source,
        }
    }
}

/// Ce qui est connu d'une photo pour la caler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhotoCalage {
    /// Séquence de la photo (identifiant entier) ; sans elle, pas de modèle LiDAR.
    pub sequence: Option<String>,
    /// Cap du centre de l'image (degrés).
    pub cap: f64,
    /// Verticales de la photo, si elles sont acceptées.
    pub verticales: Option<Verticales>,
    /// Verticales à seuil élargi, si elles ont été refusées pour les mesures mais gardées (voir
    /// [`crate::verticales::Estimation::Echec`]).
    pub verticales_elargies: Option<Verticales>,
    /// Pente et dévers du sol sous le véhicule.
    pub sol: Option<SolVehicule>,
    /// Diagnostic du relief devant la caméra, s'il a été lu.
    pub relief: Option<Diagnostic>,
}

impl PhotoCalage {
    /// Sol LiDAR HD sous le véhicule utilisable : ni RGE ALTI, ni relief douteux. Un relief non lu n'empêche rien.
    fn sol_utilisable(&self) -> Option<SolVehicule> {
        let relief_net = self.relief.as_ref().is_none_or(|r| r.raisons.is_empty());
        self.sol
            .filter(|s| s.source == SourceSol::LidarHd && relief_net)
    }
}

/// Les photos calées, par identifiant (UUID entier).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calage {
    pub photos: BTreeMap<String, PhotoCalage>,
    /// Case « Sur un pont » : le LiDAR décrit le sol sous l'ouvrage, jamais retenu.
    pub sur_un_pont: bool,
    /// Photos qui ont leur propre état, quel que soit [`Calage::sur_un_pont`] : celles qui portent une mesure, dont le
    /// résultat ne doit pas dépendre de la photo affichée, et celles reconnues sur un tablier.
    pub ponts_par_photo: BTreeMap<String, bool>,
}

impl Calage {
    /// La photo est-elle posée sur un pont ? Son propre état, sinon l'état commun.
    pub fn est_sur_un_pont(&self, photo: &str) -> bool {
        self.ponts_par_photo
            .get(photo)
            .copied()
            .unwrap_or(self.sur_un_pont)
    }

    /// Inclinaison retenue pour la photo, ou `None` : photo inconnue ou non calée (voir [`NON_CALEE`]).
    pub fn inclinaison(&self, photo: &str) -> Option<Inclinaison> {
        let donnees = self.photos.get(photo)?;
        self.par_verticales(donnees)
            .or_else(|| {
                (!self.est_sur_un_pont(photo))
                    .then(|| self.par_lidar(donnees))
                    .flatten()
            })
            .or_else(|| par_verticales_elargies(donnees))
    }

    /// Direction redressée : la direction vue par la caméra penchée ramenée à la direction vraie, avec l'inclinaison de
    /// la photo. Sans inclinaison retenue, seul le cap est ramené dans [0, 360[.
    pub fn redresser(&self, photo: &str, cap: f64, elevation: f64) -> (f64, f64) {
        match self.inclinaison(photo) {
            Some(i) => redresser(i.verticale_vraie, cap, elevation),
            None => (cap.rem_euclid(360.0), elevation),
        }
    }

    /// Direction vue par la caméra penchée d'une direction vraie : l'inverse de [`Calage::redresser`].
    pub fn incliner(&self, photo: &str, cap: f64, elevation: f64) -> (f64, f64) {
        match self.inclinaison(photo) {
            Some(i) => incliner(i.verticale_vraie, cap, elevation),
            None => (cap.rem_euclid(360.0), elevation),
        }
    }

    fn par_verticales(&self, donnees: &PhotoCalage) -> Option<Inclinaison> {
        let v = donnees.verticales.as_ref()?;
        Some(Inclinaison::depuis_verticale(
            v.verticale_vraie,
            v.sigma,
            SourceInclinaison::Verticales,
        ))
    }

    /// Pente et dévers du LiDAR HD, décalés comme le montre la séquence. Jamais pour une photo posée sur un pont.
    fn par_lidar(&self, donnees: &PhotoCalage) -> Option<Inclinaison> {
        let modele = self.modele_de_la_sequence(donnees.sequence.as_deref()?)?;
        let sol = donnees.sol_utilisable()?;
        let avant = sol.pente + modele.decalage_tangage;
        let droite = roulis_depuis_devers(sol.devers) + modele.decalage_roulis;
        let verticale_vraie = verticale_depuis_composantes(avant, droite, donnees.cap);
        Some(Inclinaison {
            verticale_vraie,
            inclinaison: avant.hypot(droite),
            vers_cap: cap_vers_lequel_elle_penche(verticale_vraie),
            sigma: modele.sigma,
            source: SourceInclinaison::LidarHd,
        })
    }

    /// Modèle d'une séquence : ses photos calées par des verticales non fragiles, avec un sol LiDAR HD utilisable. Celles
    /// qui sont sur un pont en sont écartées, d'après leur propre état seulement : l'état commun est celui de la photo
    /// affichée.
    fn modele_de_la_sequence(&self, sequence: &str) -> Option<ModeleSequence> {
        let observations: Vec<Observation> = self
            .photos
            .iter()
            .filter(|(id, p)| {
                p.sequence.as_deref() == Some(sequence)
                    && self.ponts_par_photo.get(*id) != Some(&true)
            })
            .filter_map(|(_, p)| {
                let verticales = p.verticales.as_ref().filter(|v| !v.fragile())?;
                let sol = p.sol_utilisable()?;
                Some(Observation {
                    cap: p.cap,
                    verticale_vraie: verticales.verticale_vraie,
                    pente: sol.pente,
                    devers: sol.devers,
                })
            })
            .collect();
        modele_sequence(&observations)
    }
}

/// Verticales à seuil élargi : à défaut de mieux (`tilt_entry` de `web-measures`, la verticale est renormalisée).
fn par_verticales_elargies(donnees: &PhotoCalage) -> Option<Inclinaison> {
    let v = donnees.verticales_elargies.as_ref()?;
    Some(Inclinaison::depuis_verticale(
        unitaire(v.verticale_vraie),
        v.sigma,
        SourceInclinaison::VerticalesSeuilElargi,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verticales(avant: f64, droite: f64, cap: f64, fragile: bool) -> Verticales {
        Verticales {
            verticale_vraie: verticale_depuis_composantes(avant, droite, cap),
            inclinaison: 0.0,
            vers_cap: 0.0,
            dispersion: 0.1,
            nombre_segments: 80,
            sigma: 0.12,
            aretes: 12,
            plus_grand_vide: 90.0,
            sigma_tangage: 0.1,
            sigma_roulis: 0.1,
            raison_fragile: fragile.then(|| "peu d'arêtes distinctes".to_owned()),
        }
    }

    fn photo(sequence: &str, pente: f64, devers: f64, avec_verticales: bool) -> PhotoCalage {
        let cap = 75.0;
        // Caméra fixée avec 1° de tangage et −0,5° de roulis par rapport au terrain
        let avant = pente + 1.0;
        let droite = roulis_depuis_devers(devers) - 0.5;
        PhotoCalage {
            sequence: Some(sequence.to_string()),
            cap,
            verticales: avec_verticales.then(|| verticales(avant, droite, cap, false)),
            verticales_elargies: None,
            sol: Some(SolVehicule {
                pente,
                devers,
                source: SourceSol::LidarHd,
            }),
            relief: None,
        }
    }

    fn sequence_calee() -> Calage {
        let mut calage = Calage::default();
        for (i, (pente, devers)) in [(2.0, 1.0), (-1.0, 0.5), (4.0, -1.5), (0.0, 2.0)]
            .into_iter()
            .enumerate()
        {
            calage
                .photos
                .insert(format!("p{i}"), photo("seq", pente, devers, true));
        }
        calage
            .photos
            .insert("sans".into(), photo("seq", 3.0, -1.0, false));
        calage
    }

    #[test]
    fn verticales_d_abord() {
        let calage = sequence_calee();
        let i = calage.inclinaison("p1").unwrap();
        assert_eq!(i.source, SourceInclinaison::Verticales);
        assert_eq!(i.sigma, 0.12);
        assert!(calage.inclinaison("inconnue").is_none());
    }

    #[test]
    fn lidar_par_le_modele_de_la_sequence() {
        let mut calage = sequence_calee();
        let i = calage.inclinaison("sans").unwrap();
        assert_eq!(i.source, SourceInclinaison::LidarHd);
        // Pente 3° et dévers −1° : la fixation de 1° et −0,5° donne 4° d'avant et le roulis du dévers moins 0,5°
        let (avant, droite) = crate::inclinaison::composantes(i.verticale_vraie, 75.0);
        assert!((avant - 4.0).abs() < 1e-9);
        assert!((droite - (roulis_depuis_devers(-1.0) - 0.5)).abs() < 1e-9);
        assert!((i.inclinaison - avant.hypot(droite)).abs() < 1e-9);
        // Sur un pont : jamais le LiDAR
        calage.sur_un_pont = true;
        assert_eq!(calage.inclinaison("sans"), None);
        assert_eq!(
            calage.inclinaison("p0").unwrap().source,
            SourceInclinaison::Verticales
        );
    }

    #[test]
    fn l_etat_propre_d_une_photo_l_emporte_sur_l_etat_commun() {
        let mut calage = sequence_calee();
        calage.ponts_par_photo.insert("sans".into(), false);
        calage.sur_un_pont = true;
        assert!(calage.inclinaison("sans").is_some());
        calage.ponts_par_photo.insert("sans".into(), true);
        calage.sur_un_pont = false;
        assert_eq!(calage.inclinaison("sans"), None);
    }

    #[test]
    fn lidar_refuse_si_le_sol_n_est_pas_fiable() {
        let mut calage = sequence_calee();
        calage
            .photos
            .get_mut("sans")
            .unwrap()
            .sol
            .as_mut()
            .unwrap()
            .source = SourceSol::RgeAlti;
        assert_eq!(calage.inclinaison("sans"), None);
        let mut calage = sequence_calee();
        calage.photos.get_mut("sans").unwrap().relief = Some(Diagnostic {
            part_recue: 1.0,
            ecart_plan: Some(0.3),
            pente: Some(1.0),
            rupture: None,
            raisons: vec!["relief irrégulier (30 cm)".into()],
        });
        assert_eq!(calage.inclinaison("sans"), None);
        // Sans séquence : pas de modèle
        let mut calage = sequence_calee();
        calage.photos.get_mut("sans").unwrap().sequence = None;
        assert_eq!(calage.inclinaison("sans"), None);
    }

    #[test]
    fn verticales_fragiles_hors_du_modele() {
        let mut calage = sequence_calee();
        for nom in ["p1", "p2"] {
            let photo = calage.photos.get_mut(nom).unwrap();
            let v = photo.verticales.as_mut().unwrap();
            v.raison_fragile = Some("verticales d'un seul côté".to_owned());
        }
        // Il ne reste que deux photos dans le modèle : trop peu
        assert_eq!(calage.inclinaison("sans"), None);
    }

    /// Le LiDAR sous un pont décrit le fond franchi : ses pentes ne disent rien de la fixation de la caméra.
    #[test]
    fn photos_sur_un_pont_hors_du_modele() {
        let mut calage = sequence_calee();
        let attendue = calage.inclinaison("sans");
        let mut sur_le_pont = photo("seq", 0.0, 0.0, true);
        sur_le_pont.sol.as_mut().unwrap().devers = 1.5;
        calage.photos.insert("pont".into(), sur_le_pont);
        assert_ne!(calage.inclinaison("sans"), attendue);
        calage.ponts_par_photo.insert("pont".into(), true);
        assert_eq!(calage.inclinaison("sans"), attendue);
        // La photo affichée est sur un pont : les autres restent dans le modèle
        calage.ponts_par_photo.insert("sans".into(), false);
        calage.sur_un_pont = true;
        assert_eq!(calage.inclinaison("sans"), attendue);
    }

    #[test]
    fn seuil_elargi_en_dernier() {
        let mut calage = sequence_calee();
        calage.photos.get_mut("sans").unwrap().verticales_elargies =
            Some(verticales(1.0, 0.5, 75.0, false));
        // Le LiDAR passe avant le seuil élargi
        assert_eq!(
            calage.inclinaison("sans").unwrap().source,
            SourceInclinaison::LidarHd
        );
        calage.sur_un_pont = true;
        let i = calage.inclinaison("sans").unwrap();
        assert_eq!(i.source, SourceInclinaison::VerticalesSeuilElargi);
        assert_eq!(i.source.nom(), "verticales (seuil élargi)");
    }

    #[test]
    fn redresser_et_incliner() {
        let calage = sequence_calee();
        for (cap, elevation) in [(10.0, 5.0), (200.0, -30.0)] {
            let (c, e) = calage.redresser("p0", cap, elevation);
            let (cap2, elevation2) = calage.incliner("p0", c, e);
            assert!((cap2 - cap).abs() < 1e-9 && (elevation2 - elevation).abs() < 1e-9);
        }
        // Photo inconnue : seul le cap est ramené dans [0, 360[
        assert_eq!(calage.redresser("x", 370.0, 4.0), (10.0, 4.0));
        assert_eq!(calage.incliner("x", -10.0, 4.0), (350.0, 4.0));
    }

    #[test]
    fn depuis_verticale_borne_le_cosinus_a_moins_un() {
        let i = Inclinaison::depuis_verticale([0.0, 0.0, -1.0001], 0.1, SourceInclinaison::LidarHd);
        assert_eq!(i.inclinaison, 180.0);
    }
}
