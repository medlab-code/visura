// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture du nuage de points LiDAR HD de l'IGN : dalles COPC (Géoplateforme), lues partiellement par
//! plages HTTP. Porté du lecteur du site (`web-measures/src/nuage.js` et `worker-nuage.js`) : en-tête
//! LAS 1.4, VLR copc et laszip, pages de la hiérarchie, morceaux LAZ décompressés par la crate
//! `laz` (portage Rust de LASzip, sans code C).
//!
//! Piège : le décompresseur `laz` est écrit pour un fichier LAZ entier, dont l'en-tête réserve 8 octets
//! à l'offset de la table des chunks. Un morceau COPC nu n'a ni en-tête ni table : on le précède de 16
//! octets nuls et on l'enveloppe d'un lecteur qui refuse les sauts depuis la fin, pour que la table soit
//! déclarée manquante sans bouger le curseur, et que la lecture démarre sur le morceau.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use geo::geodesie::LonLat;
use serde::Deserialize;

use crate::reponse;
use crate::{ClientWeb, URL_WFS, attente_apres_429, cache};

/// En-tête LAS 1.4 (375 octets) + en-tête du premier VLR (54) + info COPC (160).
const TAILLE_EN_TETE: u64 = 589;
/// Fin du dernier champ lu dans l'en-tête COPC (`racine.taille`, offset 477 + 8).
const TAILLE_COPC_MIN: usize = 485;
/// Nombre de VLRs annoncé dans l'en-tête LAS 1.4.
const NB_VLRS: usize = 100;
/// Début des données de points (champ de l'en-tête) : les VLRs se lisent avant lui.
const DEBUT_DONNEES: usize = 96;
/// En-tête fixe d'un VLR, puis : identifiant (2), numéro (18), longueur des données (20).
const EN_TETE_VLR: usize = 54;
/// Une entrée de la hiérarchie : profondeur, x, y, z (i32), offset (u64), taille et points (i32).
const TAILLE_ENTREE: usize = 32;
/// Profondeur maximale et nombre maximal de pages lues dans une hiérarchie COPC.
const PROFONDEUR_MAX: i32 = 30;
const PAGES_MAX: usize = 512;
/// Quota du service : une requête par seconde au plus (en-tête x-ratelimit-limit-second).
const ECART_REQUETES: Duration = Duration::from_millis(1100);
const NB_TENTATIVES_429: usize = 6;
/// Tailles au-delà desquelles une dalle est tenue pour abîmée : plage lue, puis nœud décompressé. Un nœud LiDAR HD
/// pèse au plus quelques Mo.
const PLAGE_MAX_OCTETS: u64 = 64 * 1024 * 1024;
const NOEUD_MAX_OCTETS: usize = 512 * 1024 * 1024;
/// Les dalles publiées ne changent plus (une nouvelle publication porte une nouvelle adresse) :
/// les plages lues n'expirent jamais du cache disque.
const AGE_ILLIMITE: Duration = Duration::MAX;

/// Point du nuage, en tableau plat de pas 6 : x, y (Lambert 93), z (IGN69), intensité du retour,
/// classe LAS, nombre de retours du pulse. Format du site (`PT_STRIDE`).
pub type PointNuage = [f64; 6];

/// Suit la lecture : appelé après chaque plage venue du réseau, avec les requêtes faites pour elle
/// (les « 429 » comptent) et ses octets. Les plages de cache n'appellent pas.
pub type Suivi<'a> = &'a (dyn Fn(usize, usize) + Sync);

/// Bande tournée du travers : centre, vecteur unitaire vers la droite, demi-longueur en travers et
/// demi-largeur le long de la route (m). Un nœud qui la touche vaut d'être lu, les autres non.
#[derive(Clone, Copy, Debug)]
pub struct Bande {
    pub centre: [f64; 2],
    pub vers: [f64; 2],
    pub demi_travers: f64,
    pub demi_le_long: f64,
}

impl Bande {
    /// Vrai si le carré (x0, y0, côté) touche la bande : séparation selon les axes de la bande, les
    /// demi-côtés du carré comptant pour leur projection (ceux du carré sont ceux de la boîte).
    pub fn touche(&self, x0: f64, y0: f64, cote: f64) -> bool {
        let (ux, uy) = (self.vers[0], self.vers[1]);
        let (cx, cy) = (
            x0 + cote / 2.0 - self.centre[0],
            y0 + cote / 2.0 - self.centre[1],
        );
        let demi = cote / 2.0;
        let en_travers = cx * ux + cy * uy;
        let le_long = cy * ux - cx * uy;
        en_travers.abs() <= self.demi_travers + demi * (ux.abs() + uy.abs())
            && le_long.abs() <= self.demi_le_long + demi * (ux.abs() + uy.abs())
    }
}

/// Nœud non vide de la hiérarchie d'une dalle : morceau LAZ de points, touchant la zone demandée.
#[derive(Clone, Copy, Debug)]
pub struct Noeud {
    pub profondeur: i32,
    /// Coin sud-ouest et côté de son carré (m, Lambert 93).
    pub coin: [f64; 2],
    pub cote: f64,
    pub at: u64,
    pub taille: i64,
    pub points: i32,
}

