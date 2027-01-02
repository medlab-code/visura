// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessins de panneaux importés d'un fichier (SVG, PNG ou JPEG), gardés pour la séance : la fenêtre « Ouvrir » et la
//! lecture se font sur un fil de fond.

use std::path::Path;
use std::sync::Arc;

use coeur::simulation::direction::{PanneauCompose, Zone};
use eframe::egui::Context;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat};
use interface::tache::Tache;
use resvg::tiny_skia;

use crate::enregistrer_sous::dialogue_fichier;

use crate::simulation::textures_panneaux::{COTE, marge, rasteriser};

/// Taille (octets) la plus grande d'un fichier importé.
const OCTETS_MAX: u64 = 10 * 1024 * 1024;
/// Pixels au plus d'une image décodée (8192 × 8192, même plafond que `photo::telechargement`).
const PIXELS_MAX: u64 = 8192 * 8192;
/// Bornes (m) de la largeur d'un dessin importé.
pub const LARGEURS_IMPORTEES: [f64; 2] = [0.20, 6.0];
/// Largeur (m) d'un dessin dont la taille ne dit rien : choix de Visura.
const LARGEUR_PAR_DEFAUT: f64 = 1.0;
/// Échelle des dessins de `ressources-iisr` : 1:5.
const ECHELLE: f64 = 5.0;
/// Millimètres d'une unité CSS (96 par pouce).
const MM_PAR_UNITE: f64 = 25.4 / 96.0;
/// Nature du fichier d'un dessin importé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sorte {
    Svg,
    Png,
    Jpeg,
}

const TROP_GROS: &str = "fichier de plus de 10 Mo";
const SANS_TEXTES: &str = "Les textes de ce SVG ne sont pas dessinés : vectorisez-les (« objet en chemin ») puis \
                           importez de nouveau.";

/// Un dessin importé.
#[derive(Clone)]
pub struct DessinImporte {
    pub nom: String,
    /// (largeur, hauteur) sur le support, en mètres.
    pub taille: [f64; 2],
    /// Hauteur sur largeur.
    pub proportion: f64,
    /// Texture de base, RGBA prémultiplié.
    pub image: Arc<tiny_skia::Pixmap>,
    /// Le fichier d'origine, gardé avec la simulation.
    pub sorte: Sorte,
    pub octets: Arc<[u8]>,
    /// La saisie d'un panneau à texte, dont les dimensions ne se règlent pas.
    pub compose: Option<Arc<PanneauCompose>>,
    /// Les parties cliquables d'un panneau à texte.
    pub zones: Vec<Zone>,
    /// Hauteur (m) prise en haut par le cartouche de route d'un panneau à texte : refaite avec lui, jamais gardée.
    pub cartouche: f64,
}

impl DessinImporte {
    fn nouveau(
        nom: String,
        largeur: f64,
        proportion: f64,
        image: tiny_skia::Pixmap,
        (sorte, octets): (Sorte, &[u8]),
    ) -> Self {
        let mut dessin = Self {
            nom,
            taille: [0.0; 2],
            proportion,
            image: Arc::new(image),
            sorte,
            octets: octets.into(),
            compose: None,
            zones: Vec::new(),
            cartouche: 0.0,
        };
        dessin.regler_la_largeur(largeur);
        dessin
    }

    /// Ne garde ni l'image ni le fichier : aucun autre dessin n'est alors égal à celui-ci.
    pub fn oublier_l_image(&mut self) {
        if let Some(vide) = tiny_skia::Pixmap::new(1, 1) {
            self.image = Arc::new(vide);
        }
        self.octets = Arc::default();
    }

    /// L'image a été oubliée.
    pub fn sans_image(&self) -> bool {
        self.octets.is_empty()
    }

    /// La hauteur suit la proportion.
    pub fn regler_la_largeur(&mut self, largeur: f64) {
        if self.compose.is_some() {
            return;
        }
        let [min, max] = LARGEURS_IMPORTEES;
        let largeur = largeur.clamp(min, max);
        self.taille = [largeur, largeur * self.proportion];
    }
}

