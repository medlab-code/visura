// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Précision de la position GPS des photos, vérifiée d'après leurs métadonnées.
//!
//! Panoramax annonce souvent une précision générique (2 m pour le matériel de relevé). Une photo est jugée précise
//! (au décimètre) :
//! - si son EXIF déclare une précision (`GPSHPositioningError`) d'au plus [`PRECISION_DECLAREE_MAX`] ;
//! - ou si sa position a reçu une correction différentielle (`GPSDifferential`) et que cela se vérifie sur sa
//!   séquence : pour les photos voisines, l'altitude GPS (convertie en NGF) moins le sol LiDAR HD sous la photo,
//!   c'est-à-dire la hauteur de la caméra, est constante à [`ECART_TYPE_MAX`] près, sans dériver de plus de
//!   [`DERIVE_MAX`]. Un GPS non recalé (DGPS, GPS simple) varie de plusieurs décimètres. Si la portion de séquence
//!   autour de la photo est refusée (pont, défaut du LiDAR), d'autres portions de la séquence sont essayées : une seule
//!   vérifiée suffit pour toute la séquence. C'est le cas des photos imajbox 360 HD (RTK et centrale inertielle : 4,7 cm
//!   sur 100 photos à Pouilly-en-Auxois).
//!
//! Les mesures ne sont pleinement fiables qu'avec à la fois une position vérifiée précise et le LiDAR HD sous la photo ;
//! sinon l'outil est en mode dégradé (hauteur de caméra et inclinaison à caler, sol approximatif sans LiDAR).
//!
//! Porté de `web-measures` (`py/core/precision.py`), sans réseau : ce module décide, l'appelant lit. Chaque étape reçoit
//! ce qui vient d'être lu (ou l'erreur du service, en texte) et rend le résultat, ou la prochaine lecture à faire :
//!
//! 1. [`demarrer`] : lire le sol sous la photo ([`PhotoSeule::conclure`]) ou vérifier une portion de séquence ;
//! 2. portion : photos voisines ([`choisir_photos_de_portion`], rayon [`RAYON_VOISINES`], [`NOMBRE_VOISINES`] photos de
//!    la séquence), puis sol sous elles ([`verifier_portion`]) ;
//! 3. portion refusée : [`apres_premiere_portion`] dit s'il faut chercher d'autres portions ([`centres_autres_portions`],
//!    photos de la séquence dans [`RAYON_AUTRES`], au plus [`NOMBRE_RECHERCHE_AUTRES`]), vérifiées l'une après l'autre
//!    ([`apres_autre_portion`], puis [`sans_autre_portion`] quand il n'en reste plus).
//!
//! Le résultat d'une séquence vaut pour toute la séquence ; un résultat [`Resultat::provisoire`] est obtenu malgré un
//! service injoignable : à ne pas garder, la vérification est à refaire.

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::mediane::mediane;
use crate::repere::vers_local;
use crate::sol_vehicule::SourceSol;
use crate::somme::somme;

/// Précision déclarée (m) suffisante pour la hauteur de caméra par l'altitude.
pub const PRECISION_DECLAREE_MAX: f64 = 0.20;
/// Précision de position (horizontale, m) retenue pour une séquence vérifiée.
pub const PRECISION_VERIFIEE: f64 = 0.10;
/// Rayon (m) autour de la photo pour les photos voisines de la séquence.
pub const RAYON_VOISINES: f64 = 60.0;
/// Nombre de photos voisines demandées.
pub const NOMBRE_VOISINES: usize = 20;
/// Portion autour de la photo refusée : autres portions de la même séquence essayées (une seule vérifiée suffit, la
/// séquence est relevée avec le même matériel).
pub const NOMBRE_AUTRES_PORTIONS: usize = 2;
/// Rayon (m) de la recherche des autres portions.
pub const RAYON_AUTRES: f64 = 1000.0;
/// Photos de la séquence parmi lesquelles choisir les autres portions.
pub const NOMBRE_RECHERCHE_AUTRES: usize = 100;
/// Photos voisines (avec altitude et sol) au moins pour vérifier une portion.
pub const PHOTOS_MIN: usize = 8;
// Hauteur de caméra entre photos voisines : écart-type et dérive maximaux. Le sol LiDAR HD (±10 cm), les bordures, le
// dévers et la suspension du véhicule la font varier de plus de 10 cm sur des séquences RTK (Pouilly-en-Auxois,
// 2026-10-15 : 5 points sur 72 refusés à 10 cm, de 10,5 à 19,8 cm, ou dérive de 11 cm) ; un GPS non recalé varie de
// plusieurs décimètres.
/// Écart-type maximal (m).
pub const ECART_TYPE_MAX: f64 = 0.20;
/// Écart maximal (m) entre les deux moitiés de la portion vérifiée.
pub const DERIVE_MAX: f64 = 0.15;
/// Photos écartées au-delà de ce nombre d'écarts médians absolus (corrigés).
pub const ECARTS_ABERRANTS: f64 = 4.0;
/// Écart médian minimal (m) : photos très régulières.
const ECART_MEDIAN_MIN: f64 = 0.02;
/// Hauteur de caméra plausible (m).
const HAUTEUR_CAMERA_PLAUSIBLE: (f64, f64) = (0.5, 4.0);
/// Distance minimale (m) entre les centres de deux portions : pas de recouvrement.
const ECART_ENTRE_PORTIONS: f64 = 2.0 * RAYON_VOISINES;