/// Une dalle COPC ouverte : en-tête lu, hiérarchie à venir.
pub struct Dalle {
    pub url: String,
    format: u8,
    longueur_point: u16,
    echelle: [f64; 3],
    origine: [f64; 3],
    centre: [f64; 2],
    demi: f64,
    racine: (u64, u64),
    vlr_laszip: Vec<u8>,
}

/// Dalles du nuage autour de (lon, lat), à `demi` degrés : métadonnées IGN (WFS). La Géoplateforme
/// renvoie parfois, en passant, autre chose que du JSON (page de statistiques « # HELP jmx… ») ou une
/// erreur HTTP : jusqu'à 3 essais, 2 s d'écart.
pub fn dalles_autour(
    client: &ClientWeb,
    position: LonLat,
    demi: f64,
) -> Result<Vec<String>, String> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::4326",
        position.lat - demi,
        position.lon - demi,
        position.lat + demi,
        position.lon + demi
    );
    let url = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&OUTPUTFORMAT=application/json\
&TYPENAMES=IGNF_LIDAR-HD_METADONNEE:metadata&BBOX={bbox}"
    );
    let mut probleme = String::new();
    let mut attente = Duration::from_secs(2);
    for essai in 1..=3 {
        if essai > 1 {
            std::thread::sleep(attente);
            attente = Duration::from_secs(2);
        }
        let reponse = client
            .http()
            .get(&url)
            .send()
            .map_err(|erreur| format!("requête des dalles impossible : {erreur}"));
        let texte = match reponse {
            Ok(reponse) if reponse.status().is_success() => reponse::texte(reponse)
                .map_err(|erreur| format!("lecture des dalles impossible : {erreur}")),
            Ok(reponse) => {
                if reponse.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    attente = attente_apres_429(&reponse);
                }
                probleme = format!("HTTP {}", reponse.status());
                continue;
            }
            Err(erreur) => {
                probleme = erreur;
                continue;
            }
        };
        match texte {
            Ok(texte) => match parser_dalles(&texte) {
                Ok(dalles) => return Ok(dalles),
                Err(erreur) => probleme = erreur,
            },
            Err(erreur) => probleme = erreur,
        }
    }
    Err(format!(
        "nuage LiDAR : le service de l'IGN qui situe les dalles ne répond pas correctement ; \
         panne passagère en général, réessayer dans un moment ({probleme})"
    ))
}

#[derive(Deserialize)]
struct ReponseDalles {
    #[serde(default)]
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct Feature {
    properties: Properties,
}

#[derive(Deserialize)]
struct Properties {
    #[serde(default)]
    url_npl: Option<String>,
}

fn parser_dalles(json: &str) -> Result<Vec<String>, String> {
    let reponse: ReponseDalles = serde_json::from_str(json)
        .map_err(|erreur| format!("réponse des dalles illisible : {erreur}"))?;
    Ok(reponse
        .features
        .into_iter()
        .filter_map(|f| f.properties.url_npl)
        .collect())
}

impl Dalle {
    /// Échelles, position et taille utilisables : un en-tête abîmé donnerait des points sans coordonnées.
    fn reperable(&self) -> bool {
        let position = self.origine.iter().chain(&self.centre);
        let tailles = self.echelle.iter().chain([&self.demi]);
        position.copied().all(f64::is_finite) && tailles.copied().all(|t| t.is_finite() && t > 0.0)
    }
}

/// Ouvre une dalle : lit son en-tête et ses VLRs, vérifie le format COPC.
pub fn ouvrir(client: &ClientWeb, url: &str, suivi: Suivi) -> Result<Dalle, String> {
    let (entete, _) = plage(client, url, 0, TAILLE_EN_TETE, suivi)?;
    let debut_donnees = u64::from(u32_le(&entete, DEBUT_DONNEES));
    completer_entete(client, url, entete, suivi).inspect_err(|_| {
        retirer_du_cache(client, url, 0, TAILLE_EN_TETE);
        retirer_du_cache(client, url, 0, debut_donnees);
    })
}

/// Analyse l'en-tête, relu plus long si les VLRs l'exigent.
fn completer_entete(
    client: &ClientWeb,
    url: &str,
    mut entete: Vec<u8>,
    suivi: Suivi,
) -> Result<Dalle, String> {
    // Les VLRs tiennent jusqu'au début des données de points : relecture au besoin.
    let debut_donnees = u32_le(&entete, DEBUT_DONNEES) as usize;
    if debut_donnees > entete.len() {
        entete = plage(client, url, 0, debut_donnees as u64, suivi)?.0;
    }
    parser_entete(url, &entete)
}

/// Analyse l'en-tête LAS 1.4 et les VLRs d'une dalle COPC déjà lus.
fn parser_entete(url: &str, entete: &[u8]) -> Result<Dalle, String> {
    if entete.len() < TAILLE_EN_TETE as usize {
        return Err("nuage LiDAR : en-tête COPC incomplet".to_owned());
    }
    if &entete[0..4] != b"LASF" {
        return Err("nuage LiDAR : dalle illisible (signature LASF absente)".to_owned());
    }
    let debut_donnees = u32_le(entete, DEBUT_DONNEES) as usize;
    if debut_donnees < TAILLE_COPC_MIN || debut_donnees > entete.len() {
        return Err("nuage LiDAR : en-tête COPC incomplet".to_owned());
    }
    if &entete[377..381] != b"copc" {
        return Err("nuage LiDAR : dalle illisible (pas au format COPC)".to_owned());
    }
    let format = entete[104] & 0x3f;
    let longueur_point = u16_le(entete, 105);
    let min_longueur = if format >= 6 { 17 } else { 16 };
    if usize::from(longueur_point) < min_longueur {
        return Err("nuage LiDAR : format de point COPC invalide".to_owned());
    }
    let nb_vlrs = u32_le(entete, NB_VLRS) as usize;
    let mut vlr_laszip = Vec::new();
    let mut position = 375;
    for _ in 0..nb_vlrs {
        if position + EN_TETE_VLR > debut_donnees {
            break;
        }
        let identifiant = String::from_utf8_lossy(&entete[position + 2..position + 18])
            .trim_end_matches('\0')
            .to_owned();
        let numero = u16_le(entete, position + 18);
        let longueur = u16_le(entete, position + 20) as usize;
        let fin_vlr = position
            .checked_add(EN_TETE_VLR)
            .and_then(|d| d.checked_add(longueur))
            .filter(|&fin| fin <= debut_donnees)
            .ok_or_else(|| "nuage LiDAR : VLR COPC tronqué".to_owned())?;
        if identifiant == "laszip encoded" && numero == 22204 {
            vlr_laszip = entete[position + EN_TETE_VLR..fin_vlr].to_vec();
        }
        position = fin_vlr;
    }
    let dalle = Dalle {
        url: url.to_owned(),
        format,
        longueur_point,
        echelle: [
            f64_le(entete, 131),
            f64_le(entete, 139),
            f64_le(entete, 147),
        ],
        origine: [
            f64_le(entete, 155),
            f64_le(entete, 163),
            f64_le(entete, 171),
        ],
        centre: [f64_le(entete, 429), f64_le(entete, 437)],
        demi: f64_le(entete, 453),
        racine: (u64_le(entete, 469), u64_le(entete, 477)),
        vlr_laszip,
    };
    dalle
        .reperable()
        .then_some(dalle)
        .ok_or_else(|| "nuage LiDAR : échelle ou position de la dalle invalide".to_owned())
}

/// Nœuds non vides de la dalle qui touchent la boîte [xmin, ymin, xmax, ymax] (Lambert 93) et, s'il
/// est donné, la bande tournée.
pub fn noeuds_dans(
    client: &ClientWeb,
    dalle: &Dalle,
    boite: [f64; 4],
    bande: Option<Bande>,
    suivi: Suivi,
) -> Result<Vec<Noeud>, String> {
    let recherche = Recherche {
        boite,
        bande,
        suivi,
    };
    let mut noeuds = Vec::new();
    let mut lues = Vec::new();
    pages(client, dalle, &recherche, &mut noeuds, &mut lues).inspect_err(|_| {
        // La page fautive n'est pas connue : toutes celles lues seront retéléchargées.
        for &(at, taille) in &lues {
            retirer_du_cache(client, &dalle.url, at, taille);
        }
    })?;
    Ok(noeuds)
}

/// Ce qu'une recherche de nœuds couvre : la boîte et la bande tournée, et qui suit la lecture.
struct Recherche<'a> {
    boite: [f64; 4],
    bande: Option<Bande>,
    suivi: Suivi<'a>,
}