/// Ce que donne la lecture d'un fichier.
pub struct Lu {
    pub dessin: DessinImporte,
    /// À dire à l'utilisateur.
    pub avertissement: Option<&'static str>,
}

fn depuis_svg(nom: String, octets: &[u8]) -> Result<Lu, String> {
    let svg = std::str::from_utf8(octets).map_err(|_| "ce n'est pas un SVG en texte".to_owned())?;
    let (image, [largeur, hauteur]) = rasteriser(svg, false)?;
    if image.data().iter().skip(3).step_by(4).all(|&a| a == 0) {
        return Err("ce SVG ne dessine rien".to_owned());
    }
    let metres = largeur * MM_PAR_UNITE * ECHELLE / 1000.0;
    let [min, max] = LARGEURS_IMPORTEES;
    let metres = if (min..=max).contains(&metres) {
        metres
    } else {
        LARGEUR_PAR_DEFAUT
    };
    Ok(Lu {
        dessin: DessinImporte::nouveau(nom, metres, hauteur / largeur, image, (Sorte::Svg, octets)),
        avertissement: svg.contains("<text").then_some(SANS_TEXTES),
    })
}

/// Le dessin d'un panneau à texte, à la taille que donnent les tableaux de l'IISR : elle n'est pas bornée par
/// [`LARGEURS_IMPORTEES`].
pub fn composer(saisie: &PanneauCompose) -> Result<DessinImporte, String> {
    let compose = saisie.composer()?;
    let (image, _) = rasteriser(&compose.svg, false)?;
    let [largeur, hauteur] = compose.taille;
    Ok(DessinImporte {
        nom: format!("{} {}", saisie.code(), saisie.nom_court()),
        taille: compose.taille,
        proportion: hauteur / largeur,
        image: Arc::new(image),
        sorte: Sorte::Svg,
        octets: compose.svg.into_bytes().into(),
        compose: Some(Arc::new(saisie.clone())),
        zones: compose.zones,
        cartouche: compose.cartouche,
    })
}