/// Modèle de terrain publié sous la photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Terrain {
    /// Publié, avec la source qui a donné les altitudes.
    Connu(SourceSol),
    /// Ni LiDAR HD ni RGE ALTI sous la photo.
    Absent,
    /// Inconnu : un service n'a pas répondu.
    Inconnu,
}

/// Résultat d'une vérification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resultat {
    /// Précision de la position (m) si elle est vérifiée précise : celle déclarée par la photo, ou
    /// [`PRECISION_VERIFIEE`] pour une séquence vérifiée. `None` : position non vérifiée.
    pub precision: Option<f64>,
    pub terrain: Terrain,
    /// Explication, en français.
    pub motif: String,
    /// Photos retenues d'une séquence vérifiée (0 sinon).
    pub nombre_photos: usize,
    /// Écart-type de la hauteur de caméra (m), pour une séquence vérifiée.
    pub dispersion: Option<f64>,
    /// Hauteur de caméra calculée (altitude GPS moins sol, m) : médiane de la séquence vérifiée, ou celle de la photo de
    /// précision déclarée. `None` si inconnue.
    pub hauteur_camera: Option<f64>,
    /// Obtenu malgré un service injoignable : pas gardé pour la session, vérification à refaire.
    pub provisoire: bool,
}

impl Resultat {
    fn nouveau(precision: Option<f64>, terrain: Terrain, motif: String) -> Self {
        Self {
            precision,
            terrain,
            motif,
            nombre_photos: 0,
            dispersion: None,
            hauteur_camera: None,
            provisoire: false,
        }
    }

    /// Position vérifiée précise.
    pub fn precise(&self) -> bool {
        self.precision.is_some()
    }

    /// Hauteur de caméra utilisable dans une mesure : seulement si la position est vérifiée précise. Sinon, l'altitude GPS
    /// peut être fausse de plusieurs mètres, et la hauteur qu'on en tire avec elle.
    pub fn hauteur_camera_verifiee(&self) -> Option<f64> {
        self.hauteur_camera.filter(|_| self.precise())
    }

    /// Mode dégradé : il manque la position vérifiée précise ou le LiDAR HD sous la photo. Le RGE ALTI ne suffit pas
    /// (±0,30 m au lieu de ±0,08 m) : décision de l'auteur du 17/12/2026, alors que le code de `web-measures` l'accepte.
    /// À n'évaluer qu'une fois la vérification faite.
    pub fn degrade(&self) -> bool {
        !(self.precise() && self.terrain == Terrain::Connu(SourceSol::LidarHd))
    }

    /// Le même résultat, à refaire plus tard.
    pub fn en_provisoire(mut self) -> Self {
        self.provisoire = true;
        self
    }

    /// Source du sol (« LiDAR HD » si le résultat ne la dit pas).
    fn nom_du_terrain(&self) -> &'static str {
        match self.terrain {
            Terrain::Connu(source) => source.nom(),
            _ => SourceSol::LidarHd.nom(),
        }
    }
}

/// Sol lu sous des points : altitudes (`None` hors couverture) et source qui les a données (`None` si aucune altitude).
#[derive(Clone, Debug, PartialEq)]
pub struct SolLu {
    pub altitudes: Vec<Option<f64>>,
    pub source: Option<SourceSol>,
}

