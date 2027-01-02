// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Préparation des vignettes JPEG (photo Panoramax et carte de situation Plan IGN v2) pour l'export PDF
//! du profil en travers. Toutes les entrées-sorties s'exécutent sur le fil de fond de l'export.

use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use geo::geodesie::{EmpriseWgs84, LonLat};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{DynamicImage, ExtendedColorType, GenericImageView, Rgb, RgbImage};
use serde::Deserialize;
use services::Application;
use services::ClientWeb;
use services::cache::dossier_cache;
use services::panoramax;

pub const LARGEUR_VIGNETTE_PX: u32 = 640;
pub const HAUTEUR_VIGNETTE_PX: u32 = 340;
const COTE_TUILE_PX: u32 = 256;
const ZOOM_PLAN_IGN: u8 = 13;
const NB_FILS_TUILES: usize = 6;
const TUILE_MAX_OCTETS: u64 = 2 * 1024 * 1024;
const QUALITE_JPEG: u8 = 85;
const RAYON_TERRE_M: f64 = 6_378_137.0;
const DEMI_EMPRISE_LON_M: f64 = 2_400.0;
const DISTANCE_COMMUNE_M: f64 = 2_400.0;
const COUCHE_PLAN_IGN: &str = "GEOGRAPHICALGRIDSYSTEMS.PLANIGNV2";
const URL_GEOCODEUR: &str = "https://data.geopf.fr/geocodage/reverse";

/// Projection Web Mercator normalisée alignée sur le fond de carte généré.
#[derive(Clone, Copy, Debug)]
pub struct ProjectionCarte {
    mx_min: f64,
    my_min: f64,
    mx_max: f64,
    my_max: f64,
    lat_centre_deg: f64,
}

impl ProjectionCarte {
    /// Crée une projection centrée sur `emprise`, ajustée au rapport `ratio_l_sur_h = largeur / hauteur`
    /// sans déformation.
    pub fn depuis_emprise(emprise: EmpriseWgs84, ratio_l_sur_h: f64) -> Self {
        let mut x0 = mercator_x(emprise.lon_min);
        let mut x1 = mercator_x(emprise.lon_max);
        let mut y0 = mercator_y(emprise.lat_max);
        let mut y1 = mercator_y(emprise.lat_min);
        if x1 < x0 {
            std::mem::swap(&mut x0, &mut x1);
        }
        if y1 < y0 {
            std::mem::swap(&mut y0, &mut y1);
        }
        let cx = 0.5 * (x0 + x1);
        let cy = 0.5 * (y0 + y1);
        let mut dx = (x1 - x0).max(1e-7);
        let mut dy = (y1 - y0).max(1e-7);
        let ratio = ratio_l_sur_h.max(0.1);
        if dx / dy < ratio {
            dx = dy * ratio;
        } else {
            dy = dx / ratio;
        }
        Self {
            mx_min: cx - 0.5 * dx,
            mx_max: cx + 0.5 * dx,
            my_min: cy - 0.5 * dy,
            my_max: cy + 0.5 * dy,
            lat_centre_deg: 0.5 * (emprise.lat_min + emprise.lat_max),
        }
    }

    /// Emprise de situation (~8,4 km de large autour de `centre`, ~1/50 000) pour faire apparaître
    /// les communes voisines aux extrémités du cadre.
    pub fn situation(centre: LonLat, ratio_l_sur_h: f64) -> Self {
        let d_lon = demi_angle_lon(centre.lat, DEMI_EMPRISE_LON_M);
        let d_lat = d_lon * centre.lat.to_radians().cos().max(0.2) / ratio_l_sur_h.max(0.1);
        Self::depuis_emprise(
            EmpriseWgs84 {
                lon_min: centre.lon - d_lon,
                lon_max: centre.lon + d_lon,
                lat_min: centre.lat - d_lat,
                lat_max: centre.lat + d_lat,
            },
            ratio_l_sur_h,
        )
    }