/// Lit les pages de hiérarchie depuis la racine : entrées de 32 octets, et pages filles qui touchent la zone.
fn pages(
    client: &ClientWeb,
    dalle: &Dalle,
    recherche: &Recherche,
    noeuds: &mut Vec<Noeud>,
    lues: &mut Vec<(u64, u64)>,
) -> Result<(), String> {
    let mut a_lire = vec![dalle.racine];
    // Une dalle abîmée peut faire renvoyer une page à elle-même.
    let mut vues = HashSet::from([dalle.racine.0]);
    while let Some((at, taille)) = a_lire.pop() {
        let (entrees, _) =
            plage(client, &dalle.url, at, taille, recherche.suivi).inspect_err(|_| {
                // Un téléchargement manqué n'accuse pas les pages déjà lues.
                if plage_valide(at, taille) {
                    lues.clear();
                }
            })?;
        lues.push((at, taille));
        for entree in entrees.as_chunks::<TAILLE_ENTREE>().0 {
            let (profondeur, x, y) = (i32_le(entree, 0), i32_le(entree, 4), i32_le(entree, 8));
            if !(0..=PROFONDEUR_MAX).contains(&profondeur) {
                continue;
            }
            let at = u64_le(entree, 16);
            let taille = i32_le(entree, 24);
            let points = i32_le(entree, 28);
            let cote = 2.0 * dalle.demi / 2f64.powi(profondeur);
            if !cote.is_finite() || cote <= 0.0 {
                continue;
            }
            let x0 = dalle.centre[0] - dalle.demi + f64::from(x) * cote;
            let y0 = dalle.centre[1] - dalle.demi + f64::from(y) * cote;
            let touche = x0 <= recherche.boite[2]
                && x0 + cote >= recherche.boite[0]
                && y0 <= recherche.boite[3]
                && y0 + cote >= recherche.boite[1]
                && recherche.bande.is_none_or(|b| b.touche(x0, y0, cote));
            if !touche {
                continue;
            }
            if points == -1 {
                let Ok(taille) = u64::try_from(taille) else {
                    continue;
                };
                if taille == 0 {
                    continue;
                }
                if vues.insert(at) {
                    if vues.len() > PAGES_MAX {
                        return Err("nuage LiDAR : hiérarchie COPC trop profonde".to_owned());
                    }
                    a_lire.push((at, taille));
                }
            } else if points > 0 {
                noeuds.push(Noeud {
                    profondeur,
                    coin: [x0, y0],
                    cote,
                    at,
                    taille: i64::from(taille),
                    points,
                });
            }
        }
    }
    Ok(())
}

