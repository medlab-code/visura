// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profil en travers de la route sous une photo : bords, chutes, talus et dévers.
//!
//! Deux temps séparés. [`Route::de_la_photo`] et [`Lecture::preparer`] disent quels points de terrain lire, une fois par
//! photo ; [`calculer`] en tire le profil selon les [`Reglages`], sans rien relire : il peut être refait à chaque image
//! pendant qu'un curseur bouge.
//!
//! Porté de `web-measures` (`py/web_chutes.py`). Étude et écarts voulus avec le site : `docs/PROFILS.md`.

mod bord;
mod chute;
mod eau;
mod long;
mod nuage;
mod ouvrages;
mod plateforme;
mod route;
mod travers;

use crate::sol_vehicule::SourceSol;
use crate::triangulation::{ERREUR_LIDAR, ERREUR_RGE_ALTI};
use serde::{Deserialize, Serialize};

pub use bord::{Bord, OrigineBord, OrigineSeparateur, Separateur};
pub use chute::{Chute, ChuteManuelle, NaturePente, Pente, PointDeTalus, Talus, TalusManuel};
pub use eau::{CoursEau, Eau, Franchissement, LigneEau, Lue, SurfaceEau, TraverseeEau};
pub use long::{CASSURE_MIN_LONG, CASSURE_MIN_PCT, EnLong, GenreRepere, Repere, Suivi};
pub use nuage::{AnalyseFine, CLASSES_NUAGE, Demande, PointNuage, analyser, etendue_de_lecture};
pub use ouvrages::{Fond, Genre as GenreOuvrage, Ouvrage, Source as SourceTablier, Tablier};
pub use plateforme::Devers;
pub use route::{Carrefour, Route, SansRoute, Troncon};
pub(crate) use route::{droite_a, longueur, point_a, projeter, troncon_sur_le_pont};
pub use travers::{COUPES, DemiTravers, Lecture, Origine, PAS, Terrain, ZONE_MAX};

use bord::{BordLu, lire_bords};
use chute::AuDelaDuBord;
use plateforme::Plateforme;

/// Distance examinée par défaut de part et d'autre du milieu de la chaussée (m), choix de l'auteur du 20/11/2026.
pub const ZONE_DEFAUT: f64 = 10.0;

/// Côté de la route, vu dans le sens de la photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cote {
    Gauche,
    Droit,
}

impl Cote {
    pub const TOUS: [Self; 2] = [Self::Gauche, Self::Droit];

    /// Signe des abscisses de ce côté : positives à droite.
    pub fn signe(self) -> f64 {
        match self {
            Self::Gauche => -1.0,
            Self::Droit => 1.0,
        }
    }
}

/// Une valeur par côté de la route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParCote<T> {
    pub gauche: T,
    pub droit: T,
}

impl<T> ParCote<T> {
    fn de(mut valeur: impl FnMut(Cote) -> T) -> Self {
        Self {
            gauche: valeur(Cote::Gauche),
            droit: valeur(Cote::Droit),
        }
    }

    pub fn du(&self, cote: Cote) -> &T {
        match cote {
            Cote::Gauche => &self.gauche,
            Cote::Droit => &self.droit,
        }
    }

    pub fn du_mut(&mut self, cote: Cote) -> &mut T {
        match cote {
            Cote::Gauche => &mut self.gauche,
            Cote::Droit => &mut self.droit,
        }
    }
}

/// Choix de l'utilisateur : aucun ne demande de relire le terrain.
#[derive(Clone, Debug, PartialEq)]
pub struct Reglages {
    /// Distance examinée de part et d'autre du milieu de la chaussée (m), [`ZONE_MAX`] au plus.
    pub zone: f64,
    /// Travers retenus, dans l'ordre de [`COUPES`] ; celui de la photo l'est toujours.
    pub coupes: [bool; COUPES.len()],
    /// Bords réglés à la main (m depuis l'origine) : ils priment sur le relief, sur tous les travers.
    pub bords: ParCote<Option<f64>>,
    /// Chutes réglées à la main (m depuis le bord, qu'elles suivent).
    pub chute: ParCote<Option<ChuteManuelle>>,
    /// Talus réglés à la main (m depuis le bord, qu'ils suivent).
    pub talus: ParCote<Option<TalusManuel>>,
}