    /// Coordonnées normalisées `(u, v)` (origine en haut à gauche, `[0, 1]²` dans le cadre).
    pub fn projeter(&self, p: LonLat) -> (f32, f32) {
        let u = (mercator_x(p.lon) - self.mx_min) / (self.mx_max - self.mx_min);
        let v = (mercator_y(p.lat) - self.my_min) / (self.my_max - self.my_min);
        (u as f32, v as f32)
    }

    /// Résolution au sol en mètres par point PDF pour une carte affichée sur `largeur_pt`.
    pub fn metres_par_pt(&self, largeur_pt: f32) -> f64 {
        let largeur_m = (self.mx_max - self.mx_min)
            * 2.0
            * std::f64::consts::PI
            * RAYON_TERRE_M
            * self.lat_centre_deg.to_radians().cos().max(0.1);
        largeur_m / f64::from(largeur_pt.max(1.0))
    }

    fn bornes_tuiles(&self, zoom: u8) -> (u32, u32, u32, u32) {
        let n = (1u64 << zoom) as f64;
        let max_idx = (1u32 << zoom).saturating_sub(1);
        let tx0 = (self.mx_min * n).floor().clamp(0.0, f64::from(max_idx)) as u32;
        let tx1 = (self.mx_max * n).floor().clamp(0.0, f64::from(max_idx)) as u32;
        let ty0 = (self.my_min * n).floor().clamp(0.0, f64::from(max_idx)) as u32;
        let ty1 = (self.my_max * n).floor().clamp(0.0, f64::from(max_idx)) as u32;
        (tx0, tx1, ty0, ty1)
    }
}

/// Commune située à l'une des extrémités de l'axe sur la carte de situation.
#[derive(Clone, Debug, PartialEq)]
pub struct CommuneBord {
    pub nom: String,
    /// Direction unitaire approximative dans le repère de la carte (`y` vers le bas).
    pub dx: f32,
    pub dy: f32,
}

/// Carte de situation assemblée pour le PDF.
pub struct FondSituationPdf {
    pub jpeg: Option<Vec<u8>>,
    pub projection: ProjectionCarte,
    pub position: LonLat,
    pub cap_deg: Option<f64>,
    pub communes_bords: Vec<CommuneBord>,
}

/// Prépare la vignette JPEG de la photo Panoramax (vue frontale rectilinéaire pour les panoramas 360°).
pub fn preparer_photo_pdf(
    client: &ClientWeb,
    url: Option<&str>,
    equirectangulaire: bool,
) -> Option<Vec<u8>> {
    let url = url?;
    let octets = panoramax::octets(client, url).ok()?;
    let source = image::load_from_memory(&octets).ok()?;
    let vignette = if equirectangulaire {
        projeter_equirectangulaire(&source, LARGEUR_VIGNETTE_PX, HAUTEUR_VIGNETTE_PX)
    } else {
        recadrer_cover(&source, LARGEUR_VIGNETTE_PX, HAUTEUR_VIGNETTE_PX)
    };
    encoder_jpeg(&vignette)
}

/// Prépare le fond Plan IGN v2 (~1/50 000, zoom 12) et cherche les deux communes encadrantes.
pub fn preparer_carte_pdf(
    client: &ClientWeb,
    position: LonLat,
    cap_deg: Option<f64>,
    commune_courante: Option<&str>,
) -> FondSituationPdf {
    let ratio = f64::from(LARGEUR_VIGNETTE_PX) / f64::from(HAUTEUR_VIGNETTE_PX);
    let projection = ProjectionCarte::situation(position, ratio);
    let dossier_cache = dossier_cache(
        Application {
            dossier_cache: "visura",
            agent: "Visura",
        },
        "tuiles",
    )
    .ok();
    let jpeg = assembler_plan_ign(client, dossier_cache.as_deref(), projection);
    let communes_bords = chercher_communes_bords(client, position, cap_deg, commune_courante);
    FondSituationPdf {
        jpeg,
        projection,
        position,
        cap_deg,
        communes_bords,
    }
}