/// Construit le VLR LASzip d'une dalle et vérifie qu'il correspond à la longueur d'un point.
fn construire_vlr_laz(dalle: &Dalle) -> Result<laz::LazVlr, String> {
    // Le vlr laszip peut manquer d'une dalle à l'autre : alors, items par défaut du format de point.
    let vlr = match laz::LazVlr::from_buffer(&dalle.vlr_laszip) {
        Ok(vlr) => vlr,
        Err(_) => laz::LazVlr::from_laz_items(
            laz::laszip::LazItemRecordBuilder::new()
                .add_item(if dalle.format >= 6 {
                    laz::laszip::LazItemType::Point14
                } else {
                    laz::laszip::LazItemType::Point10
                })
                .build(),
        ),
    };
    if vlr.items_size() != u64::from(dalle.longueur_point) {
        return Err("nuage LiDAR : format de point LAZ incohérent".to_owned());
    }
    Ok(vlr)
}

/// Points des classes demandées d'un nœud, décompressés et filtrés.
pub fn lire_points(
    client: &ClientWeb,
    dalle: &Dalle,
    noeud: &Noeud,
    classes: &[u8],
    suivi: Suivi,
) -> Result<Vec<PointNuage>, String> {
    if noeud.points <= 0 || noeud.taille <= 0 {
        return Ok(Vec::new());
    }
    let vlr = construire_vlr_laz(dalle)?;
    let taille = noeud.taille as u64;
    let (morceau, _) = plage(client, &dalle.url, noeud.at, taille, suivi)?;
    let decomprime = decompresser(dalle, noeud, vlr, morceau)
        .inspect_err(|_| retirer_du_cache(client, &dalle.url, noeud.at, taille))?;
    let ext = dalle.format >= 6;
    let pas = dalle.longueur_point as usize;
    let mut points = Vec::new();
    for point in decomprime.chunks_exact(pas) {
        // Classe et nombre de retours : formats 6 et plus (octet 16, bits 4-7 de l'octet 14) ou anciens.
        let (classe, retours) = if ext {
            (point[16], point[14] >> 4)
        } else {
            (point[15] & 31, (point[14] >> 3) & 7)
        };
        if !classes.contains(&classe) {
            continue;
        }
        points.push([
            i32_le(point, 0) as f64 * dalle.echelle[0] + dalle.origine[0],
            i32_le(point, 4) as f64 * dalle.echelle[1] + dalle.origine[1],
            i32_le(point, 8) as f64 * dalle.echelle[2] + dalle.origine[2],
            f64::from(u16_le(point, 12)),
            f64::from(classe),
            f64::from(retours),
        ]);
    }
    Ok(points)
}

/// Octets des points d'un nœud, décompressés par paquets pour ne pas allouer des centaines de Mo avant d'avoir lu un
/// flux valide.
fn decompresser(
    dalle: &Dalle,
    noeud: &Noeud,
    vlr: laz::LazVlr,
    morceau: Vec<u8>,
) -> Result<Vec<u8>, String> {
    const PAQUET_POINTS: usize = 65_536;
    let pas = usize::from(dalle.longueur_point);
    let taille_decomprimee = (noeud.points as usize)
        .checked_mul(pas)
        .filter(|&taille| taille <= NOEUD_MAX_OCTETS)
        .ok_or("nuage LiDAR : nœud COPC invalide")?;
    if taille_decomprimee == 0 {
        return Ok(Vec::new());
    }
    let source = CurseurSansFin {
        morceau,
        position: 0,
    };
    let mut decompresseur = laz::laszip::LasZipDecompressor::new(source, vlr)
        .map_err(|erreur| format!("nuage LiDAR : décompression impossible : {erreur}"))?;
    let mut restants = noeud.points as usize;
    let mut decomprime = Vec::with_capacity(taille_decomprimee.min(PAQUET_POINTS * pas));
    let mut paquet = vec![0u8; restants.min(PAQUET_POINTS) * pas];
    while restants > 0 {
        let nb = restants.min(PAQUET_POINTS);
        let tranche = &mut paquet[..nb * pas];
        decompresseur
            .decompress_many(tranche)
            .map_err(|erreur| format!("nuage LiDAR : décompression impossible : {erreur}"))?;
        decomprime.extend_from_slice(tranche);
        restants -= nb;
    }
    Ok(decomprime)
}

/// Préfixe nul virtuel attendu par `laszip` au début d'un chunk sans table.
const ENTETE_NUL: usize = 16;

/// Lecteur d'un tampon en mémoire qui refuse les sauts depuis la fin : le décompresseur `laz` y voit
/// un fichier sans table des chunks, sans jamais déplacer le curseur d'un vrai saut.
struct CurseurSansFin {
    morceau: Vec<u8>,
    position: usize,
}