/// Position de la photo absente ou illisible dans sa fiche.
pub fn position_inconnue() -> Resultat {
    Resultat::nouveau(
        None,
        Terrain::Inconnu,
        "position de la photo inconnue".to_string(),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Photo seule
// ---------------------------------------------------------------------------------------------------------------

/// Première lecture à faire pour une photo.
#[derive(Clone, Debug, PartialEq)]
pub enum Depart {
    /// Lire le sol sous la photo : [`PhotoSeule::conclure`].
    PhotoSeule(PhotoSeule),
    /// Lire les photos voisines de la séquence : [`choisir_photos_de_portion`].
    PortionDeSequence,
}

/// Décision d'après la fiche de la photo : `precision_declaree` (EXIF, m), `differentielle` (correction différentielle
/// déclarée), `a_une_sequence` (séquence connue), `altitude_camera` (altitude NGF de la caméra, m, pour la hauteur de
/// caméra d'une photo à la précision déclarée).
pub fn demarrer(
    precision_declaree: Option<f64>,
    differentielle: bool,
    a_une_sequence: bool,
    altitude_camera: Option<f64>,
) -> Depart {
    match precision_declaree {
        Some(p) if p <= PRECISION_DECLAREE_MAX => Depart::PhotoSeule(PhotoSeule {
            motif: "précision déclarée dans les métadonnées de la photo".to_string(),
            precision: Some(p),
            altitude_camera,
            provisoire: false,
        }),
        _ if differentielle && a_une_sequence => Depart::PortionDeSequence,
        _ => Depart::PhotoSeule(PhotoSeule::sans_precision(
            "pas de correction différentielle déclarée".to_string(),
            false,
        )),
    }
}

/// Le LiDAR HD est-il publié sous la photo ? Ce qu'il faut pour conclure quand on a lu le sol sous elle seule.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoSeule {
    motif: String,
    /// Précision déclarée suffisante, ou `None`.
    precision: Option<f64>,
    altitude_camera: Option<f64>,
    provisoire: bool,
}

impl PhotoSeule {
    fn sans_precision(motif: String, provisoire: bool) -> Self {
        Self {
            motif,
            precision: None,
            altitude_camera: None,
            provisoire,
        }
    }

    /// Résultat d'après le sol lu sous la photo (un point) ou l'erreur du service (texte).
    pub fn conclure(self, sol: Result<SolLu, String>) -> Resultat {
        let (terrain, hauteur_camera) = match &sol {
            Err(_) => (Terrain::Inconnu, None),
            Ok(lu) => match lu.altitudes.first().copied().flatten() {
                None => (Terrain::Absent, None),
                Some(altitude_sol) => (
                    Terrain::Connu(lu.source.unwrap_or(SourceSol::LidarHd)),
                    self.hauteur_plausible(altitude_sol),
                ),
            },
        };
        Resultat {
            hauteur_camera,
            provisoire: self.provisoire || sol.is_err(),
            ..Resultat::nouveau(self.precision, terrain, self.motif)
        }
    }

    /// Hauteur de la caméra au-dessus du sol (m) d'une photo de précision déclarée, si elle est plausible.
    fn hauteur_plausible(&self, altitude_sol: f64) -> Option<f64> {
        let altitude_camera = self.altitude_camera?;
        self.precision?;
        let hauteur = altitude_camera - altitude_sol;
        (HAUTEUR_CAMERA_PLAUSIBLE.0..=HAUTEUR_CAMERA_PLAUSIBLE.1)
            .contains(&hauteur)
            .then_some(hauteur)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Portion de séquence
// ---------------------------------------------------------------------------------------------------------------

/// Photo trouvée près d'un point, d'après sa fiche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotoVoisine {
    pub position: LonLat,
    /// Altitude GPS convertie en NGF (m), `None` si inconnue.
    pub altitude_ngf: Option<f64>,
    /// De la même séquence que la photo vérifiée.
    pub meme_sequence: bool,
}

/// Photo d'une portion de séquence avec son altitude NGF.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotoAvecAltitude {
    pub position: LonLat,
    pub altitude_ngf: f64,
}

/// Une photo de la portion avec la hauteur de caméra qu'elle donne (altitude GPS moins sol).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotoAvecHauteur {
    pub position: LonLat,
    pub hauteur: f64,
}

/// Ce que donne la vérification d'une portion de séquence.
#[derive(Clone, Debug, PartialEq)]
pub enum IssuePortion {
    /// Photos voisines illisibles ou service injoignable (l'erreur).
    PhotosIndisponibles(String),
    /// Trop peu de photos voisines de la séquence avec une altitude GPS (leur nombre).
    TropPeuDePhotos(usize),
    /// Service d'altimétrie injoignable (l'erreur).
    SolIndisponible(String),
    /// Portion vérifiée, précise ou non, ou sans modèle de terrain.
    Verifiee(Resultat),
}

/// Photos de la portion d'après les voisines lues (celles de la séquence, avec une altitude) ; si elles manquent ou sont
/// trop peu nombreuses, l'issue de la portion.
pub fn choisir_photos_de_portion(
    voisines: Result<&[PhotoVoisine], String>,
) -> Result<Vec<PhotoAvecAltitude>, IssuePortion> {
    let voisines = voisines.map_err(IssuePortion::PhotosIndisponibles)?;
    let photos: Vec<PhotoAvecAltitude> = voisines
        .iter()
        .filter(|v| v.meme_sequence)
        .filter_map(|v| {
            v.altitude_ngf.map(|altitude_ngf| PhotoAvecAltitude {
                position: v.position,
                altitude_ngf,
            })
        })
        .collect();
    if photos.len() < PHOTOS_MIN {
        return Err(IssuePortion::TropPeuDePhotos(photos.len()));
    }
    Ok(photos)
}

/// Vérifie la portion d'après le sol lu sous ses photos (dans leur ordre) ou l'erreur du service.
pub fn verifier_portion(photos: &[PhotoAvecAltitude], sol: Result<SolLu, String>) -> IssuePortion {
    let sol = match sol {
        Ok(sol) => sol,
        Err(erreur) => return IssuePortion::SolIndisponible(erreur),
    };
    let points: Vec<PhotoAvecHauteur> = photos
        .iter()
        .zip(&sol.altitudes)
        .filter_map(|(photo, sol)| {
            sol.map(|altitude_sol| PhotoAvecHauteur {
                position: photo.position,
                hauteur: photo.altitude_ngf - altitude_sol,
            })
        })
        .collect();
    if points.len() < PHOTOS_MIN {
        return IssuePortion::Verifiee(Resultat::nouveau(
            None,
            Terrain::Absent,
            "pas de modèle de terrain (LiDAR HD, RGE ALTI) pour vérifier la position".to_string(),
        ));
    }
    IssuePortion::Verifiee(verifier_hauteurs(
        &points,
        sol.source.unwrap_or(SourceSol::LidarHd),
    ))
}

fn mediane_ou_nan(valeurs: impl IntoIterator<Item = f64>) -> f64 {
    mediane(valeurs).unwrap_or(f64::NAN)
}