fn assembler_plan_ign(
    client: &ClientWeb,
    dossier_cache_tuiles: Option<&Path>,
    projection: ProjectionCarte,
) -> Option<Vec<u8>> {
    let zoom = ZOOM_PLAN_IGN;
    let (tx0, tx1, ty0, ty1) = projection.bornes_tuiles(zoom);
    let mut coords = Vec::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            coords.push((tx, ty));
        }
    }
    if coords.is_empty() {
        return None;
    }

    let images: Mutex<Vec<Option<DynamicImage>>> = Mutex::new(vec![None; coords.len()]);
    let suivant = AtomicUsize::new(0);
    let nb_fils = NB_FILS_TUILES.min(coords.len()).max(1);

    std::thread::scope(|scope| {
        for _ in 0..nb_fils {
            scope.spawn(|| {
                loop {
                    let idx = suivant.fetch_add(1, Ordering::Relaxed);
                    let Some(&(tx, ty)) = coords.get(idx) else {
                        break;
                    };
                    let img = lire_ou_telecharger_tuile(client, dossier_cache_tuiles, zoom, tx, ty)
                        .and_then(|octets| image::load_from_memory(&octets).ok());
                    if let Ok(mut garde) = images.lock() {
                        garde[idx] = img;
                    }
                }
            });
        }
    });

    let garde = images.into_inner().ok()?;
    if !garde.iter().any(Option::is_some) {
        return None;
    }

    let nb_x = tx1 - tx0 + 1;
    let nb_y = ty1 - ty0 + 1;
    let mut mosaique = RgbImage::from_pixel(
        nb_x * COTE_TUILE_PX,
        nb_y * COTE_TUILE_PX,
        Rgb([0xee, 0xf1, 0xea]),
    );
    for (idx, opt) in garde.into_iter().enumerate() {
        let Some(tuile) = opt else { continue };
        let (tx, ty) = coords[idx];
        let ox = ((tx - tx0) * COTE_TUILE_PX) as i64;
        let oy = ((ty - ty0) * COTE_TUILE_PX) as i64;
        let rgb = tuile.to_rgb8();
        imageops::replace(&mut mosaique, &rgb, ox, oy);
    }

    let n = (1u64 << zoom) as f64;
    let px0 = ((projection.mx_min * n - f64::from(tx0)) * f64::from(COTE_TUILE_PX))
        .clamp(0.0, mosaique.width() as f64 - 1.0);
    let py0 = ((projection.my_min * n - f64::from(ty0)) * f64::from(COTE_TUILE_PX))
        .clamp(0.0, mosaique.height() as f64 - 1.0);
    let pw = ((projection.mx_max - projection.mx_min) * n * f64::from(COTE_TUILE_PX))
        .clamp(1.0, mosaique.width() as f64 - px0);
    let ph = ((projection.my_max - projection.my_min) * n * f64::from(COTE_TUILE_PX))
        .clamp(1.0, mosaique.height() as f64 - py0);

    if mosaique.width() == 0 || mosaique.height() == 0 {
        return None;
    }
    let x0 = (px0.floor() as u32).min(mosaique.width().saturating_sub(1));
    let y0 = (py0.floor() as u32).min(mosaique.height().saturating_sub(1));
    let w = (pw.round() as u32).clamp(1, mosaique.width().saturating_sub(x0).max(1));
    let h = (ph.round() as u32).clamp(1, mosaique.height().saturating_sub(y0).max(1));
    let recadree = imageops::crop_imm(&mosaique, x0, y0, w, h).to_image();
    let finale = imageops::resize(
        &recadree,
        LARGEUR_VIGNETTE_PX,
        HAUTEUR_VIGNETTE_PX,
        FilterType::Triangle,
    );
    encoder_jpeg(&finale)
}