impl Read for CurseurSansFin {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let mut ecrits = 0;
        if self.position < ENTETE_NUL && !out.is_empty() {
            let zeros = (ENTETE_NUL - self.position).min(out.len());
            out[..zeros].fill(0);
            self.position += zeros;
            ecrits += zeros;
        }
        if ecrits < out.len() && self.position >= ENTETE_NUL {
            let dans_morceau = self.position - ENTETE_NUL;
            if dans_morceau < self.morceau.len() {
                let reste = (self.morceau.len() - dans_morceau).min(out.len() - ecrits);
                out[ecrits..ecrits + reste]
                    .copy_from_slice(&self.morceau[dans_morceau..dans_morceau + reste]);
                self.position += reste;
                ecrits += reste;
            }
        }
        Ok(ecrits)
    }
}

impl Seek for CurseurSansFin {
    fn seek(&mut self, depuis: SeekFrom) -> std::io::Result<u64> {
        self.position = match depuis {
            SeekFrom::Start(position) => usize::try_from(position).unwrap_or(usize::MAX),
            SeekFrom::Current(ecart) => {
                if ecart >= 0 {
                    self.position.saturating_add(ecart as usize)
                } else {
                    self.position.saturating_sub(ecart.unsigned_abs() as usize)
                }
            }
            SeekFrom::End(_) => return Err(std::io::Error::other("pas de fin")),
        };
        Ok(self.position as u64)
    }
}

/// Plage d'octets d'une dalle, du cache disque si elle y est. Les plages déjà lues reviennent sans
/// requête ni attente ; les autres appellent `suivi` avec leurs requêtes et leurs octets.
fn plage(
    client: &ClientWeb,
    url: &str,
    debut: u64,
    taille: u64,
    suivi: Suivi,
) -> Result<(Vec<u8>, bool), String> {
    if !plage_valide(debut, taille) {
        return Err("nuage LiDAR : plage COPC invalide".to_owned());
    }
    let taille = taille as usize;
    if let Some(racine) = client.cache()
        && let Some(octets) = cache::lire_fichier_si_frais(
            &fichier_de_plage(racine, url, debut, taille),
            AGE_ILLIMITE,
        )
        .filter(|octets| octets.len() == taille)
    {
        return Ok((octets, false));
    }
    let (octets, requetes) = telecharger(client, url, debut, taille)?;
    suivi(requetes, octets.len());
    if let Some(racine) = client.cache() {
        cache::ecrire_fichier_si_place(&fichier_de_plage(racine, url, debut, taille), &octets);
    }
    Ok((octets, true))
}

fn plage_valide(debut: u64, taille: u64) -> bool {
    (1..=PLAGE_MAX_OCTETS).contains(&taille) && debut.checked_add(taille).is_some()
}

/// Retire du cache une plage illisible, pour que l'essai suivant la retélécharge.
fn retirer_du_cache(client: &ClientWeb, url: &str, debut: u64, taille: u64) {
    if !plage_valide(debut, taille) {
        return;
    }
    if let Some(racine) = client.cache() {
        // Le fichier n'y est peut-être pas : rien à signaler.
        let _ = std::fs::remove_file(fichier_de_plage(racine, url, debut, taille as usize));
    }
}

fn fichier_de_plage(racine: &Path, url: &str, debut: u64, taille: usize) -> PathBuf {
    racine.join("nuage").join(cle_de_cache(url, debut, taille))
}

/// Nom de fichier court d'une plage (compatible `MAX_PATH` sous Windows et `NAME_MAX` sous Linux) : fin du chemin
/// assainie, empreinte FNV-1a 128 bits de l'adresse entière, puis intervalle d'octets.
fn cle_de_cache(url: &str, debut: u64, taille: usize) -> String {
    const PREFIXE_MAX: usize = 32;
    let dernier = url.rsplit('/').next().unwrap_or(url);
    let prefixe: String = dernier
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(PREFIXE_MAX)
        .collect();
    let empreinte = fnv1a_128(url.as_bytes());
    let fin = if taille == 0 {
        debut
    } else {
        debut.saturating_add(taille as u64 - 1)
    };
    format!("{prefixe}_{empreinte:032x}_octets_{debut}-{fin}")
}

/// Empreinte FNV-1a 128 bits déterministe (sans dépendance externe).
fn fnv1a_128(octets: &[u8]) -> u128 {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for &o in octets {
        h ^= u128::from(o);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    h
}

/// Demande des octets `debut` à `fin` compris. Jamais compressés : une plage d'un fichier compressé serait illisible.
fn requete_de_plage(
    http: &reqwest::blocking::Client,
    url: &str,
    debut: u64,
    fin: u64,
) -> reqwest::blocking::RequestBuilder {
    http.get(url)
        .header("Range", format!("bytes={debut}-{fin}"))
        .header("Accept-Encoding", "identity")
}

/// Télécharge une plage d'octets, une requête par seconde au plus, en réessayant après un « 429 » :
/// (octets, requêtes faites, les « 429 » compris).
fn telecharger(
    client: &ClientWeb,
    url: &str,
    debut: u64,
    taille: usize,
) -> Result<(Vec<u8>, usize), String> {
    if taille == 0 {
        return Ok((Vec::new(), 0));
    }
    let fin = debut + taille as u64 - 1;
    let mut requetes = 0;
    for essai in 1..=NB_TENTATIVES_429 {
        client.cadencer_nuage(ECART_REQUETES);
        requetes += 1;
        let reponse = requete_de_plage(client.http(), url, debut, fin)
            .send()
            .map_err(|erreur| format!("nuage LiDAR : requête impossible : {erreur}"))?;
        if reponse.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && essai < NB_TENTATIVES_429 {
            client.repousser_nuage(attente_apres_429(&reponse));
            continue;
        }
        if reponse.status().is_server_error() && essai < NB_TENTATIVES_429 {
            client.repousser_nuage(Duration::from_secs(essai as u64));
            continue;
        }
        if reponse.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(format!("nuage LiDAR : HTTP {}", reponse.status()));
        }
        let octets = reponse::octets(reponse)
            .map_err(|erreur| format!("nuage LiDAR : lecture impossible : {erreur}"))?;
        if octets.len() != taille {
            return Err(format!(
                "nuage LiDAR : plage tronquée ({} octets sur {taille})",
                octets.len()
            ));
        }
        return Ok((octets, requetes));
    }
    unreachable!("la boucle retourne à la dernière tentative")
}