/// Vérification d'une séquence d'après la hauteur de caméra (altitude GPS NGF moins sol) de photos voisines. `source` :
/// le modèle de terrain qui a donné les sols.
///
/// Robuste : les photos dont la hauteur s'écarte de plus de [`ECARTS_ABERRANTS`] écarts (écart médian absolu) sont
/// écartées (pont, défaut du LiDAR, arrêt sous un arbre) ; la dispersion des autres doit rester sous
/// [`ECART_TYPE_MAX`]. La hauteur doit aussi être la même sur les deux moitiés de la portion vérifiée (à
/// [`DERIVE_MAX`] près) : un GPS non recalé peut être lisse sur quelques photos, mais il dérive.
pub fn verifier_hauteurs(photos: &[PhotoAvecHauteur], source: SourceSol) -> Resultat {
    let mediane_hauteurs = mediane_ou_nan(photos.iter().map(|p| p.hauteur));
    let ecart_median =
        1.4826 * mediane_ou_nan(photos.iter().map(|p| (p.hauteur - mediane_hauteurs).abs()));
    let gardees: Vec<&PhotoAvecHauteur> = photos
        .iter()
        .filter(|p| {
            (p.hauteur - mediane_hauteurs).abs()
                <= ECARTS_ABERRANTS * ecart_median.max(ECART_MEDIAN_MIN)
        })
        .collect();
    let terrain = Terrain::Connu(source);
    if gardees.len() < PHOTOS_MIN {
        let motif = format!(
            "écart RTK − sol trop dispersé ({} photos sur {})",
            gardees.len(),
            photos.len()
        );
        return Resultat::nouveau(None, terrain, motif);
    }
    let n = gardees.len() as f64;
    let moyenne = somme(gardees.iter().map(|p| p.hauteur)) / n;
    let dispersion = (somme(gardees.iter().map(|p| (p.hauteur - moyenne).powi(2))) / n).sqrt();
    let hauteur = mediane_ou_nan(gardees.iter().map(|p| p.hauteur));
    let derive = derive_entre_moities(&gardees);
    let stable = dispersion <= ECART_TYPE_MAX && derive <= DERIVE_MAX;
    let precise =
        stable && (HAUTEUR_CAMERA_PLAUSIBLE.0..=HAUTEUR_CAMERA_PLAUSIBLE.1).contains(&hauteur);
    let ecartees = photos.len() - gardees.len();
    let motif = if precise {
        let pluriel = if ecartees > 1 { "s" } else { "" };
        let note = if ecartees > 0 {
            format!(" ({ecartees} écartée{pluriel})")
        } else {
            String::new()
        };
        format!(
            "position vérifiée : écart RTK − sol constant à {:.0} cm près sur {} photos{note}",
            dispersion * 100.0,
            gardees.len()
        )
    } else if stable {
        format!(
            "position non vérifiée : hauteur de caméra invraisemblable ({} m), altitude GPS sans doute fausse",
            format!("{hauteur:.1}").replace('.', ",").replace('-', "−")
        )
    } else if derive > DERIVE_MAX && dispersion <= ECART_TYPE_MAX {
        format!(
            "position non vérifiée : écart RTK − sol qui dérive de {:.0} cm le long de la séquence",
            derive * 100.0
        )
    } else {
        format!(
            "position non vérifiée : écart RTK − sol variable de {:.0} cm sur {} photos",
            dispersion * 100.0,
            gardees.len()
        )
    };
    Resultat {
        nombre_photos: gardees.len(),
        dispersion: Some(dispersion),
        hauteur_camera: Some(hauteur),
        ..Resultat::nouveau(precise.then_some(PRECISION_VERIFIEE), terrain, motif)
    }
}

/// Écart (m) entre les médianes de la hauteur sur les deux moitiés de la trajectoire (axe principal des positions).
fn derive_entre_moities(photos: &[&PhotoAvecHauteur]) -> f64 {
    let origine = photos[0].position;
    let xy: Vec<(f64, f64)> = photos
        .iter()
        .map(|p| {
            let local = vers_local(p.position, origine);
            (local.est, local.nord)
        })
        .collect();
    let n = xy.len() as f64;
    let mx = somme(xy.iter().map(|p| p.0)) / n;
    let my = somme(xy.iter().map(|p| p.1)) / n;
    let sxx = somme(xy.iter().map(|p| (p.0 - mx).powi(2)));
    let syy = somme(xy.iter().map(|p| (p.1 - my).powi(2)));
    let sxy = somme(xy.iter().map(|p| (p.0 - mx) * (p.1 - my)));
    let a = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let mut ordre: Vec<usize> = (0..photos.len()).collect();
    let abscisse = |i: usize| xy[i].0 * a.cos() + xy[i].1 * a.sin();
    ordre.sort_by(|&i, &j| abscisse(i).total_cmp(&abscisse(j)));
    let moitie = ordre.len() / 2;
    let hauteurs = |indices: &[usize]| mediane_ou_nan(indices.iter().map(|&i| photos[i].hauteur));
    (hauteurs(&ordre[..moitie]) - hauteurs(&ordre[moitie..])).abs()
}

// ---------------------------------------------------------------------------------------------------------------
// Suite d'une séquence
// ---------------------------------------------------------------------------------------------------------------