fn lire_ou_telecharger_tuile(
    client: &ClientWeb,
    dossier_cache_tuiles: Option<&Path>,
    zoom: u8,
    tx: u32,
    ty: u32,
) -> Option<Vec<u8>> {
    if let Some(base) = dossier_cache_tuiles {
        let chemin = base
            .join(COUCHE_PLAN_IGN)
            .join(zoom.to_string())
            .join(tx.to_string())
            .join(format!("{ty}.png"));
        if let Ok(octets) = std::fs::read(chemin) {
            return Some(octets);
        }
    }
    let url = format!(
        "https://data.geopf.fr/wmts?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0\
         &LAYER={COUCHE_PLAN_IGN}&STYLE=normal&TILEMATRIXSET=PM&FORMAT=image/png\
         &TILEMATRIX={zoom}&TILEROW={ty}&TILECOL={tx}"
    );
    let reponse = client.http().get(url).send().ok()?;
    if !reponse.status().is_success() {
        return None;
    }
    let mut octets = Vec::new();
    reponse
        .take(TUILE_MAX_OCTETS + 1)
        .read_to_end(&mut octets)
        .ok()?;
    if octets.len() as u64 > TUILE_MAX_OCTETS {
        return None;
    }
    Some(octets)
}

fn chercher_communes_bords(
    client: &ClientWeb,
    position: LonLat,
    cap_deg: Option<f64>,
    commune_courante: Option<&str>,
) -> Vec<CommuneBord> {
    let angle = cap_deg.unwrap_or(90.0).to_radians();
    let dx_base = angle.sin() as f32;
    let dy_base = -angle.cos() as f32;
    let cibles = [
        (
            deplacer(position, angle + std::f64::consts::PI, DISTANCE_COMMUNE_M),
            -dx_base,
            -dy_base,
        ),
        (
            deplacer(position, angle, DISTANCE_COMMUNE_M),
            dx_base,
            dy_base,
        ),
    ];

    let trouves: Mutex<Vec<Option<CommuneBord>>> = Mutex::new(vec![None, None]);
    std::thread::scope(|scope| {
        for (i, &(p, dx, dy)) in cibles.iter().enumerate() {
            let trouves = &trouves;
            scope.spawn(move || {
                if let Some(nom) = geocode_commune(client, p)
                    && let Ok(mut garde) = trouves.lock()
                {
                    garde[i] = Some(CommuneBord { nom, dx, dy });
                }
            });
        }
    });

    let courante = commune_courante.map(normaliser_nom);
    let mut resultat = Vec::new();
    let mut vus = Vec::new();
    if let Ok(garde) = trouves.into_inner() {
        for opt in garde.into_iter().flatten() {
            let cle = normaliser_nom(&opt.nom);
            if courante.as_deref() == Some(cle.as_str()) || vus.contains(&cle) {
                continue;
            }
            vus.push(cle);
            resultat.push(opt);
        }
    }
    resultat
}

#[derive(Deserialize)]
struct ReponseGeocode {
    #[serde(default)]
    features: Vec<FeatureGeocode>,
}

#[derive(Deserialize)]
struct FeatureGeocode {
    properties: PropsGeocode,
}