impl Default for Reglages {
    fn default() -> Self {
        Self {
            zone: ZONE_DEFAUT,
            coupes: [true; COUPES.len()],
            bords: ParCote::default(),
            chute: ParCote::default(),
            talus: ParCote::default(),
        }
    }
}

impl Reglages {
    fn retient(&self, travers: &DemiTravers) -> bool {
        travers.le_long == 0.0
            || COUPES
                .iter()
                .zip(self.coupes)
                .any(|(&coupe, retenue)| retenue && coupe == travers.le_long)
    }
}

/// Moitié d'un travers, à dessiner.
#[derive(Clone, Debug, PartialEq)]
pub struct DemiProfil {
    /// Distance devant la photo (m).
    pub le_long: f64,
    pub cote: Cote,
    /// Terrain lu : (distance à l'origine, altitude), en mètres.
    pub points: Vec<(f64, f64)>,
    pub bord: Bord,
    pub separateur: Option<Separateur>,
    /// Distance à l'origine où le terrain est remonté au-dessus du bord (m) : la chute n'est pas cherchée au-delà.
    pub arret: Option<f64>,
    /// Altitude de la plateforme posée sur le tablier d'un pont (m) ; `None` si le travers est mesuré sur le terrain.
    pub tablier: Option<f64>,
}

/// Résultats d'un côté de la route, sur l'ensemble des travers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResultatCote {
    /// `None` sous 0,5 m.
    pub chute: Option<Chute>,
    pub talus: Option<Talus>,
    /// Distance médiane au bord où le terrain remonte (m).
    pub arret: Option<f64>,
}

/// Largeur entre les deux bords du travers de la photo (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Largeur {
    pub valeur: f64,
    /// À deux écarts-types, seulement si les deux bords sont lus dans le relief.
    pub incertitude: Option<f64>,
}

/// Profil en travers calculé.
#[derive(Clone, Debug, PartialEq)]
pub struct Profil {
    pub source: SourceSol,
    /// Incertitude d'une différence d'altitudes (m), à deux écarts-types.
    pub incertitude_hauteur: f64,
    pub travers: Vec<DemiProfil>,
    pub cotes: ParCote<ResultatCote>,
    pub largeur: Option<Largeur>,
    /// `None` en RGE ALTI, trop imprécis.
    pub devers: Option<Devers>,
    /// Profil le long de la route ; `None` sans route ou sans assez de terrain lu.
    pub en_long: Option<EnLong>,
    /// Eau de la BD TOPO sur le travers : complément qualitatif, vide sans réponse du service.
    pub eau: Eau,
}

impl Profil {
    /// Moitié du travers situé à `le_long` mètres devant la photo.
    pub fn demi(&self, le_long: f64, cote: Cote) -> Option<&DemiProfil> {
        demi(&self.travers, le_long, cote)
    }
}

fn demi(travers: &[DemiProfil], le_long: f64, cote: Cote) -> Option<&DemiProfil> {
    travers
        .iter()
        .find(|t| t.le_long == le_long && t.cote == cote)
}