/// Ce qu'il reste à faire après la portion autour de la photo.
#[derive(Clone, Debug, PartialEq)]
pub enum SuiteSequence {
    /// Résultat final.
    Termine(Resultat),
    /// Lire le sol sous la photo seule : [`PhotoSeule::conclure`].
    SolSousLaPhoto(PhotoSeule),
    /// Portion refusée (le résultat à garder si aucune autre n'est vérifiée) : chercher d'autres portions avec
    /// [`centres_autres_portions`].
    AutresPortions(Resultat),
}

/// Suite d'après l'issue de la portion autour de la photo.
pub fn apres_premiere_portion(issue: IssuePortion) -> SuiteSequence {
    match issue {
        IssuePortion::PhotosIndisponibles(erreur) => SuiteSequence::SolSousLaPhoto(
            PhotoSeule::sans_precision(format!("photos voisines indisponibles ({erreur})"), true),
        ),
        IssuePortion::TropPeuDePhotos(nombre) => {
            SuiteSequence::SolSousLaPhoto(PhotoSeule::sans_precision(
                format!("altitude GPS inexploitable ({nombre} photos voisines)"),
                false,
            ))
        }
        IssuePortion::SolIndisponible(erreur) => SuiteSequence::Termine(
            Resultat::nouveau(
                None,
                Terrain::Inconnu,
                format!("service d'altimétrie IGN indisponible ({erreur})"),
            )
            .en_provisoire(),
        ),
        // Vérifiée, ou pas de modèle de terrain ici : rien à chercher ailleurs
        IssuePortion::Verifiee(r) if r.precise() || !matches!(r.terrain, Terrain::Connu(_)) => {
            SuiteSequence::Termine(r)
        }
        IssuePortion::Verifiee(r) => SuiteSequence::AutresPortions(r),
    }
}

/// Distance (m) entre deux points proches.
fn metres(a: LonLat, b: LonLat) -> f64 {
    let local = vers_local(b, a);
    local.est.hypot(local.nord)
}

/// Centres des autres portions à essayer : jusqu'à [`NOMBRE_AUTRES_PORTIONS`] photos de la séquence parmi les `voisines`
/// lues (à moins de [`RAYON_AUTRES`] de `photo`), les plus éloignées d'abord, assez loin les unes des autres pour que
/// les portions ne se recouvrent pas. Elles sont essayées l'une après l'autre (le service d'altimétrie limite les
/// rafales).
pub fn centres_autres_portions(photo: LonLat, voisines: &[PhotoVoisine]) -> Vec<LonLat> {
    let mut candidats: Vec<LonLat> = voisines
        .iter()
        .filter(|v| v.meme_sequence)
        .map(|v| v.position)
        .collect();
    candidats.sort_by(|&a, &b| metres(b, photo).total_cmp(&metres(a, photo)));
    let mut centres = Vec::new();
    let mut pris = vec![photo];
    for p in candidats {
        if centres.len() < NOMBRE_AUTRES_PORTIONS
            && pris.iter().all(|&q| metres(p, q) >= ECART_ENTRE_PORTIONS)
        {
            centres.push(p);
            pris.push(p);
        }
    }
    centres
}

/// Résultat final d'une autre portion (centre `centre`), ou `None` s'il faut essayer la suivante. `refusee` : la
/// portion autour de la photo, `photo` : sa position. Une autre portion vérifiée précise vaut pour toute la séquence ;
/// un service injoignable rend la portion refusée, à refaire.
pub fn apres_autre_portion(
    issue: IssuePortion,
    refusee: &Resultat,
    centre: LonLat,
    photo: LonLat,
) -> Option<Resultat> {
    match issue {
        IssuePortion::PhotosIndisponibles(_) | IssuePortion::SolIndisponible(_) => {
            Some(refusee.clone().en_provisoire())
        }
        IssuePortion::Verifiee(mut r) if r.precise() => {
            let distance = ((metres(centre, photo) / 10.0).round_ties_even()) * 10.0;
            r.motif = format!(
                "{}, à {:.0} m de la photo (même séquence)",
                r.motif, distance
            );
            Some(r)
        }
        _ => None,
    }
}

/// Résultat quand il n'y a plus d'autre portion à essayer : `essayees` portions n'ont pas été vérifiées (zéro : il n'y
/// en avait aucune à essayer, la portion refusée est gardée telle quelle).
pub fn sans_autre_portion(mut refusee: Resultat, essayees: usize) -> Resultat {
    if essayees > 0 {
        let pluriel = if essayees > 1 { "s" } else { "" };
        refusee.motif = format!(
            "{} ; {essayees} autre{pluriel} portion{pluriel} de la séquence non vérifiée{pluriel}",
            refusee.motif
        );
    }
    refusee
}

// ---------------------------------------------------------------------------------------------------------------
// Textes
// ---------------------------------------------------------------------------------------------------------------

/// Précision en mètres, à deux décimales et à la virgule : « 0,10 ».
fn metres_en_texte(precision: f64) -> String {
    format!("{precision:.2}").replace('.', ",")
}