fn u16_le(octets: &[u8], position: usize) -> u16 {
    u16::from_le_bytes(
        octets[position..position + 2]
            .try_into()
            .expect("plage lue"),
    )
}

fn i32_le(octets: &[u8], position: usize) -> i32 {
    i32::from_le_bytes(
        octets[position..position + 4]
            .try_into()
            .expect("plage lue"),
    )
}

fn u32_le(octets: &[u8], position: usize) -> u32 {
    u32::from_le_bytes(
        octets[position..position + 4]
            .try_into()
            .expect("plage lue"),
    )
}

fn u64_le(octets: &[u8], position: usize) -> u64 {
    u64::from_le_bytes(
        octets[position..position + 8]
            .try_into()
            .expect("plage lue"),
    )
}

fn f64_le(octets: &[u8], position: usize) -> f64 {
    f64::from_le_bytes(
        octets[position..position + 8]
            .try_into()
            .expect("plage lue"),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn bande() -> Bande {
        Bande {
            centre: [0.0, 0.0],
            vers: [1.0, 0.0],
            demi_travers: 2.0,
            demi_le_long: 1.0,
        }
    }

    fn dalle_d_essai(racine: (u64, u64)) -> Dalle {
        Dalle {
            url: "https://exemple.test/dalle.copc.laz".to_owned(),
            format: 6,
            longueur_point: 30,
            echelle: [0.01; 3],
            origine: [0.0; 3],
            centre: [0.0, 0.0],
            demi: 500.0,
            racine,
            vlr_laszip: Vec::new(),
        }
    }

    #[test]
    fn une_plage_se_demande_sans_compression() {
        let http = reqwest::blocking::Client::new();
        let requete = requete_de_plage(&http, "https://exemple.fr/dalle.laz", 10, 19)
            .build()
            .expect("requête");
        let entete = |nom: &str| requete.headers().get(nom).and_then(|v| v.to_str().ok());
        assert_eq!(entete("Range"), Some("bytes=10-19"));
        assert_eq!(entete("Accept-Encoding"), Some("identity"));
    }

    #[test]
    fn une_dalle_sans_echelle_ni_position_est_refusee() {
        assert!(dalle_d_essai((0, 0)).reperable());
        for echelle in [0.0, -0.01, f64::NAN, f64::INFINITY] {
            let mut dalle = dalle_d_essai((0, 0));
            dalle.echelle[2] = echelle;
            assert!(!dalle.reperable(), "échelle {echelle}");
        }
        let mut dalle = dalle_d_essai((0, 0));
        dalle.origine[0] = f64::NAN;
        assert!(!dalle.reperable());
    }

    #[test]
    fn une_page_qui_se_renvoie_a_elle_meme_n_est_lue_qu_une_fois() {
        let racine = std::env::temp_dir().join(format!("visura-test-copc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let application = crate::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        let client = ClientWeb::new(application, Some(racine.clone()));
        let dalle = dalle_d_essai((1000, 64));
        // Une page fille à la même adresse, puis un nœud de 5 points.
        let mut entrees = Vec::new();
        for (at, taille, points) in [(1000u64, 64i32, -1i32), (2000, 10, 5)] {
            entrees.extend_from_slice(&[0; 16]);
            entrees.extend_from_slice(&at.to_le_bytes());
            entrees.extend_from_slice(&taille.to_le_bytes());
            entrees.extend_from_slice(&points.to_le_bytes());
        }
        let chemin = racine
            .join("nuage")
            .join(cle_de_cache(&dalle.url, 1000, 64));
        std::fs::create_dir_all(chemin.parent().unwrap()).unwrap();
        std::fs::write(&chemin, &entrees).unwrap();

        let boite = [-10.0, -10.0, 10.0, 10.0];
        let noeuds = noeuds_dans(&client, &dalle, boite, None, &|_, _| ()).unwrap();
        assert_eq!(noeuds.len(), 1);
        assert_eq!(noeuds[0].points, 5);

        for (at, taille) in [(0, 0), (0, u64::MAX), (u64::MAX, 32)] {
            let abimee = dalle_d_essai((at, taille));
            let erreur = noeuds_dans(&client, &abimee, boite, None, &|_, _| ()).unwrap_err();
            assert!(erreur.contains("plage COPC invalide"), "{erreur}");
        }
        let _ = std::fs::remove_dir_all(&racine);
    }

    #[test]
    fn une_plage_abimee_quitte_le_cache() {
        let racine = std::env::temp_dir().join(format!("visura-test-abime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let application = crate::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        let client = ClientWeb::new(application, Some(racine.clone()));
        std::fs::create_dir_all(racine.join("nuage")).unwrap();
        let dalle = dalle_d_essai((1000, 32));
        let garder = |debut, octets: &[u8]| {
            let cle = cle_de_cache(&dalle.url, debut, octets.len());
            let chemin = racine.join("nuage").join(cle);
            std::fs::write(&chemin, octets).unwrap();
            chemin
        };

        let entete = garder(0, &vec![0; TAILLE_EN_TETE as usize]);
        assert!(ouvrir(&client, &dalle.url, &|_, _| ()).is_err());
        assert!(!entete.exists(), "en-tête");

        // Une page qui en annonce une autre, trop grande pour être lue.
        let mut entrees = vec![0; 16];
        entrees.extend_from_slice(&2000u64.to_le_bytes());
        entrees.extend_from_slice(&i32::MAX.to_le_bytes());
        entrees.extend_from_slice(&(-1i32).to_le_bytes());
        let page = garder(1000, &entrees);
        let boite = [-10.0, -10.0, 10.0, 10.0];
        assert!(noeuds_dans(&client, &dalle, boite, None, &|_, _| ()).is_err());
        assert!(!page.exists(), "hiérarchie");

        // Une page qui en annonce une autre, absente du cache : hors ligne, la première reste.
        entrees[24..28].copy_from_slice(&32i32.to_le_bytes());
        let page = garder(1000, &entrees);
        assert!(noeuds_dans(&client, &dalle, boite, None, &|_, _| ()).is_err());
        assert!(page.exists(), "hiérarchie hors ligne");

        let morceau = garder(3000, &[0xFF; 40]);
        let noeud = Noeud {
            profondeur: 0,
            coin: [0.0; 2],
            cote: 1.0,
            at: 3000,
            taille: 40,
            points: 100,
        };
        assert!(lire_points(&client, &dalle, &noeud, &[2], &|_, _| ()).is_err());
        assert!(!morceau.exists(), "nœud");
        let _ = std::fs::remove_dir_all(&racine);
    }

    #[test]
    fn la_bande_touche_ses_carres_et_pas_les_eloignes() {
        let bande = bande();
        // Carré à cheval sur la bande, de 2 m de côté.
        assert!(bande.touche(1.0, -1.0, 2.0));
        // Carré juste devant la bande : sa demi-largeur compte dans la projection.
        assert!(bande.touche(2.0, -0.5, 1.0));
        // Carrés loin en travers et loin le long : hors de la bande.
        assert!(!bande.touche(5.0, -1.0, 2.0));
        assert!(!bande.touche(0.0, 4.0, 2.0));
    }

    #[test]
    fn la_bande_tournee_suit_son_vecteur() {
        let bande = Bande {
            centre: [0.0, 0.0],
            vers: [0.0, 1.0],
            demi_travers: 2.0,
            demi_le_long: 1.0,
        };
        // La bande part maintenant vers le nord : un carré au nord est dedans, à l'est dehors.
        assert!(bande.touche(0.0, 0.0, 2.0));
        assert!(!bande.touche(4.0, 0.0, 2.0));
    }

    #[test]
    fn les_cles_de_cache_distinguent_les_plages() {
        let url = "https://data.geopf.fr/a/b/LHD_FXX_0838_6660_PTS_LAMB93_IGN69.copc.laz";
        let cle = cle_de_cache(url, 1000, 500);
        assert!(cle.len() <= 100, "cle trop longue : {}", cle.len());
        assert!(cle.ends_with("_octets_1000-1499"));
        assert_eq!(cle, cle_de_cache(url, 1000, 500));
        assert_ne!(cle, cle_de_cache(url, 2000, 500));
        assert_ne!(
            cle,
            cle_de_cache(
                "https://data.geopf.fr/autre/LHD_FXX_0838_6660_PTS_LAMB93_IGN69.copc.laz",
                1000,
                500
            )
        );
        // URL très longue (220 caractères) : reste compatible MAX_PATH sous Windows.
        let longue = format!(
            "https://data.geopf.fr/{}/LHD_FXX_0838_6660_PTS_LAMB93_IGN69.copc.laz",
            "dossier/".repeat(25)
        );
        let cle_longue = cle_de_cache(&longue, 10, 0);
        assert!(cle_longue.len() <= 100, "cle={cle_longue}");
        assert!(cle_longue.ends_with("_octets_10-10"));
    }

    #[test]
    fn le_parseur_des_dalles_extrait_les_adresses() {
        let json = r#"{"type":"FeatureCollection","features":[
            {"properties":{"url_npl":"https://exemple/a.copc.laz"}},
            {"properties":{"autre":"rien"}},
            {"properties":{"url_npl":"https://exemple/b.copc.laz"}}
        ]}"#;
        assert_eq!(
            parser_dalles(json).expect("JSON valide"),
            vec!["https://exemple/a.copc.laz", "https://exemple/b.copc.laz"]
        );
        assert!(parser_dalles("pas du json").is_err());
        assert!(
            parser_dalles(r#"{"features":[]}"#)
                .expect("vide")
                .is_empty()
        );
    }

    #[test]
    fn le_curseur_sans_fin_refuse_les_sauts_depuis_la_fin() {
        let mut curseur = CurseurSansFin {
            morceau: vec![1, 2, 3, 4],
            position: 0,
        };
        assert_eq!(curseur.seek(SeekFrom::Start(18)).expect("saut"), 18);
        assert_eq!(curseur.seek(SeekFrom::Current(1)).expect("saut"), 19);
        assert!(curseur.seek(SeekFrom::End(0)).is_err());
        let mut octets = [0u8; 1];
        curseur.read_exact(&mut octets).expect("lecture au bout");
        assert_eq!(
            octets,
            [4],
            "la position a suivi les sauts, la fin est refusée"
        );
    }

    #[test]
    fn le_curseur_sans_fin_sert_seize_octets_nuls_sans_copie() {
        let mut curseur = CurseurSansFin {
            morceau: vec![10, 20, 30],
            position: 0,
        };
        let mut tampon = [0xFFu8; 19];
        curseur.read_exact(&mut tampon).expect("lecture complète");
        assert_eq!(&tampon[..16], &[0u8; 16]);
        assert_eq!(&tampon[16..], &[10, 20, 30]);
    }

    /// Une carte pour vérifier que `HashMap` reste suffisant aux pages de hiérarchie.
    #[test]
    fn les_pages_se_comptent_par_offset_et_taille() {
        let mut pages: HashMap<(u64, u64), Vec<u8>> = HashMap::new();
        pages.insert((10, 20), vec![1]);
        pages.insert((10, 30), vec![2]);
        assert_eq!(pages.len(), 2);
    }

    fn entete_copc_valide() -> Vec<u8> {
        let mut entete = vec![0u8; TAILLE_EN_TETE as usize];
        entete[0..4].copy_from_slice(b"LASF");
        entete[DEBUT_DONNEES..DEBUT_DONNEES + 4].copy_from_slice(&(589u32).to_le_bytes());
        entete[NB_VLRS..NB_VLRS + 4].copy_from_slice(&(1u32).to_le_bytes());
        entete[104] = 6;
        entete[105..107].copy_from_slice(&30u16.to_le_bytes());
        entete[131..139].copy_from_slice(&0.01f64.to_le_bytes());
        entete[139..147].copy_from_slice(&0.01f64.to_le_bytes());
        entete[147..155].copy_from_slice(&0.01f64.to_le_bytes());
        entete[377..381].copy_from_slice(b"copc");
        entete[393..395].copy_from_slice(&1u16.to_le_bytes());
        entete[395..397].copy_from_slice(&160u16.to_le_bytes());
        entete[453..461].copy_from_slice(&500.0f64.to_le_bytes());
        entete
    }

    #[test]
    fn l_en_tete_sans_lasf_ou_trop_court_est_refuse_et_le_remplissage_est_ignore() {
        let valide = entete_copc_valide();
        assert!(parser_entete("https://exemple/d.copc.laz", &valide).is_ok());

        let mut sans_lasf = valide.clone();
        sans_lasf[0..4].copy_from_slice(b"XXXX");
        let err = parser_entete("https://exemple/d.copc.laz", &sans_lasf)
            .err()
            .unwrap();
        assert!(err.contains("LASF"), "{err}");

        let mut trop_court = valide.clone();
        trop_court[DEBUT_DONNEES..DEBUT_DONNEES + 4].copy_from_slice(&(400u32).to_le_bytes());
        assert!(parser_entete("https://exemple/d.copc.laz", &trop_court).is_err());

        // Remplissage non nul après l'unique VLR annoncé : ignoré sans erreur « VLR tronqué ».
        let mut avec_remplissage = valide;
        avec_remplissage.extend_from_slice(&[0xFF; 64]);
        let fin = avec_remplissage.len() as u32;
        avec_remplissage[DEBUT_DONNEES..DEBUT_DONNEES + 4].copy_from_slice(&fin.to_le_bytes());
        assert!(parser_entete("https://exemple/d.copc.laz", &avec_remplissage).is_ok());
    }

    #[test]
    fn le_curseur_sans_fin_borne_les_sauts_extremes() {
        let mut curseur = CurseurSansFin {
            morceau: vec![1, 2, 3],
            position: 5,
        };
        assert_eq!(curseur.seek(SeekFrom::Current(-100)).unwrap(), 0);
        assert_eq!(
            curseur.seek(SeekFrom::Start(u64::MAX)).unwrap(),
            usize::MAX as u64
        );
        assert_eq!(
            curseur.seek(SeekFrom::Current(i64::MAX)).unwrap(),
            usize::MAX as u64
        );
    }

    #[test]
    fn un_vlr_laz_de_mauvaise_taille_est_refuse() {
        let mut dalle = dalle_d_essai((0, 0));
        dalle.longueur_point = 36;
        assert!(construire_vlr_laz(&dalle).is_err());
        dalle.longueur_point = 30;
        assert!(construire_vlr_laz(&dalle).is_ok());
    }

    #[test]
    fn un_noeud_copc_corrompu_echoue_sans_allouer_toute_la_taille() {
        let dalle = dalle_d_essai((0, 0));
        let vlr = construire_vlr_laz(&dalle).expect("VLR valide");
        let noeud = Noeud {
            profondeur: 0,
            coin: [0.0, 0.0],
            cote: 100.0,
            at: 0,
            taille: 4,
            points: 10_000_000, // 300 Mo annoncés pour 4 octets invalides
        };
        assert!(decompresser(&dalle, &noeud, vlr, vec![1, 2, 3, 4]).is_err());
    }
}
