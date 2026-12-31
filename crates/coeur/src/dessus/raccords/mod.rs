// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Raccords : recaler la photo affichée et ses voisines les unes sur les autres (lot D4, `docs/VUE-DU-DESSUS.md` § 3quinquies).
//!
//! Les photos (la photo affichée et une ou deux voisines) sont dessinées en gris sur le sol, dans un repère commun de 3 cm
//! par pixel ([`dessin`]). Les écarts entre leurs détails sont mesurés par corrélation de blocs ([`blocs`]). Un ajustement
//! en moindres carrés robustes ([`ajustement`]) en tire le tangage et le roulis de la photo affichée, et pour chaque voisine
//! sa position, son cap, son tangage, son roulis et sa hauteur : l'effet de chaque inconnue sur le sol est calculé avec le
//! relief ([`camera`]). Le résultat n'est retenu que si l'écart au bord du véhicule masqué baisse et si la correction reste
//! plausible ([`controle`]). La position et le cap de la photo affichée ne changent jamais.
//!
//! Panoramas en gris fournis par l'appelant ([`gris`]) : l'image de base et, s'il y en a, des tuiles HD. Aucune
//! entrée-sortie.
//!
//! Méthode, constantes et mesures : étude D4 du 18/12/2026 (`docs/VUE-DU-DESSUS.md` § 3quinquies).

pub mod ajustement;
pub mod blocs;
pub mod camera;
#[cfg(test)]
mod cas_reels;
pub mod controle;
pub mod deformation;
pub mod dessin;
#[cfg(test)]
mod essais;
pub mod gris;
pub(in crate::dessus) mod outils;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use geo::geodesie::LonLat;

use crate::dessus::pose::{OrigineInclinaison, PoseDessus, SIGMA_ROUTE, SIGMA_TANGAGE_RACCORDS};
use crate::dessus::raccords::ajustement::{
    Ajuste, EcartRestant, Entree, Libre, PeuDeMesures, ajuster_avec_initiaux,
};
use crate::dessus::raccords::camera::{
    A_GAUCHE, Camera, Correction, HAUTEUR, INCONNUES, LACET, LE_LONG, ROULIS, Sol, TANGAGE,
};
use crate::dessus::raccords::controle::{controler_au_bord, ecart_au_bord_depuis_vues};
use crate::dessus::raccords::deformation::ChampDeformation;
use crate::dessus::raccords::dessin::{DessinInitial, Repere, VueDessin, dessiner_initial};
use crate::dessus::raccords::gris::Panorama;
use crate::dessus::raccords::outils::{en_meme_temps, en_parallele};
use crate::dessus::source::Photos;
use crate::repere::{PointLocal, vers_geographique};

/// Écart-type a priori de chaque inconnue d'une voisine (m ou degrés) : 0,3 m en position, 1° en cap, tangage et roulis, 1 cm
/// en hauteur. `PRIOR` du banc de l'étude D4 du 18/12/2026, qui reprend `JOIN_PRIOR` du site (`src/dessus-cv.js:614`, 0,3 m,
/// 0,3 m, 1°, 1°, 0,5 cm, 1°) avec 1 cm en hauteur : la hauteur de la caméra est celle du profil, confondue avec la position
/// des voisines si on la laisse libre (étude D4).
pub const A_PRIORI_VOISINE: Correction = {
    let mut a_priori = [0.0; INCONNUES];
    a_priori[LE_LONG] = 0.3;
    a_priori[A_GAUCHE] = 0.3;
    a_priori[TANGAGE] = 1.0;
    a_priori[LACET] = 1.0;
    a_priori[HAUTEUR] = 0.01;
    a_priori[ROULIS] = 1.0;
    a_priori
};
/// Correction maximale d'une voisine par inconnue : `LIM` du banc de l'étude D4 (celles de `JOIN_LIMIT` du site, 1,2 m,
/// 1,2 m, 3°, 3°, 3°, avec 12 cm en hauteur au lieu de 6 cm).
pub const LIMITE_VOISINE: Correction = {
    let mut limite = [0.0; INCONNUES];
    limite[LE_LONG] = 1.2;
    limite[A_GAUCHE] = 1.2;
    limite[TANGAGE] = 3.0;
    limite[LACET] = 3.0;
    limite[HAUTEUR] = 0.12;
    limite[ROULIS] = 3.0;
    limite
};
/// Correction maximale (degrés) du tangage et du roulis de la photo affichée : choix de Visura, la limite de 3° des réglettes
/// (`REGLETTE_MAX`) et des voisines.
pub const LIMITE_AFFICHEE: f64 = 3.0;
/// Les mesures d'un même raccord se recouvrent et se trompent ensemble : elles valent bien moins que leur nombre. L'a priori
/// sur l'inclinaison de la photo affichée est donc divisé par 10 (variance des mesures comptée 100 fois). Sans cela, le
/// roulis commun aux trois photos, que les raccords voient mal, partait jusqu'à 4,4° sur une route droite : raccords beaux,
/// largeurs fausses. Choix de Visura, étude D5 du 18/12/2026 (`docs/VUE-DU-DESSUS.md` § 3sexies).
pub const RESSERREMENT_INCLINAISON: f64 = 10.0;