/// L'image décodée, redressée selon l'orientation que dit son EXIF (photo prise en portrait).
fn decoder_redressee(format: ImageFormat, octets: &[u8]) -> Result<image::RgbaImage, String> {
    let illisible = |e: image::ImageError| format!("image illisible : {e}");
    let mut decodeur = image::ImageReader::with_format(std::io::Cursor::new(octets), format)
        .into_decoder()
        .map_err(illisible)?;
    let (largeur_px, hauteur_px) = decodeur.dimensions();
    if u64::from(largeur_px) * u64::from(hauteur_px) > PIXELS_MAX {
        return Err(format!("image trop grande ({largeur_px} × {hauteur_px})"));
    }
    let orientation = decodeur.orientation().map_err(illisible)?;
    let mut image = DynamicImage::from_decoder(decodeur).map_err(illisible)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

/// Une image matricielle étirée sur la texture, dans sa marge, et prémultipliée.
fn depuis_image(nom: String, sorte: Sorte, octets: &[u8]) -> Result<Lu, String> {
    let format = if sorte == Sorte::Png {
        ImageFormat::Png
    } else {
        ImageFormat::Jpeg
    };
    let image = decoder_redressee(format, octets)?;
    let proportion = f64::from(image.height()) / f64::from(image.width().max(1));
    let interieur = COTE - 2 * marge();
    let reduite = image::imageops::resize(&image, interieur, interieur, FilterType::Triangle);
    let mut texture = tiny_skia::Pixmap::new(COTE, COTE).ok_or("texture impossible")?;
    let largeur = COTE as usize * 4;
    for (y, ligne) in reduite.rows().enumerate() {
        let debut = (y + marge() as usize) * largeur + marge() as usize * 4;
        for (x, pixel) in ligne.enumerate() {
            let [r, v, b, a] = pixel.0;
            let part = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            texture.data_mut()[debut + 4 * x..][..4].copy_from_slice(&[
                part(r),
                part(v),
                part(b),
                a,
            ]);
        }
    }
    Ok(Lu {
        dessin: DessinImporte::nouveau(
            nom,
            LARGEUR_PAR_DEFAUT,
            proportion,
            texture,
            (sorte, octets),
        ),
        avertissement: None,
    })
}

/// Le dessin des `octets` d'un fichier, à l'import comme à la relecture d'une simulation.
pub fn dessiner(nom: String, sorte: Sorte, octets: &[u8]) -> Result<Lu, String> {
    if octets.len() as u64 > OCTETS_MAX {
        return Err(TROP_GROS.to_owned());
    }
    if octets.is_empty() {
        return Err("fichier vide".to_owned());
    }
    match sorte {
        Sorte::Svg => depuis_svg(nom, octets),
        Sorte::Png | Sorte::Jpeg => depuis_image(nom, sorte, octets),
    }
}

fn decoder(chemin: &Path) -> Result<Lu, String> {
    let taille = std::fs::metadata(chemin).map_err(|e| e.to_string())?.len();
    if taille > OCTETS_MAX {
        return Err(TROP_GROS.to_owned());
    }
    let octets = std::fs::read(chemin).map_err(|e| e.to_string())?;
    let nom = chemin
        .file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let svg = chemin
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    let sorte = match image::guess_format(&octets) {
        _ if svg => Sorte::Svg,
        Ok(ImageFormat::Jpeg) => Sorte::Jpeg,
        // Le décodage dira ce qui ne va pas
        _ => Sorte::Png,
    };
    dessiner(nom, sorte, &octets)
}

/// Lit le dessin de `chemin` ; l'erreur nomme le fichier.
pub fn lire(chemin: &Path) -> Result<Lu, String> {
    decoder(chemin).map_err(|erreur| {
        let nom = chemin.file_name().unwrap_or_default().to_string_lossy();
        format!("« {nom} » n'est pas importé : {erreur}")
    })
}

/// L'import en cours et son message.
#[derive(Default)]
pub struct Import {
    demande: bool,
    tache: Option<Tache<Result<Option<Lu>, String>>>,
    pub message: Option<String>,
}

impl Import {
    pub fn demander(&mut self) {
        self.demande = true;
    }

    /// Ouvre la fenêtre « Ouvrir » si elle a été demandée.
    pub fn lancer(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if !std::mem::take(&mut self.demande) || self.tache.is_some() {
            return;
        }
        let dialogue = dialogue_fichier(cadre)
            .set_title("Importer un dessin de panneau")
            .add_filter("Dessins (SVG, PNG, JPEG)", &["svg", "png", "jpg", "jpeg"]);
        self.tache = Some(Tache::lancer(contexte, move || {
            dialogue.pick_file().map(|c| lire(&c)).transpose()
        }));
    }

    /// Le dessin lu, une fois ; l'échec et l'avertissement restent en message.
    pub fn relever(&mut self) -> Option<DessinImporte> {
        let issue = self.tache.as_mut()?.relever_l_issue()?;
        self.tache = None;
        self.noter(issue)
    }

    pub fn noter(&mut self, issue: Result<Option<Lu>, String>) -> Option<DessinImporte> {
        match issue {
            Ok(Some(lu)) => {
                self.message = lu.avertissement.map(str::to_owned);
                Some(lu.dessin)
            }
            Ok(None) => None,
            Err(erreur) => {
                self.message = Some(erreur);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn fichier(nom: &str, contenu: &[u8]) -> PathBuf {
        let chemin =
            std::env::temp_dir().join(format!("visura-import-{}-{nom}", std::process::id()));
        fs::write(&chemin, contenu).expect("écriture");
        chemin
    }

    fn svg(largeur: &str, contenu: &str) -> String {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{largeur}\" height=\"{largeur}\" \
             viewBox=\"0 0 10 10\">{contenu}</svg>"
        )
    }

    const CARRE: &str = "<rect width=\"10\" height=\"10\" fill=\"#ff0000\"/>";

    fn lu(nom: &str, contenu: &[u8]) -> Result<Lu, String> {
        let chemin = fichier(nom, contenu);
        let issue = lire(&chemin);
        fs::remove_file(chemin).expect("retrait");
        issue
    }

    #[test]
    fn un_svg_au_cinquieme_prend_sa_taille_les_autres_un_metre() {
        let cote = |largeur: &str| {
            let lu = lu("a.svg", svg(largeur, CARRE).as_bytes()).expect("SVG");
            assert!(lu.avertissement.is_none());
            lu.dessin.taille
        };
        assert!((cote("140mm")[0] - 0.70).abs() < 1e-3);
        assert_eq!(cote("10mm"), [1.0, 1.0]);
        assert_eq!(cote("3000mm"), [1.0, 1.0]);
    }

    #[test]
    fn un_texte_est_signale_et_un_mauvais_fichier_refuse() {
        let avec_texte = svg("140mm", &format!("{CARRE}<text>a</text>"));
        let lu_avec = lu("b.svg", avec_texte.as_bytes()).expect("SVG");
        assert_eq!(lu_avec.avertissement, Some(SANS_TEXTES));
        for (nom, contenu) in [
            ("vide.svg", Vec::new()),
            ("illisible.svg", b"pas un dessin".to_vec()),
            ("rien.svg", svg("140mm", "").into_bytes()),
            ("illisible.png", b"pas une image".to_vec()),
            ("gros.svg", vec![b' '; OCTETS_MAX as usize + 1]),
        ] {
            let erreur = lu(nom, &contenu).err().expect(nom);
            assert!(erreur.contains("n'est pas importé"), "{erreur}");
        }
    }

    #[test]
    fn une_image_est_premultipliee_dans_sa_marge() {
        let mut octets = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(4, 2, image::Rgba([200, 100, 0, 128]))
            .write_to(&mut octets, image::ImageFormat::Png)
            .expect("PNG");
        let dessin = lu("c.png", octets.get_ref()).expect("PNG").dessin;
        assert_eq!(dessin.taille, [1.0, 0.5]);
        let milieu = 4 * (COTE * COTE / 2 + COTE / 2) as usize;
        assert_eq!(dessin.image.data()[milieu..milieu + 4], [100, 50, 0, 128]);
        assert_eq!(dessin.image.data()[3], 0);
    }

    /// JPEG couché, rouge à gauche et bleu à droite, que son EXIF (orientation 6) redresse d'un quart de tour à droite.
    fn jpeg_couche() -> Vec<u8> {
        let mut octets = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(32, 16, |x, _| {
            image::Rgb(if x < 16 { [255, 0, 0] } else { [0, 0, 255] })
        })
        .write_to(&mut octets, image::ImageFormat::Jpeg)
        .expect("JPEG");
        const EXIF: &[u8] = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\
            \x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut octets = octets.into_inner();
        octets.splice(2..2, EXIF.iter().copied());
        octets
    }

    #[test]
    fn une_photo_couchee_est_redressee_selon_son_exif() {
        let dessin = lu("portrait.jpg", &jpeg_couche()).expect("JPEG").dessin;
        assert_eq!(dessin.proportion, 2.0);
        let pixel = |y: u32| {
            let debut = 4 * (COTE * y + COTE / 2) as usize;
            dessin.image.data()[debut..debut + 4].to_vec()
        };
        let (haut, bas) = (pixel(COTE / 4), pixel(3 * COTE / 4));
        assert!(haut[0] > 200 && haut[2] < 50, "haut {haut:?}");
        assert!(bas[2] > 200 && bas[0] < 50, "bas {bas:?}");
    }

    #[test]
    fn une_image_aux_dimensions_excessives_est_refusee() {
        // Signature PNG + blocs IHDR (10 000 × 10 000, RGB 8 bits), IDAT vide et IEND avec CRC32 exacts.
        const PNG_GEANT: [u8; 57] = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x27, 0x10, 0x00, 0x00, 0x27, 0x10, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x35, 0x2c, 0xf5, 0x70, 0x00, 0x00, 0x00, 0x00, 0x49, 0x44, 0x41, 0x54, 0x35,
            0xaf, 0x06, 0x1e, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60,
            0x82,
        ];
        let erreur = dessiner("geant".to_owned(), Sorte::Png, &PNG_GEANT)
            .err()
            .expect("refusé");
        assert!(erreur.contains("image trop grande"), "{erreur}");
    }
}