/// Précision GPS calculée, à côté de celle annoncée par la photo : résultat de la vérification (hauteur de caméra
/// constante au-dessus du sol LiDAR HD ou RGE ALTI), ou pourquoi elle manque. `None` : vérification pas encore faite.
pub fn texte_calcule(resultat: Option<&Resultat>) -> String {
    let Some(r) = resultat else {
        return "en cours".to_string();
    };
    if let Some(precision) = r.precision {
        let precision = format!("±{} m", metres_en_texte(precision));
        return if r.nombre_photos > 0 {
            format!(
                "{precision} (écart RTK − sol constant à {:.0} cm, {})",
                r.dispersion.unwrap_or(0.0) * 100.0,
                r.nom_du_terrain()
            )
        } else {
            format!("{precision} (précision déclarée dans la photo)")
        };
    }
    match r.terrain {
        Terrain::Absent => "impossible (pas de LiDAR HD ni de RGE ALTI)".to_string(),
        Terrain::Inconnu => {
            "impossible pour l'instant (service d'altimétrie indisponible)".to_string()
        }
        Terrain::Connu(_) => {
            let motif = r
                .motif
                .strip_prefix("position non vérifiée : ")
                .unwrap_or(&r.motif);
            format!("non vérifiée ({motif})")
        }
    }
}

/// Ligne d'état du panneau : précision de la position, présence du LiDAR HD et, si `inclinaison` n'est pas vide, état de
/// l'inclinaison de la photo (`inclinaison_manquante` : elle n'est pas calée). `precision_annoncee` : celle annoncée par
/// la photo (m), pour une position non vérifiée. `None` : vérification pas encore faite.
pub fn texte_etat(
    resultat: Option<&Resultat>,
    precision_annoncee: Option<f64>,
    inclinaison: &str,
    inclinaison_manquante: bool,
) -> String {
    let Some(r) = resultat else {
        let texte = "Position GPS et LiDAR HD : vérification en cours";
        return if inclinaison_manquante {
            format!("⚠ {texte} · {inclinaison}")
        } else if !inclinaison.is_empty() {
            format!("{texte} · {inclinaison}")
        } else {
            texte.to_string()
        };
    };
    let position = if let Some(precision) = r.precision {
        format!("Position GPS vérifiée (±{} m)", metres_en_texte(precision))
    } else if let Some(annoncee) = precision_annoncee {
        format!(
            "Position GPS non vérifiée (±{} m annoncés)",
            format_g(annoncee).replace('.', ",")
        )
    } else {
        "Position GPS non vérifiée".to_string()
    };
    let terrain = match r.terrain {
        Terrain::Connu(_) => r.nom_du_terrain(),
        Terrain::Absent => "pas de modèle de terrain",
        Terrain::Inconnu => "terrain non vérifié",
    };
    let morceaux = [position.as_str(), terrain, inclinaison];
    let texte = morceaux
        .iter()
        .filter(|t| !t.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ");
    if r.degrade() {
        format!("⚠ {texte} : mode de mesure dégradé")
    } else if inclinaison_manquante {
        // Le Python ajoute « calez-la sur deux objets verticaux » : calage à la main retiré le 10/12/2026
        format!("⚠ {texte}")
    } else {
        texte
    }
}

/// Nombre écrit comme `format(x, "g")` de Python : six chiffres significatifs, sans zéros inutiles.
fn format_g(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "nan"
        } else if x > 0.0 {
            "inf"
        } else {
            "-inf"
        }
        .to_string();
    }
    let scientifique = format!("{x:.5e}");
    let (mantisse, exposant) = scientifique.split_once('e').unwrap_or((&scientifique, "0"));
    let exposant: i32 = exposant.parse().unwrap_or(0);
    if (-4..6).contains(&exposant) {
        sans_zeros_inutiles(format!("{:.*}", (5 - exposant) as usize, x))
    } else {
        let signe = if exposant < 0 { '-' } else { '+' };
        format!(
            "{}e{signe}{:02}",
            sans_zeros_inutiles(mantisse.to_string()),
            exposant.abs()
        )
    }
}