/// Écart médian au bord (m) jusqu'auquel des photos sont bien calées : le pire écart après recalage en ligne droite de
/// l'étude D5 (5,5 cm, images SD, `docs/VUE-DU-DESSUS.md` § 3sexies). Sert à deux choix de Visura : des photos déjà à cet écart
/// n'ont pas besoin d'être recalées, et un recalage sur une seule voisine doit y arriver pour être retenu.
pub const ECART_BIEN_CALE: f64 = 0.055;

/// Pourquoi le recalage n'est pas retenu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refus {
    /// Aucune voisine, ou un panorama de moins que de photos.
    DonneesIncompletes,
    /// Pas assez de mesures entre les photos (sans texture, sans recouvrement).
    PeuDeMesures(PeuDeMesures),
    /// Une correction dépasse sa limite : photo (0 : l'affichée), inconnue (indice de [`camera`]) et valeur.
    CorrectionTropGrande {
        photo: usize,
        inconnue: usize,
        valeur: f64,
    },
    /// Trop peu de mesures au bord du véhicule masqué pour juger l'écart.
    BordSansMesures,
    /// L'écart médian au bord (m) ne baisse pas.
    EcartNonReduit { avant: f64, apres: f64 },
    /// Le recalage n'aboutit pas, mais l'écart médian au bord (m) était déjà d'au plus [`ECART_BIEN_CALE`] : les poses
    /// d'origine conviennent.
    DejaBienCalees { ecart: f64 },
}

impl Refus {
    /// Raison en français, pour l'affichage.
    pub fn texte(&self) -> String {
        match self {
            Self::DonneesIncompletes => "aucune voisine, ou un panorama manque".to_owned(),
            Self::PeuDeMesures(m) => format!(
                "pas assez de mesures entre les photos ({} retenues sur {})",
                m.retenues, m.faites
            ),
            Self::CorrectionTropGrande {
                photo,
                inconnue,
                valeur,
            } => texte_correction_trop_grande(*photo, *inconnue, *valeur),
            Self::BordSansMesures => "pas assez de mesures au bord du véhicule".to_owned(),
            Self::EcartNonReduit { avant, apres } => format!(
                "l'écart au bord ne baisse pas ({} cm avant, {} cm après)",
                en_francais(avant * 100.0, 1),
                en_francais(apres * 100.0, 1)
            ),
            Self::DejaBienCalees { ecart } => format!(
                "déjà bien calés, écart de {} cm entre photos",
                en_francais(ecart * 100.0, 1)
            ),
        }
    }
}

/// Nombre à `decimales` décimales, virgule décimale et vrai signe moins.
fn en_francais(valeur: f64, decimales: usize) -> String {
    format!("{valeur:.decimales$}")
        .replace('.', ",")
        .replace('-', "−")
}

/// « tangage de la photo affichée : 3,4° (limite 3,0°) » : l'inconnue et la photo, la valeur et la limite avec leur
/// unité (m, cm pour la hauteur, degrés).
fn texte_correction_trop_grande(photo: usize, inconnue: usize, valeur: f64) -> String {
    let (nom, unite, echelle, decimales) = match inconnue {
        LE_LONG => ("position le long de la route", " m", 1.0, 2),
        A_GAUCHE => ("position en travers", " m", 1.0, 2),
        TANGAGE => ("tangage", "°", 1.0, 2),
        LACET => ("cap", "°", 1.0, 2),
        HAUTEUR => ("hauteur", " cm", 100.0, 1),
        _ => ("roulis", "°", 1.0, 2),
    };
    let de_la_photo = if photo == 0 {
        "photo affichée"
    } else {
        "photo voisine"
    };
    format!(
        "correction trop grande : {nom} de la {de_la_photo}, {}{unite} (limite {}{unite})",
        en_francais(valeur * echelle, decimales),
        en_francais(limite_de(photo, inconnue) * echelle, decimales)
    )
}