#[derive(Deserialize)]
struct PropsGeocode {
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

fn geocode_commune(client: &ClientWeb, p: LonLat) -> Option<String> {
    let url = format!(
        "{URL_GEOCODEUR}?lon={:.6}&lat={:.6}&index=address&type=municipality&limit=1",
        p.lon, p.lat
    );
    let texte = client.http().get(url).send().ok()?.text().ok()?;
    let json: ReponseGeocode = serde_json::from_str(&texte).ok()?;
    let props = json.features.into_iter().next()?.properties;
    props
        .city
        .or(props.name)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn deplacer(origine: LonLat, cap_rad: f64, distance_m: f64) -> LonLat {
    let d_lat = (distance_m * cap_rad.cos()) / 111_320.0;
    let cos_lat = origine.lat.to_radians().cos().max(0.2);
    let d_lon = (distance_m * cap_rad.sin()) / (111_320.0 * cos_lat);
    LonLat {
        lon: origine.lon + d_lon,
        lat: origine.lat + d_lat,
    }
}

fn demi_angle_lon(lat_deg: f64, metres: f64) -> f64 {
    let cos_lat = lat_deg.to_radians().cos().max(0.2);
    metres / (111_320.0 * cos_lat)
}

fn normaliser_nom(nom: &str) -> String {
    nom.trim().to_lowercase()
}

fn recadrer_cover(source: &DynamicImage, w_cible: u32, h_cible: u32) -> RgbImage {
    let (sw, sh) = source.dimensions();
    if sw == 0 || sh == 0 {
        return RgbImage::from_pixel(w_cible, h_cible, Rgb([0xee, 0xf1, 0xf4]));
    }
    let ratio_src = f64::from(sw) / f64::from(sh);
    let ratio_dst = f64::from(w_cible) / f64::from(h_cible);
    let (cw, ch, ox, oy) = if ratio_src > ratio_dst {
        let cw = (f64::from(sh) * ratio_dst)
            .round()
            .clamp(1.0, f64::from(sw)) as u32;
        (cw, sh, (sw - cw) / 2, 0)
    } else {
        let ch = (f64::from(sw) / ratio_dst)
            .round()
            .clamp(1.0, f64::from(sh)) as u32;
        (sw, ch, 0, (sh - ch) / 2)
    };
    let crop = source.crop_imm(ox, oy, cw, ch).to_rgb8();
    imageops::resize(&crop, w_cible, h_cible, FilterType::Triangle)
}

/// Extrait une vue perspective frontale (champ horizontal 85°, à l'horizontale) d'un panorama équirectangulaire.
fn projeter_equirectangulaire(source: &DynamicImage, w_dst: u32, h_dst: u32) -> RgbImage {
    let src = source.to_rgb8();
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return RgbImage::from_pixel(w_dst, h_dst, Rgb([0xee, 0xf1, 0xf4]));
    }
    let fov_h = 85.0_f64.to_radians();
    let tan_demi_h = (fov_h * 0.5).tan();
    let tan_demi_v = tan_demi_h * (f64::from(h_dst) / f64::from(w_dst));
    let pitch = 0.0_f64.to_radians();
    let cos_p = pitch.cos();
    let sin_p = pitch.sin();
    let mut out = RgbImage::new(w_dst, h_dst);

    for py in 0..h_dst {
        let ndc_y = 1.0 - 2.0 * (f64::from(py) + 0.5) / f64::from(h_dst);
        let y0 = ndc_y * tan_demi_v;
        for px in 0..w_dst {
            let ndc_x = 2.0 * (f64::from(px) + 0.5) / f64::from(w_dst) - 1.0;
            let x = ndc_x * tan_demi_h;
            let z = 1.0;
            let y_rot = y0 * cos_p + z * sin_p;
            let z_rot = -y0 * sin_p + z * cos_p;
            let norme = (x * x + y_rot * y_rot + z_rot * z_rot).sqrt();
            let lon = x.atan2(z_rot);
            let lat = (y_rot / norme).clamp(-1.0, 1.0).asin();
            let u = (0.5 + lon / (2.0 * std::f64::consts::PI)).rem_euclid(1.0) * f64::from(sw);
            let v = ((0.5 - lat / std::f64::consts::PI) * f64::from(sh - 1))
                .clamp(0.0, f64::from(sh - 1));
            out.put_pixel(px, py, echantillon_bilineaire(&src, u, v));
        }
    }
    out
}

fn echantillon_bilineaire(img: &RgbImage, u: f64, v: f64) -> Rgb<u8> {
    let (w, h) = img.dimensions();
    let x0 = (u.floor() as u32) % w;
    let x1 = (x0 + 1) % w;
    let y0 = (v.floor() as u32).min(h - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = u - u.floor();
    let fy = v - v.floor();
    let p00 = img.get_pixel(x0, y0).0;
    let p10 = img.get_pixel(x1, y0).0;
    let p01 = img.get_pixel(x0, y1).0;
    let p11 = img.get_pixel(x1, y1).0;
    let mut c = [0u8; 3];
    for i in 0..3 {
        let haut = f64::from(p00[i]) * (1.0 - fx) + f64::from(p10[i]) * fx;
        let bas = f64::from(p01[i]) * (1.0 - fx) + f64::from(p11[i]) * fx;
        c[i] = (haut * (1.0 - fy) + bas * fy).round().clamp(0.0, 255.0) as u8;
    }
    Rgb(c)
}

/// Encode un tampon RGB8 serré (`largeur × hauteur × 3`) en JPEG (qualité 85).
pub fn encoder_rgb_jpeg(largeur: u32, hauteur: u32, rgb: &[u8]) -> Option<Vec<u8>> {
    if largeur == 0 || hauteur == 0 || rgb.len() != (largeur * hauteur * 3) as usize {
        return None;
    }
    let mut sortie = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut sortie), QUALITE_JPEG);
    enc.encode(rgb, largeur, hauteur, ExtendedColorType::Rgb8)
        .ok()?;
    Some(sortie)
}