/// Profil d'après le terrain lu ; `None` sans aucune altitude. La route sert aux repères du profil en long, l'eau lue
/// qualifie le travers. Sous un tablier (`sur_un_pont` et pont de la BD TOPO dont le MNT lit le fond franchi), la
/// plateforme des travers couverts se pose à l'altitude du tablier déduite de l'en long : bords à la largeur type
/// (sauf réglés à la main), chutes et dévers non mesurés. Les travers hors du pont, ou quand le MNT lit le tablier
/// lui-même, restent mesurés sur le relief. `tablier_rtk` : altitude du sol sous la caméra (séquence vérifiée
/// précise) quand la photo est posée dessus : il mesure l'altitude du tablier au lieu de la déduire des culées.
pub fn calculer(
    lecture: &Lecture,
    terrain: &Terrain,
    reglages: &Reglages,
    route: &Route,
    eau_lue: &Lue,
    sur_un_pont: bool,
    tablier_rtk: Option<f64>,
) -> Option<Profil> {
    let retient = |t: &DemiTravers| reglages.retient(t);
    let (source, altitudes) = terrain.choisir(lecture, reglages.zone, retient)?;
    // L'en long d'abord : c'est lui qui pose les tabliers sur lesquels la plateforme des travers se pose.
    let en_long = long::calculer(
        route,
        &lecture.altitudes_en_long(altitudes).collect::<Vec<_>>(),
        route.nom.as_deref(),
        eau_lue,
        tablier_rtk,
    );
    // Plateforme d'un travers posée sur un tablier : travers couvert par un pont dont le MNT lit le fond franchi.
    let tablier_de = |le_long: f64| -> Option<f64> {
        if !sur_un_pont {
            return None;
        }
        let ouvrage = en_long.as_ref()?.ouvrages.iter().find(|o| {
            o.genre == GenreOuvrage::Pont && o.de <= le_long && le_long <= o.a && o.fond_lu()
        })?;
        Some(ouvrage.tablier.as_ref()?.niveau(le_long))
    };
    let lus: Vec<_> = lecture
        .par_travers(altitudes)
        .filter(|(t, _)| retient(t))
        .collect();
    let en_l_air: Vec<bool> = lus
        .iter()
        .map(|(t, _)| tablier_de(t.le_long).is_some())
        .collect();
    let mut travers: Vec<DemiProfil> = Vec::with_capacity(lus.len());
    for (&(t, z), bord) in lus.iter().zip(lire_bords(&lus, &en_l_air)) {
        travers.extend(
            bord.map(|lu| demi_profil(t, z, lu, *reglages.bords.du(t.cote), tablier_de(t.le_long))),
        );
    }
    let au_dela = lire_au_dela(&lus, &mut travers, reglages.zone, &|l| {
        tablier_de(l).is_some()
    });
    // Sous un tablier, la plateforme est posée au-dessus du fond : chutes, talus, arrêts et dévers n'ont pas de sens
    // (ils décrivent le fond franchi, pas la route portée par le pont).
    let photo_en_l_air = tablier_de(0.0).is_some();
    let cotes = ParCote::de(|cote| {
        let du_cote = au_dela.du(cote);
        let (chute, talus) = if photo_en_l_air {
            (None, None)
        } else {
            chute::retenir(du_cote, *reglages.chute.du(cote), *reglages.talus.du(cote))
        };
        ResultatCote {
            chute,
            talus,
            arret: if photo_en_l_air {
                None
            } else {
                arret_median(du_cote)
            },
        }
    });
    let largeur = largeur(&travers);
    let devers = (source == SourceSol::LidarHd && !photo_en_l_air).then(|| {
        let nombre = lus.iter().filter(|(t, _)| t.cote == Cote::Droit).count();
        plateforme::devers(&plateformes(&travers), nombre)
    });
    let (_, droite) = route.repere(0.0);
    Some(Profil {
        source,
        incertitude_hauteur: incertitude_hauteur(source),
        travers,
        cotes,
        largeur,
        devers,
        en_long,
        eau: eau::calculer(droite, route, eau_lue),
    })
}

fn demi_profil(
    travers: &DemiTravers,
    altitudes: &[Option<f64>],
    lu: BordLu,
    manuel: Option<f64>,
    tablier: Option<f64>,
) -> DemiProfil {
    DemiProfil {
        le_long: travers.le_long,
        cote: travers.cote,
        points: altitudes
            .iter()
            .enumerate()
            .filter_map(|(k, z)| Some((k as f64 * PAS, (*z)?)))
            .collect(),
        bord: manuel.map_or(lu.bord, |distance| Bord {
            distance,
            origine: OrigineBord::Manuel,
        }),
        separateur: lu.separateur,
        arret: None,
        tablier,
    }
}