/// Correction maximale d'une inconnue d'une photo (0 : l'affichée).
fn limite_de(photo: usize, inconnue: usize) -> f64 {
    match photo {
        0 => LIMITE_AFFICHEE,
        _ => LIMITE_VOISINE[inconnue],
    }
}

/// Une voisine recalée.
#[derive(Clone, Copy, Debug)]
pub struct VoisineRecalee {
    /// Position corrigée (m, est et nord depuis la caméra de la photo affichée).
    pub position: PointLocal,
    /// Pose corrigée : position, cap, hauteur, inclinaison.
    pub pose: PoseDessus,
}

/// Recalage retenu.
#[derive(Clone, Debug)]
pub struct Recalage {
    /// Pose corrigée de la photo affichée : sa position et son cap ne changent pas.
    pub affichee: PoseDessus,
    /// Poses et positions corrigées des voisines, dans l'ordre donné.
    pub voisines: Vec<VoisineRecalee>,
    /// Correction de chaque photo (0 : l'affichée), dans les unités de [`camera`].
    pub corrections: Vec<Correction>,
    /// Écart médian (m, valeur absolue) au bord du véhicule masqué, avant et après.
    pub ecart_avant: f64,
    pub ecart_apres: f64,
    /// Mesures retenues par l'ajustement, et mesures faites.
    pub mesures: usize,
    pub mesures_faites: usize,
    /// Écart-type robuste (m) des résidus de l'ajustement.
    pub dispersion: f64,
    /// Écarts qui restent après la correction, aux mesures retenues : de quoi lisser une déformation légère (D4c). La
    /// valeur est le décalage du contenu de la seconde photo de la paire par rapport à la première.
    pub ecarts_restants: Vec<EcartRestant>,
    /// Champ de déformation légère de chaque voisine (même ordre que `voisines`), affichage seulement (D4c).
    pub deformations: Vec<Arc<ChampDeformation>>,
    /// Rang (dans `voisines`) de la seule voisine recalée, quand le recalage de toutes ensemble a échoué : les autres gardent
    /// leur pose d'origine. `None` : toutes sont recalées.
    pub seule_voisine: Option<usize>,
}

/// Inconnues libres : tangage et roulis de la photo affichée, les six de chaque voisine.
pub(crate) fn inconnues_libres(affichee: &PoseDessus, voisines: usize) -> Vec<Libre> {
    let sigma = affichee.sigma_inclinaison;
    let mut libres = vec![
        Libre {
            photo: 0,
            inconnue: TANGAGE,
            a_priori: SIGMA_ROUTE.tangage.min(sigma.tangage) / RESSERREMENT_INCLINAISON,
        },
        Libre {
            photo: 0,
            inconnue: ROULIS,
            a_priori: SIGMA_ROUTE.roulis.min(sigma.roulis) / RESSERREMENT_INCLINAISON,
        },
    ];
    for photo in 1..=voisines {
        libres.extend((0..INCONNUES).map(|inconnue| Libre {
            photo,
            inconnue,
            a_priori: A_PRIORI_VOISINE[inconnue],
        }));
    }
    libres
}

/// Première correction qui dépasse sa limite, ou `None`.
pub(crate) fn depassement(corrections: &[Correction]) -> Option<Refus> {
    corrections
        .iter()
        .enumerate()
        .find_map(|(photo, correction)| {
            (0..INCONNUES).find_map(|inconnue| {
                (correction[inconnue].abs() > limite_de(photo, inconnue)).then_some(
                    Refus::CorrectionTropGrande {
                        photo,
                        inconnue,
                        valeur: correction[inconnue],
                    },
                )
            })
        })
}

/// Pose corrigée d'une photo : la pose de la caméra corrigée de `d`, avec l'incertitude de l'inclinaison lue sur les
/// raccords. Hors sol plat, l'origine devient [`OrigineInclinaison::Raccords`] et l'écart-type du tangage
/// [`SIGMA_TANGAGE_RACCORDS`] (ou celui de la pose s'il est plus petit) ; celui du roulis reste celui de la pose. Sol plat :
/// incertitude et origine inchangées, aucun resserrement.
pub(crate) fn pose_recalee(
    camera: &Camera,
    d: &Correction,
    origine_geographique: LonLat,
) -> PoseDessus {
    let vue = camera.vue(d);
    let depart = camera.photo.pose;
    let position = PointLocal {
        est: vue.position[0],
        nord: vue.position[1],
    };
    let mut pose = PoseDessus {
        position: vers_geographique(position, origine_geographique),
        ..vue.pose
    };
    if depart.sol_plat.is_none() {
        pose.origine_inclinaison = OrigineInclinaison::Raccords;
        pose.sigma_inclinaison.tangage =
            SIGMA_TANGAGE_RACCORDS.min(depart.sigma_inclinaison.tangage);
    }
    pose
}