fn encoder_jpeg(img: &RgbImage) -> Option<Vec<u8>> {
    encoder_rgb_jpeg(img.width(), img.height(), img.as_raw())
}

fn mercator_x(lon_deg: f64) -> f64 {
    (lon_deg + 180.0) / 360.0
}

fn mercator_y(lat_deg: f64) -> f64 {
    let sin = lat_deg.to_radians().sin().clamp(-0.9999, 0.9999);
    0.5 - ((1.0 + sin) / (1.0 - sin)).ln() / (4.0 * std::f64::consts::PI)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_projection_situation_centre_le_point_et_garde_une_echelle_coherente() {
        let centre = LonLat {
            lon: 4.81873,
            lat: 47.06241,
        };
        let proj = ProjectionCarte::situation(centre, 640.0 / 340.0);
        let (u, v) = proj.projeter(centre);
        assert!((u - 0.5).abs() < 1e-4, "u={u}");
        assert!((v - 0.5).abs() < 1e-4, "v={v}");
        let m_par_pt = proj.metres_par_pt(250.0);
        assert!(m_par_pt > 12.0 && m_par_pt < 30.0, "m/pt={m_par_pt}");
    }

    #[test]
    fn le_deplacement_est_coherence_en_latitude_et_longitude() {
        let p = LonLat {
            lon: 4.8,
            lat: 47.0,
        };
        let nord = deplacer(p, 0.0, 1_000.0);
        assert!((nord.lon - p.lon).abs() < 1e-6);
        assert!((nord.lat - p.lat - 1_000.0 / 111_320.0).abs() < 1e-6);
    }

    #[test]
    fn la_projection_equirectangulaire_produit_la_bonne_taille() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 32, Rgb([120, 140, 160])));
        let vue = projeter_equirectangulaire(&img, 32, 16);
        assert_eq!(vue.dimensions(), (32, 16));
        assert_eq!(vue.get_pixel(16, 8).0, [120, 140, 160]);
    }

    #[test]
    fn l_encodage_rgb_jpeg_verifie_la_taille_et_ecrit_un_jpeg() {
        assert!(encoder_rgb_jpeg(4, 4, &[0u8; 3]).is_none());
        let jpeg = encoder_rgb_jpeg(4, 4, &[128u8; 4 * 4 * 3]).expect("JPEG valide");
        assert!(jpeg.starts_with(&[0xff, 0xd8]));
    }
}