fn sans_zeros_inutiles(texte: String) -> String {
    if texte.contains('.') {
        texte
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    } else {
        texte
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::decaler;

    const ORIGINE: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.322,
    };

    /// Photos tous les 5 m vers l'est, hauteur de caméra `hauteur(i)`.
    fn trajectoire(n: usize, hauteur: impl Fn(usize) -> f64) -> Vec<PhotoAvecHauteur> {
        (0..n)
            .map(|i| PhotoAvecHauteur {
                position: decaler(ORIGINE, 90.0, 5.0 * i as f64),
                hauteur: hauteur(i),
            })
            .collect()
    }

    #[test]
    fn hauteur_constante_verifiee() {
        let photos = trajectoire(20, |i| 1.88 + 0.01 * (i % 3) as f64);
        let r = verifier_hauteurs(&photos, SourceSol::LidarHd);
        assert!(r.precise() && r.precision == Some(PRECISION_VERIFIEE));
        assert_eq!(r.nombre_photos, 20);
        assert!((r.hauteur_camera.unwrap() - 1.89).abs() < 0.011);
        assert_eq!(
            r.motif,
            "position vérifiée : écart RTK − sol constant à 1 cm près sur 20 photos"
        );
        assert!(!r.degrade());
    }

    #[test]
    fn photo_aberrante_ecartee() {
        let photos = trajectoire(20, |i| if i == 7 { 3.4 } else { 1.88 });
        let r = verifier_hauteurs(&photos, SourceSol::RgeAlti);
        assert!(r.precise());
        assert_eq!(r.hauteur_camera_verifiee(), r.hauteur_camera);
        assert_eq!(r.nombre_photos, 19);
        assert!(
            r.motif.ends_with("sur 19 photos (1 écartée)"),
            "{}",
            r.motif
        );
        assert!(
            r.degrade(),
            "le RGE ALTI ne suffit pas pour une mesure pleinement fiable"
        );
    }

    #[test]
    fn derive_lente_refusee() {
        // Le GPS dérive de 2 cm par photo (38 cm sur la portion) : lisse, mais pas constant
        let photos = trajectoire(20, |i| 1.5 + 0.02 * i as f64);
        let r = verifier_hauteurs(&photos, SourceSol::LidarHd);
        assert!(!r.precise());
        assert!(
            r.motif
                .starts_with("position non vérifiée : écart RTK − sol qui dérive de")
        );
    }

    #[test]
    fn trop_dispersee() {
        let photos = trajectoire(12, |i| 1.0 + 0.9 * (i % 2) as f64);
        let r = verifier_hauteurs(&photos, SourceSol::LidarHd);
        assert!(!r.precise());
        assert!(r.motif.contains("variable de"), "{}", r.motif);
        let peu = verifier_hauteurs(&trajectoire(5, |_| 1.9), SourceSol::LidarHd);
        assert_eq!(peu.motif, "écart RTK − sol trop dispersé (5 photos sur 5)");
    }

    #[test]
    fn hauteur_de_camera_invraisemblable() {
        for (hauteur, texte) in [(12.34, "(12,3 m)"), (-1.0, "(−1,0 m)")] {
            let r = verifier_hauteurs(&trajectoire(12, |_| hauteur), SourceSol::LidarHd);
            assert!(!r.precise());
            assert_eq!(r.hauteur_camera_verifiee(), None);
            assert!(r.motif.contains("invraisemblable"), "{}", r.motif);
            assert!(r.motif.contains(texte), "{}", r.motif);
        }
    }

    #[test]
    fn photo_seule_a_precision_declaree() {
        let Depart::PhotoSeule(a_lire) = demarrer(Some(0.05), false, false, Some(392.5)) else {
            panic!("la précision déclarée suffit");
        };
        let sol = SolLu {
            altitudes: vec![Some(390.5)],
            source: Some(SourceSol::LidarHd),
        };
        let r = a_lire.clone().conclure(Ok(sol));
        assert_eq!(r.precision, Some(0.05));
        assert_eq!(r.terrain, Terrain::Connu(SourceSol::LidarHd));
        assert_eq!(r.hauteur_camera, Some(2.0));
        assert_eq!(
            texte_calcule(Some(&r)),
            "±0,05 m (précision déclarée dans la photo)"
        );
        // Hauteur hors de la plage plausible : écartée
        let trop_haut = SolLu {
            altitudes: vec![Some(380.0)],
            source: Some(SourceSol::LidarHd),
        };
        assert_eq!(a_lire.clone().conclure(Ok(trop_haut)).hauteur_camera, None);
        // Service en panne : précision gardée, terrain inconnu, résultat provisoire
        let r = a_lire.conclure(Err("délai dépassé".into()));
        assert!(r.precise() && r.provisoire && r.terrain == Terrain::Inconnu);
    }

    #[test]
    fn departs() {
        assert_eq!(
            demarrer(Some(2.0), true, true, None),
            Depart::PortionDeSequence
        );
        assert_eq!(demarrer(None, true, true, None), Depart::PortionDeSequence);
        for (differentielle, sequence) in [(false, true), (true, false)] {
            let Depart::PhotoSeule(a_lire) = demarrer(Some(2.0), differentielle, sequence, None)
            else {
                panic!("pas de vérification de séquence");
            };
            let sol = SolLu {
                altitudes: vec![None],
                source: None,
            };
            let r = a_lire.conclure(Ok(sol));
            assert_eq!(r.motif, "pas de correction différentielle déclarée");
            assert_eq!(r.terrain, Terrain::Absent);
            assert_eq!(
                texte_calcule(Some(&r)),
                "impossible (pas de LiDAR HD ni de RGE ALTI)"
            );
        }
    }

    fn voisines_alignees(n: usize, ecart: f64) -> Vec<PhotoVoisine> {
        (0..n)
            .map(|i| PhotoVoisine {
                position: decaler(ORIGINE, 90.0, ecart * i as f64),
                altitude_ngf: Some(400.0),
                meme_sequence: i % 7 != 6,
            })
            .collect()
    }

    #[test]
    fn photos_de_portion() {
        let voisines = voisines_alignees(20, 5.0);
        let photos = choisir_photos_de_portion(Ok(&voisines)).unwrap();
        assert_eq!(photos.len(), 18);
        // Sept photos de la séquence (la sixième est d'une autre) : trop peu
        assert_eq!(
            choisir_photos_de_portion(Ok(&voisines[..8])),
            Err(IssuePortion::TropPeuDePhotos(7))
        );
        assert_eq!(
            choisir_photos_de_portion(Err("HTTP 500".into())),
            Err(IssuePortion::PhotosIndisponibles("HTTP 500".into()))
        );
    }

    #[test]
    fn centres_les_plus_eloignes_et_separes() {
        let voisines = voisines_alignees(120, 5.0);
        let centres = centres_autres_portions(ORIGINE, &voisines);
        assert_eq!(centres.len(), NOMBRE_AUTRES_PORTIONS);
        // La plus éloignée d'abord (à 595 m, ou 590 m si c'est une photo d'une autre séquence), puis une autre
        // à au moins 120 m de la première
        assert!((metres(ORIGINE, centres[0]) - 595.0).abs() < 6.0);
        assert!(metres(centres[0], centres[1]) >= ECART_ENTRE_PORTIONS);
        assert!(centres_autres_portions(ORIGINE, &[]).is_empty());
    }

    #[test]
    fn suite_d_une_portion_refusee() {
        let refusee = Resultat::nouveau(
            None,
            Terrain::Connu(SourceSol::LidarHd),
            "position non vérifiée : écart RTK − sol variable de 31 cm sur 18 photos".into(),
        );
        let SuiteSequence::AutresPortions(gardee) =
            apres_premiere_portion(IssuePortion::Verifiee(refusee.clone()))
        else {
            panic!("la portion refusée appelle d'autres portions");
        };
        assert_eq!(gardee, refusee);
        let deux = sans_autre_portion(refusee.clone(), 2);
        assert!(
            deux.motif
                .ends_with("; 2 autres portions de la séquence non vérifiées")
        );
        let une = sans_autre_portion(refusee.clone(), 1);
        assert!(
            une.motif
                .ends_with("; 1 autre portion de la séquence non vérifiée")
        );
        assert_eq!(sans_autre_portion(refusee.clone(), 0), refusee);
        // Une autre portion vérifiée précise l'emporte, avec sa distance arrondie à la dizaine
        let verifiee = verifier_hauteurs(&trajectoire(20, |_| 1.9), SourceSol::LidarHd);
        let centre = decaler(ORIGINE, 90.0, 347.0);
        let r = apres_autre_portion(IssuePortion::Verifiee(verifiee), &refusee, centre, ORIGINE)
            .unwrap();
        assert!(
            r.motif.ends_with(", à 350 m de la photo (même séquence)"),
            "{}",
            r.motif
        );
        // Une portion refusée de plus : on passe à la suivante
        assert_eq!(
            apres_autre_portion(IssuePortion::TropPeuDePhotos(3), &refusee, centre, ORIGINE),
            None
        );
        // Service injoignable : la portion refusée, à refaire
        let panne = apres_autre_portion(
            IssuePortion::SolIndisponible("HTTP 429".into()),
            &refusee,
            centre,
            ORIGINE,
        )
        .unwrap();
        assert!(panne.provisoire && panne.motif == refusee.motif);
    }

    #[test]
    fn premiere_portion_en_panne() {
        let SuiteSequence::Termine(r) =
            apres_premiere_portion(IssuePortion::SolIndisponible("HTTP 429".into()))
        else {
            panic!("rien à chercher ailleurs");
        };
        assert!(r.provisoire && r.terrain == Terrain::Inconnu);
        assert_eq!(
            texte_calcule(Some(&r)),
            "impossible pour l'instant (service d'altimétrie indisponible)"
        );
        let SuiteSequence::SolSousLaPhoto(a_lire) =
            apres_premiere_portion(IssuePortion::PhotosIndisponibles("délai dépassé".into()))
        else {
            panic!("le sol sous la photo seule");
        };
        let r = a_lire.conclure(Err("délai dépassé".into()));
        assert_eq!(r.motif, "photos voisines indisponibles (délai dépassé)");
    }

    #[test]
    fn textes() {
        assert_eq!(texte_calcule(None), "en cours");
        let non_verifiee = Resultat::nouveau(
            None,
            Terrain::Connu(SourceSol::LidarHd),
            "position non vérifiée : écart RTK − sol qui dérive de 22 cm le long de la séquence"
                .into(),
        );
        assert_eq!(
            texte_calcule(Some(&non_verifiee)),
            "non vérifiée (écart RTK − sol qui dérive de 22 cm le long de la séquence)"
        );
        assert_eq!(
            texte_etat(None, None, "", false),
            "Position GPS et LiDAR HD : vérification en cours"
        );
        assert_eq!(
            texte_etat(Some(&non_verifiee), Some(2.0), "inclinaison 1,2°", false),
            "⚠ Position GPS non vérifiée (±2 m annoncés) · LiDAR HD · inclinaison 1,2° : mode de mesure dégradé"
        );
        let verifiee = verifier_hauteurs(&trajectoire(20, |_| 1.9), SourceSol::LidarHd);
        assert_eq!(
            texte_etat(Some(&verifiee), None, "inclinaison 1,2°", false),
            "Position GPS vérifiée (±0,10 m) · LiDAR HD · inclinaison 1,2°"
        );
        assert_eq!(
            texte_etat(Some(&verifiee), None, "inclinaison non calée", true),
            "⚠ Position GPS vérifiée (±0,10 m) · LiDAR HD · inclinaison non calée"
        );
        assert_eq!(
            texte_calcule(Some(&verifiee)),
            "±0,10 m (écart RTK − sol constant à 0 cm, LiDAR HD)"
        );
    }

    #[test]
    fn format_comme_python() {
        for (x, attendu) in [
            (2.0, "2"),
            (0.5, "0.5"),
            (1.25, "1.25"),
            (123456.0, "123456"),
            (1234567.0, "1.23457e+06"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (0.1 + 0.2, "0.3"),
            (0.0, "0"),
        ] {
            assert_eq!(format_g(x), attendu, "{x}");
        }
    }
}