/// Ce que l'ajustement et le contrôle ont mesuré, avant de décider de retenir le recalage.
pub(crate) struct Calcul {
    ajuste: Ajuste,
    ecart_avant: f64,
    ecart_apres: f64,
    ecarts_bord: Vec<EcartRestant>,
}

/// Données communes aux essais d'un recalage : caméras, repère commun et dessins initiaux à pose d'origine.
struct Base<'a> {
    entrees: Vec<Entree<'a>>,
    repere: Repere,
    initiaux: Vec<DessinInitial>,
}

impl<'a> Base<'a> {
    fn preparer(photos: &Photos<'a>, panoramas: &[&'a Panorama]) -> Self {
        let entrees = entrees_de(photos, panoramas);
        let repere = Repere::autour(&entrees[0].camera);
        let initiaux = en_parallele(&(0..entrees.len()).collect::<Vec<_>>(), |&k| {
            dessiner_initial(&entrees[k].camera, entrees[k].panorama, &repere)
        });
        Self {
            entrees,
            repere,
            initiaux,
        }
    }
}

/// Ajuste les poses et mesure l'écart au bord avant et après.
#[cfg(test)]
pub(crate) fn calculer(photos: &Photos, panoramas: &[&Panorama]) -> Result<Calcul, Refus> {
    calculer_avec_arret(photos, panoramas, &AtomicBool::new(false)).expect("sans demande d'arrêt")
}

/// Comme [`calculer`], mais s'interrompt et renvoie `None` dès que `arret` passe à `true`.
#[cfg(test)]
fn calculer_avec_arret(
    photos: &Photos,
    panoramas: &[&Panorama],
    arret: &AtomicBool,
) -> Option<Result<Calcul, Refus>> {
    if arret.load(Ordering::Relaxed) {
        return None;
    }
    if photos.voisines.is_empty() || panoramas.len() != 1 + photos.voisines.len() {
        return Some(Err(Refus::DonneesIncompletes));
    }
    let base = Base::preparer(photos, panoramas);
    let initiaux: Vec<&DessinInitial> = base.initiaux.iter().collect();
    calculer_sur_base(&base.entrees, &base.repere, &initiaux, arret)
}

fn calculer_sur_base(
    entrees: &[Entree],
    repere: &Repere,
    initiaux: &[&DessinInitial],
    arret: &AtomicBool,
) -> Option<Result<Calcul, Refus>> {
    let libres = inconnues_libres(entrees[0].camera.photo.pose, entrees.len() - 1);
    let voisines: Vec<usize> = (1..entrees.len()).collect();
    let vues_ajustement: Vec<VueDessin<'_>> = initiaux.iter().map(|d| d.vue_ajustement()).collect();
    let vues_controle: Vec<VueDessin<'_>> = initiaux.iter().map(|d| d.vue_controle()).collect();
    // L'écart de départ ne dépend pas de l'ajustement : calculé en même temps
    let (ajuste, avant) = en_meme_temps(
        || ajuster_avec_initiaux(entrees, &libres, repere, Some(&vues_ajustement), arret),
        || {
            if arret.load(Ordering::Relaxed) {
                None
            } else {
                Some(ecart_au_bord_depuis_vues(&vues_controle, &voisines, repere))
            }
        },
    );
    let ajuste = match ajuste? {
        Ok(ajuste) => ajuste,
        Err(peu) => return Some(Err(Refus::PeuDeMesures(peu))),
    };
    if arret.load(Ordering::Relaxed) {
        return None;
    }
    let apres = match controler_au_bord(entrees, &voisines, &ajuste.corrections, repere) {
        Some(apres) => apres,
        None => return Some(Err(Refus::BordSansMesures)),
    };
    let ecart_avant = match avant? {
        Some(ecart) => ecart,
        None => return Some(Err(Refus::BordSansMesures)),
    };
    Some(Ok(Calcul {
        ecart_avant,
        ecart_apres: apres.mediane,
        ecarts_bord: apres.ecarts,
        ajuste,
    }))
}