/// Terrain au-delà des bords, par côté, du travers le plus proche de la photo au plus éloigné. La distance examinée part du
/// milieu de la chaussée, entre les deux bords du travers. Note sur chaque travers l'endroit où le terrain remonte.
/// Les travers posés sur un tablier (`en_l_air`, par distance le_long) sont laissés de côté : le terrain sous eux est
/// le fond franchi, pas la route.
fn lire_au_dela(
    lus: &[(&DemiTravers, &[Option<f64>])],
    travers: &mut [DemiProfil],
    zone: f64,
    en_l_air: &dyn Fn(f64) -> bool,
) -> ParCote<Vec<AuDelaDuBord>> {
    let mut sortie = ParCote::<Vec<AuDelaDuBord>>::default();
    let mut proches: Vec<_> = lus.iter().collect();
    proches.sort_by(|a, b| a.0.le_long.abs().total_cmp(&b.0.le_long.abs()));
    for (t, altitudes) in proches {
        if en_l_air(t.le_long) {
            continue;
        }
        let bord_de = |cote| demi(travers, t.le_long, cote).map(|p| p.bord.distance);
        let Some(bord) = bord_de(t.cote) else {
            continue;
        };
        let oppose = match t.cote {
            Cote::Gauche => Cote::Droit,
            Cote::Droit => Cote::Gauche,
        };
        let demi_largeur = (bord + bord_de(oppose).unwrap_or(0.0)) / 2.0;
        let etendue = (zone - demi_largeur).max(travers::ZONE_MIN);
        let Some(lu) = chute::lire(altitudes, t.le_long, bord, etendue) else {
            continue;
        };
        if let Some(profil) = travers
            .iter_mut()
            .find(|p| p.le_long == t.le_long && p.cote == t.cote)
        {
            profil.arret = lu.arret.map(|arret| bord + arret);
        }
        sortie.du_mut(t.cote).push(lu);
    }
    sortie
}

fn arret_median(travers: &[AuDelaDuBord]) -> Option<f64> {
    let mut arrets: Vec<f64> = travers.iter().filter_map(|t| t.arret).collect();
    arrets.sort_by(f64::total_cmp);
    arrets.get(arrets.len() / 2).copied()
}

/// Plateforme de chaque travers lu des deux côtés.
fn plateformes(travers: &[DemiProfil]) -> Vec<Plateforme> {
    travers
        .iter()
        .filter(|t| t.cote == Cote::Droit)
        .filter_map(|droit| {
            let gauche = demi(travers, droit.le_long, Cote::Gauche)?;
            let a_gauche = gauche.points.iter().skip(1).map(|&(d, z)| (-d, z)); // l'origine est déjà à droite
            Some(Plateforme {
                points: a_gauche.chain(droit.points.iter().copied()).collect(),
                bords: (-gauche.bord.distance, droit.bord.distance),
                separateur: droit
                    .separateur
                    .map(|s| (s.debut, s.fin))
                    .or(gauche.separateur.map(|s| (-s.fin, -s.debut))),
            })
        })
        .collect()
}

fn largeur(travers: &[DemiProfil]) -> Option<Largeur> {
    let [gauche, droit] = Cote::TOUS.map(|cote| demi(travers, 0.0, cote).map(|t| t.bord));
    let (gauche, droit) = (gauche?, droit?);
    // Bord lu au dernier point de la chaussée : il est n'importe où dans le pas qui suit (loi uniforme, écart type du pas / √12),
    // des deux côtés
    let relief = [gauche, droit]
        .iter()
        .all(|b| b.origine == OrigineBord::Relief);
    Some(Largeur {
        valeur: gauche.distance + droit.distance,
        incertitude: relief.then(|| 2.0 * PAS * (2.0_f64 / 12.0).sqrt()),
    })
}

/// Deux altitudes du même modèle de terrain, à deux écarts-types.
fn incertitude_hauteur(source: SourceSol) -> f64 {
    let altitude = match source {
        SourceSol::LidarHd => ERREUR_LIDAR,
        SourceSol::RgeAlti => ERREUR_RGE_ALTI,
    };
    2.0 * altitude * std::f64::consts::SQRT_2
}

#[cfg(test)]
mod tests;