fn entrees_de<'a>(photos: &Photos<'a>, panoramas: &[&'a Panorama]) -> Vec<Entree<'a>> {
    let sol = Sol::nouveau(photos.sol);
    std::iter::once(&photos.affichee)
        .chain(photos.voisines)
        .zip(panoramas)
        .map(|(photo, panorama)| Entree {
            camera: Camera::nouvelle(*photo, sol),
            panorama,
        })
        .collect()
}

/// Recale la photo affichée et ses voisines `photos.voisines`. `panoramas` : leurs images en gris, la photo affichée d'abord
/// puis les voisines dans le même ordre. `photos.sol` : terrain autour de la photo affichée
/// (altitudes absolues), `None` en sol plat.
///
/// Retenu seulement si les corrections restent dans leurs limites et si l'écart médian au bord du véhicule masqué baisse.
/// Sinon, sauf si les photos étaient déjà bien calées, chaque voisine est essayée seule : une mauvaise voisine (véhicule
/// en travers, GPS qui saute) ne prive pas l'autre de son recalage. Le meilleur essai est retenu s'il arrive à
/// [`ECART_BIEN_CALE`].
///
/// Lent (de l'ordre de la demi-seconde par essai, trois au plus) : à lancer dans un fil de fond.
pub fn recaler(photos: &Photos, panoramas: &[&Panorama]) -> Result<Recalage, Refus> {
    recaler_avec_arret(photos, panoramas, &AtomicBool::new(false)).expect("sans demande d'arrêt")
}

/// Comme [`recaler`], mais s'interrompt et renvoie `None` dès que `arret` passe à `true`.
pub fn recaler_avec_arret(
    photos: &Photos,
    panoramas: &[&Panorama],
    arret: &AtomicBool,
) -> Option<Result<Recalage, Refus>> {
    if arret.load(Ordering::Relaxed) {
        return None;
    }
    if photos.voisines.is_empty() || panoramas.len() != 1 + photos.voisines.len() {
        return Some(Err(Refus::DonneesIncompletes));
    }
    let base = Base::preparer(photos, panoramas);
    let initiaux: Vec<&DessinInitial> = base.initiaux.iter().collect();
    let refus = match recaler_ensemble_sur_base(&base.entrees, &base.repere, &initiaux, arret)? {
        Ok(recalage) => return Some(Ok(recalage)),
        Err(refus @ (Refus::DonneesIncompletes | Refus::DejaBienCalees { .. })) => {
            return Some(Err(refus));
        }
        Err(refus) => refus,
    };
    if photos.voisines.len() < 2 {
        return Some(Err(refus));
    }
    let mut meilleur: Option<Recalage> = None;
    for voisine in 0..photos.voisines.len() {
        if arret.load(Ordering::Relaxed) {
            return None;
        }
        if let Some(recalage) = recaler_sur_une_seule(photos, &base, voisine, arret)?
            && recalage.ecart_apres <= ECART_BIEN_CALE
            && meilleur
                .as_ref()
                .is_none_or(|m| recalage.ecart_apres < m.ecart_apres)
        {
            meilleur = Some(recalage);
        }
    }
    Some(meilleur.ok_or(refus))
}

/// Recalage de la photo affichée et de la seule voisine de rang `voisine` ; les autres gardent leur pose d'origine, sans
/// correction ni déformation. Renvoie `None` si `arret` est demandé, `Some(None)` si cet essai est refusé.
fn recaler_sur_une_seule(
    photos: &Photos,
    base: &Base,
    voisine: usize,
    arret: &AtomicBool,
) -> Option<Option<Recalage>> {
    let entrees = [
        Entree {
            camera: base.entrees[0].camera,
            panorama: base.entrees[0].panorama,
        },
        Entree {
            camera: base.entrees[voisine + 1].camera,
            panorama: base.entrees[voisine + 1].panorama,
        },
    ];
    let initiaux = [&base.initiaux[0], &base.initiaux[voisine + 1]];
    let Ok(mut recalage) = recaler_ensemble_sur_base(&entrees, &base.repere, &initiaux, arret)?
    else {
        return Some(None);
    };
    let recalee = recalage.voisines[0];
    let deformation = Arc::clone(&recalage.deformations[0]);
    let correction = recalage.corrections[1];
    recalage.voisines = photos
        .voisines
        .iter()
        .map(|photo| VoisineRecalee {
            position: photo.position,
            pose: *photo.pose,
        })
        .collect();
    recalage.voisines[voisine] = recalee;
    let sans_deformation = Arc::new(ChampDeformation::nul());
    recalage.deformations = vec![sans_deformation; photos.voisines.len()];
    recalage.deformations[voisine] = deformation;
    recalage
        .corrections
        .resize(1 + photos.voisines.len(), [0.0; INCONNUES]);
    recalage.corrections[1] = [0.0; INCONNUES];
    recalage.corrections[voisine + 1] = correction;
    for ecart in &mut recalage.ecarts_restants {
        ecart.paire = (0, voisine + 1);
    }
    recalage.seule_voisine = Some(voisine);
    Some(Some(recalage))
}

/// `refus`, ou [`Refus::DejaBienCalees`] si l'écart de départ `ecart` (m) était déjà bon.
pub(crate) fn refus_ou_deja_bien_calees(refus: Refus, ecart: f64) -> Refus {
    if ecart <= ECART_BIEN_CALE {
        Refus::DejaBienCalees { ecart }
    } else {
        refus
    }
}

/// Recalage de la photo affichée et de toutes les voisines présentes dans `entrees`.
fn recaler_ensemble_sur_base(
    entrees: &[Entree],
    repere: &Repere,
    initiaux: &[&DessinInitial],
    arret: &AtomicBool,
) -> Option<Result<Recalage, Refus>> {
    let Calcul {
        ajuste,
        ecart_avant,
        ecart_apres,
        ecarts_bord,
    } = match calculer_sur_base(entrees, repere, initiaux, arret)? {
        Ok(calcul) => calcul,
        Err(refus) => return Some(Err(refus)),
    };
    if let Some(refus) = depassement(&ajuste.corrections) {
        return Some(Err(refus_ou_deja_bien_calees(refus, ecart_avant)));
    }
    if ecart_apres >= ecart_avant {
        let refus = Refus::EcartNonReduit {
            avant: ecart_avant,
            apres: ecart_apres,
        };
        return Some(Err(refus_ou_deja_bien_calees(refus, ecart_avant)));
    }
    let origine = entrees[0].camera.photo.pose.position;
    let affichee = PoseDessus {
        position: origine,
        ..pose_recalee(&entrees[0].camera, &ajuste.corrections[0], origine)
    };
    let voisines = (1..entrees.len())
        .map(|k| {
            let position = entrees[k].camera.vue(&ajuste.corrections[k]).position;
            VoisineRecalee {
                position: PointLocal {
                    est: position[0],
                    nord: position[1],
                },
                pose: pose_recalee(&entrees[k].camera, &ajuste.corrections[k], origine),
            }
        })
        .collect();
    let seuil = (3.0 * ajuste.dispersion).clamp(0.03, deformation::DEPLACEMENT_MAX);
    let mut tous = ajuste.restes.clone();
    tous.extend(ecarts_bord.into_iter().filter(|e| e.valeur.abs() <= seuil));
    let deformations = (1..entrees.len())
        .map(|v| Arc::new(deformation::calculer(&tous, v)))
        .collect();
    Some(Ok(Recalage {
        affichee,
        voisines,
        corrections: ajuste.corrections,
        ecart_avant,
        ecart_apres,
        mesures: ajuste.retenues,
        mesures_faites: ajuste.faites,
        dispersion: ajuste.dispersion,
        ecarts_restants: ajuste.restes,
        deformations,
        seule_voisine: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::contour::Contour;
    use crate::dessus::pose::OrigineHauteur;
    use crate::dessus::source::PhotoDessus;

    #[test]
    fn recaler_avec_arret_renvoie_none_immediatement() {
        let pose = PoseDessus {
            position: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            cap: 0.0,
            hauteur: 2.0,
            origine_hauteur: OrigineHauteur::Profil,
            hauteur_sigma: 0.04,
            verticale_vraie: [0.0, 0.0, 1.0],
            sigma_inclinaison: SIGMA_ROUTE,
            origine_inclinaison: OrigineInclinaison::Route,
            sol_plat: None,
            niveau_sol: Some(250.0),
            sigma_sol: 0.02,
            origine_sigma_sol: crate::dessus::pose::OrigineSigmaSol::LidarHd,
        };
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(
                PointLocal {
                    est: 0.0,
                    nord: 0.0,
                },
                &pose,
                &Contour::Ellipse,
            ),
            voisines: &[],
            sol: None,
        };
        assert!(recaler_avec_arret(&photos, &[], &AtomicBool::new(true)).is_none());
    }
}
