// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mise en page PDF A4 portrait des fiches d'objets SIG (un ou plusieurs objets dans un même document),
//! portée de `web-measures/src/fiche-pdf.js` : police Inter intégrée, photo cadrée, mini-carte,
//! tableau d'attributs paginé sans ligne isolée, lien cliquable et QR code vers la photo Panoramax.

use std::io::Cursor;

use ab_glyph::{Font, ScaleFont};
use eframe::egui::Color32;
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use interface::theme::{INTER_GRAS, INTER_NORMAL};
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point as KPoint, Rect, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font as KFont, TextDirection};
use krilla::{Data, Document};
use qrcode::{Color as QrColor, EcLevel, QrCode};

use crate::profil::export::polices::Polices;

/// Facteur de conversion px CSS (96 DPI) vers points PDF (72 DPI).
const PT_PAR_PX: f32 = 0.75;
const PX_PAR_MM: f32 = 96.0 / 25.4;

const PAGE_W: f32 = 210.0 * PX_PAR_MM;
const PAGE_H: f32 = 297.0 * PX_PAR_MM;
const MARGE_X: f32 = 12.7 * PX_PAR_MM;
const MARGE_Y: f32 = 11.6 * PX_PAR_MM;
const PAGE_DROITE: f32 = PAGE_W - MARGE_X;
const PAGE_BAS: f32 = PAGE_H - MARGE_Y;
const PAGE_UTILE: f32 = PAGE_DROITE - MARGE_X;

const INTERLIGNE: f32 = 1.21;
const ECART: f32 = 18.0;
const CARTE_W: f32 = 230.0;
const CARTE_H: f32 = 300.0;
const QR_PX: f32 = 19.05 * PX_PAR_MM;
const MAX_PAGES_PAR_FICHE: usize = 10;

const ENCRE: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1c);
const GRIS: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
const ATTENUE: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
const ORANGE: Color32 = Color32::from_rgb(0xe6, 0x51, 0x00);
const FILET: Color32 = Color32::from_rgb(0xc8, 0xc8, 0xc8);
const BLEU_LIEN: Color32 = Color32::from_rgb(0x1a, 0x56, 0xc4);

const TAB_TAILLE: f32 = 12.5;
const TAB_PAD_X: f32 = 6.0;
const TAB_PAD_Y: f32 = 6.0;
const TAB_HEAD_Y: f32 = 5.0;
const TITRE_SECTION_H: f32 = 14.0 * INTERLIGNE + 8.0;

/// Segment stylé du lieu affiché sous l'en-tête.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MorceauLieu {
    pub texte: String,
    pub gras: bool,
}

/// Données complètes d'une fiche d'objet SIG prête pour la mise en page PDF.
#[derive(Clone)]
pub struct FicheObjetPdf {
    pub nom_objet: String,
    pub sous_titre: String,
    pub date_edition: String,
    pub lieu: Vec<MorceauLieu>,
    pub position_texte: String,
    pub photo_jpeg: Vec<u8>,
    pub carte_jpeg: Option<Vec<u8>>,
    pub nom_fond: String,
    pub attributs: Vec<(String, String)>,
    pub methode_precision: Vec<String>,
    pub photo_id: String,
    pub legende_photo: String,
    pub instance: String,
    pub lien_photo: String,
}

/// Encode une image RGB8 (`largeur × hauteur × 3`) en JPEG qualité 90.
pub fn encoder_jpeg_rgb(largeur: u32, hauteur: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    let mut sortie = Vec::new();
    let mut encodeur = JpegEncoder::new_with_quality(Cursor::new(&mut sortie), 90);
    encodeur
        .encode(rgb, largeur, hauteur, ExtendedColorType::Rgb8)
        .map_err(|e| format!("encodage JPEG impossible : {e}"))?;
    Ok(sortie)
}

/// Génère un document PDF A4 portrait contenant une fiche par objet (et ses pages de suite éventuelles).
pub fn encoder_fiches_pdf(
    fiches: &[FicheObjetPdf],
    titre_document: &str,
) -> Result<Vec<u8>, String> {
    if fiches.is_empty() {
        return Err("aucune fiche à générer".to_owned());
    }
    let polices = Polices::charger()?;
    let k_normal = KFont::new(Data::from(INTER_NORMAL), 0)
        .ok_or_else(|| "police PDF normale illisible".to_owned())?;
    let k_gras = KFont::new(Data::from(INTER_GRAS), 0)
        .ok_or_else(|| "police PDF grasse illisible".to_owned())?;

    let mut document = Document::new();
    document.set_metadata(
        Metadata::new()
            .title(nettoyer(titre_document))
            .creator("Visura".to_owned()),
    );

    for fiche in fiches {
        dessiner_fiche(&mut document, polices, &k_normal, &k_gras, fiche)?;
    }

    document
        .finish()
        .map_err(|e| format!("génération PDF impossible : {e:?}"))
}

#[derive(Clone)]
struct SegmentTexte {
    texte: String,
    gras: bool,
    couleur: Color32,
}

#[derive(Clone)]
struct SegmentMesure {
    texte: String,
    gras: bool,
    couleur: Color32,
    largeur: f32,
}

#[derive(Clone)]
enum ContenuSection {
    Tableau { lignes: Vec<(String, String)> },
    Liste(Vec<String>),
}

#[derive(Clone)]
struct Section {
    titre: String,
    suite: bool,
    contenu: ContenuSection,
}

struct MiseEnPageTableau {
    largeurs: [f32; 2],
    hauteur_entete: f32,
    lignes: Vec<LigneTableauMesuree>,
}

struct LigneTableauMesuree {
    cellules: [Vec<String>; 2],
    hauteur: f32,
}

enum MesureSection {
    Tableau {
        entete: f32,
        hauteurs: Vec<f32>,
        mise_en_page: MiseEnPageTableau,
    },
    Liste {
        entete: f32,
        hauteurs: Vec<f32>,
        lignes: Vec<Vec<String>>,
    },
}

impl MesureSection {
    fn entete(&self) -> f32 {
        match self {
            Self::Tableau { entete, .. } | Self::Liste { entete, .. } => *entete,
        }
    }

    fn hauteurs(&self) -> &[f32] {
        match self {
            Self::Tableau { hauteurs, .. } | Self::Liste { hauteurs, .. } => hauteurs,
        }
    }
}

struct SectionPlacee {
    section: Section,
    debut: usize,
    fin: usize,
}

struct PiedDePage {
    hauteur: f32,
    lignes_info: Vec<Vec<SegmentMesure>>,
    lignes_lien: Vec<String>,
    qr: Option<QrCode>,
    hauteur_contenu: f32,
    hauteur_texte: f32,
}

fn nettoyer(s: &str) -> String {
    s.replace('\r', "")
}

fn taille_a4() -> PageSettings {
    PageSettings::from_wh(PAGE_W * PT_PAR_PX, PAGE_H * PT_PAR_PX).expect("format A4 valide")
}

fn largeur_texte(polices: &Polices, texte: &str, taille_px: f32, gras: bool) -> f32 {
    // Polices::largeur mesure à taille_pt * 0.75 ; passer taille_px donne directement la largeur en px CSS.
    polices.largeur(texte, taille_px, gras)
}

fn ligne_de_base(
    polices: &Polices,
    haut_px: f32,
    taille_px: f32,
    gras: bool,
    hauteur_ligne_px: f32,
) -> f32 {
    let scaled = polices
        .font(gras)
        .as_scaled(polices.echelle(taille_px, gras));
    let hauteur_texte = taille_px * INTERLIGNE;
    haut_px + (hauteur_ligne_px - hauteur_texte) * 0.5 + scaled.ascent()
}

#[allow(clippy::too_many_arguments)]
fn dessiner_texte(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    texte: &str,
    x_px: f32,
    haut_px: f32,
    taille_px: f32,
    gras: bool,
    couleur: Color32,
    align_droite: bool,
    align_centre: bool,
    hauteur_ligne_px: f32,
) {
    if texte.is_empty() {
        return;
    }
    let w = if align_droite {
        largeur_texte(polices, texte, taille_px, gras)
    } else if align_centre {
        largeur_texte(polices, texte, taille_px, gras) * 0.5
    } else {
        0.0
    };
    let y_base = ligne_de_base(polices, haut_px, taille_px, gras, hauteur_ligne_px);
    let font = if gras { k_gras } else { k_normal };
    surface.set_fill(remplissage(couleur));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy((x_px - w) * PT_PAR_PX, y_base * PT_PAR_PX),
        font.clone(),
        taille_px * PT_PAR_PX,
        texte,
        false,
        TextDirection::Auto,
    );
}

fn remplir_rect(
    surface: &mut Surface,
    x_px: f32,
    y_px: f32,
    w_px: f32,
    h_px: f32,
    couleur: Color32,
) {
    let Some(rect) = Rect::from_xywh(
        x_px * PT_PAR_PX,
        y_px * PT_PAR_PX,
        w_px.max(0.0) * PT_PAR_PX,
        h_px.max(0.0) * PT_PAR_PX,
    ) else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.push_rect(rect);
    if let Some(path) = pb.finish() {
        surface.set_fill(remplissage(couleur));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
}

fn chemin_rect_arrondi(
    x_pt: f32,
    y_pt: f32,
    w_pt: f32,
    h_pt: f32,
    r_pt: f32,
) -> Option<krilla::geom::Path> {
    if w_pt <= 0.0 || h_pt <= 0.0 {
        return None;
    }
    let r = r_pt.min(w_pt * 0.5).min(h_pt * 0.5);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x_pt + r, y_pt);
    pb.line_to(x_pt + w_pt - r, y_pt);
    pb.cubic_to(
        x_pt + w_pt - r + k,
        y_pt,
        x_pt + w_pt,
        y_pt + r - k,
        x_pt + w_pt,
        y_pt + r,
    );
    pb.line_to(x_pt + w_pt, y_pt + h_pt - r);
    pb.cubic_to(
        x_pt + w_pt,
        y_pt + h_pt - r + k,
        x_pt + w_pt - r + k,
        y_pt + h_pt,
        x_pt + w_pt - r,
        y_pt + h_pt,
    );
    pb.line_to(x_pt + r, y_pt + h_pt);
    pb.cubic_to(
        x_pt + r - k,
        y_pt + h_pt,
        x_pt,
        y_pt + h_pt - r + k,
        x_pt,
        y_pt + h_pt - r,
    );
    pb.line_to(x_pt, y_pt + r);
    pb.cubic_to(x_pt, y_pt + r - k, x_pt + r - k, y_pt, x_pt + r, y_pt);
    pb.close();
    pb.finish()
}

fn dessiner_image_jpeg(
    surface: &mut Surface,
    octets_jpeg: &[u8],
    x_px: f32,
    y_px: f32,
    w_px: f32,
    h_px: f32,
) -> Result<(), String> {
    let img = Image::from_jpeg(Data::from(octets_jpeg.to_vec()), true)
        .map_err(|e| format!("image JPEG invalide : {e}"))?;
    let (x_pt, y_pt, w_pt, h_pt) = (
        x_px * PT_PAR_PX,
        y_px * PT_PAR_PX,
        w_px * PT_PAR_PX,
        h_px * PT_PAR_PX,
    );
    let Some(clip) = chemin_rect_arrondi(x_pt, y_pt, w_pt, h_pt, 4.0 * PT_PAR_PX) else {
        return Ok(());
    };
    let Some(taille) = Size::from_wh(w_pt, h_pt) else {
        return Ok(());
    };
    surface.push_clip_path(&clip, &FillRule::NonZero);
    surface.push_transform(&Transform::from_translate(x_pt, y_pt));
    surface.draw_image(img, taille);
    surface.pop();
    surface.pop();
    Ok(())
}

fn decouper_mots_et_espaces(s: &str) -> Vec<String> {
    let mut morceaux = Vec::new();
    let mut courant = String::new();
    let mut dans_espace = false;
    for ch in s.chars() {
        let est_espace = ch.is_whitespace();
        if !courant.is_empty() && est_espace && !dans_espace {
            dans_espace = true;
            courant.push(ch);
        } else if !courant.is_empty() && !est_espace && dans_espace {
            morceaux.push(std::mem::take(&mut courant));
            dans_espace = false;
            courant.push(ch);
        } else {
            if courant.is_empty() {
                dans_espace = est_espace;
            }
            courant.push(ch);
        }
    }
    if !courant.is_empty() {
        morceaux.push(courant);
    }
    morceaux
}

fn enrouler_texte(
    polices: &Polices,
    s: &str,
    largeur_max_px: f32,
    taille_px: f32,
    gras: bool,
    couper_partout: bool,
) -> Vec<String> {
    let mut lignes = Vec::new();
    for paragraphe in nettoyer(s).split('\n') {
        let mut ligne = String::new();
        let mots: Vec<String> = if couper_partout {
            paragraphe.chars().map(|c| c.to_string()).collect()
        } else {
            decouper_mots_et_espaces(paragraphe)
        };
        if mots.is_empty() {
            lignes.push(String::new());
            continue;
        }
        for mot in mots {
            let mut essai = ligne.clone();
            essai.push_str(&mot);
            if !ligne.is_empty()
                && largeur_texte(polices, essai.trim_end(), taille_px, gras) > largeur_max_px
            {
                lignes.push(ligne.trim_end().to_owned());
                ligne.clear();
            }
            if !couper_partout
                && largeur_texte(polices, mot.trim_end(), taille_px, gras) > largeur_max_px
            {
                for ch in mot.chars() {
                    let mut essai_ch = ligne.clone();
                    essai_ch.push(ch);
                    if !ligne.is_empty()
                        && largeur_texte(polices, &essai_ch, taille_px, gras) > largeur_max_px
                    {
                        lignes.push(ligne.trim_end().to_owned());
                        ligne.clear();
                    }
                    ligne.push(ch);
                }
            } else {
                ligne.push_str(&mot);
            }
        }
        lignes.push(ligne.trim_end().to_owned());
    }
    lignes
}

fn enrouler_segments(
    polices: &Polices,
    segments: &[SegmentTexte],
    largeur_max_px: f32,
    taille_px: f32,
) -> Vec<Vec<SegmentMesure>> {
    let mut lignes: Vec<Vec<SegmentMesure>> = vec![Vec::new()];
    let mut utilisee = 0.0_f32;
    for seg in segments {
        for mot in decouper_mots_et_espaces(&nettoyer(&seg.texte)) {
            let w = largeur_texte(polices, &mot, taille_px, seg.gras);
            let visible = largeur_texte(polices, mot.trim_end(), taille_px, seg.gras);
            if utilisee + visible > largeur_max_px && !lignes.last().is_some_and(Vec::is_empty) {
                lignes.push(Vec::new());
                utilisee = 0.0;
            }
            if let Some(derniere) = lignes.last_mut() {
                derniere.push(SegmentMesure {
                    texte: mot,
                    gras: seg.gras,
                    couleur: seg.couleur,
                    largeur: w,
                });
            }
            utilisee += w;
        }
    }
    lignes
}

#[allow(clippy::too_many_arguments)]
fn dessiner_ligne_segments(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    ligne: &[SegmentMesure],
    mut x_px: f32,
    haut_px: f32,
    taille_px: f32,
    hauteur_ligne_px: f32,
) {
    for piece in ligne {
        dessiner_texte(
            surface,
            polices,
            k_normal,
            k_gras,
            &piece.texte,
            x_px,
            haut_px,
            taille_px,
            piece.gras,
            piece.couleur,
            false,
            false,
            hauteur_ligne_px,
        );
        x_px += piece.largeur;
    }
}

fn dessiner_entete(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    sous_titre: &str,
    date: &str,
    suite: bool,
) -> f32 {
    let haut = MARGE_Y;
    let h1 = 26.0 * INTERLIGNE;
    let sub = 15.0 * INTERLIGNE;
    let inner = h1 + 4.0 + sub;
    dessiner_texte(
        surface,
        polices,
        k_normal,
        k_gras,
        "Visura",
        MARGE_X,
        haut,
        26.0,
        true,
        ENCRE,
        false,
        false,
        26.0 * INTERLIGNE,
    );
    let st = if suite {
        format!("{} (suite)", nettoyer(sous_titre))
    } else {
        nettoyer(sous_titre)
    };
    dessiner_texte(
        surface,
        polices,
        k_normal,
        k_gras,
        &st,
        MARGE_X,
        haut + h1 + 4.0,
        15.0,
        false,
        GRIS,
        false,
        false,
        15.0 * INTERLIGNE,
    );
    dessiner_texte(
        surface,
        polices,
        k_normal,
        k_gras,
        &nettoyer(date),
        PAGE_DROITE,
        haut + (inner - 14.0 * INTERLIGNE) * 0.5,
        14.0,
        false,
        ENCRE,
        true,
        false,
        14.0 * INTERLIGNE,
    );
    remplir_rect(
        surface,
        MARGE_X,
        haut + inner + 12.0,
        PAGE_UTILE,
        3.0,
        ORANGE,
    );
    haut + inner + 12.0 + 3.0 + ECART
}

/// Répartition des largeurs de colonnes dans `total` (`columnWidths` de `fiche-pdf.js`),
/// sans largeur négative ni division par zéro.
pub(crate) fn largeurs_colonnes(
    naturelles: [f32; 2],
    plus_longs: [f32; 2],
    fixes: [bool; 2],
    total: f32,
) -> [f32; 2] {
    let somme_fixes: f32 = (0..2)
        .map(|i| if fixes[i] { naturelles[i] } else { 0.0 })
        .sum();
    let flex_nat: f32 = (0..2)
        .map(|i| if !fixes[i] { naturelles[i] } else { 0.0 })
        .sum();
    let flex_min: f32 = (0..2)
        .map(|i| if !fixes[i] { plus_longs[i] } else { 0.0 })
        .sum();
    let nb_flex = fixes.iter().filter(|&&f| !f).count();

    if somme_fixes > total {
        let besoin = somme_fixes + flex_min;
        let echelle = if besoin > 0.0 { total / besoin } else { 0.0 };
        return [
            if fixes[0] {
                naturelles[0] * echelle
            } else {
                plus_longs[0] * echelle
            },
            if fixes[1] {
                naturelles[1] * echelle
            } else {
                plus_longs[1] * echelle
            },
        ];
    }

    let libre = (total - somme_fixes).max(0.0);
    let mut sortie = [0.0_f32; 2];
    for i in 0..2 {
        sortie[i] = if fixes[i] {
            naturelles[i]
        } else if nb_flex == 0 || libre == 0.0 {
            0.0
        } else if flex_nat <= libre {
            if flex_nat > 0.0 {
                naturelles[i] * libre / flex_nat
            } else {
                libre / nb_flex as f32
            }
        } else if libre >= flex_min {
            if flex_nat > flex_min {
                plus_longs[i]
                    + (libre - flex_min) * (naturelles[i] - plus_longs[i]) / (flex_nat - flex_min)
            } else {
                plus_longs[i]
            }
        } else if flex_min > 0.0 {
            plus_longs[i] * libre / flex_min
        } else {
            libre / nb_flex as f32
        };
    }
    sortie
}

fn mettre_en_page_tableau(
    polices: &Polices,
    lignes: &[(String, String)],
    total_px: f32,
) -> MiseEnPageTableau {
    let pad = 2.0 * TAB_PAD_X;
    let titres = ["Champ", "Valeur"];
    let mut naturelles = [0.0_f32; 2];
    let mut plus_longs = [0.0_f32; 2];

    for col in 0..2 {
        let mut w = largeur_texte(polices, titres[col], TAB_TAILLE, false);
        let mut mot_max = 0.0_f32;
        let gras = col == 0;
        for ligne in lignes {
            let val = if col == 0 { &ligne.0 } else { &ligne.1 };
            let propre = nettoyer(val);
            for part in propre.split('\n') {
                w = w.max(largeur_texte(polices, part, TAB_TAILLE, gras));
            }
            for mot in propre.split_whitespace() {
                mot_max = mot_max.max(largeur_texte(polices, mot, TAB_TAILLE, gras));
            }
        }
        naturelles[col] = w + pad;
        plus_longs[col] = naturelles[col].min(mot_max + pad);
    }

    let fixes = [naturelles[0] <= 0.45 * total_px, false];
    let largeurs = largeurs_colonnes(naturelles, plus_longs, fixes, total_px);
    let hauteur_ligne = TAB_TAILLE * INTERLIGNE;

    let lignes_mesurees = lignes
        .iter()
        .map(|(k, v)| {
            let c0 = enrouler_texte(
                polices,
                k,
                (largeurs[0] - pad).max(12.0),
                TAB_TAILLE,
                true,
                false,
            );
            let c1 = enrouler_texte(
                polices,
                v,
                (largeurs[1] - pad).max(12.0),
                TAB_TAILLE,
                false,
                false,
            );
            let nb = c0.len().max(c1.len()).max(1);
            LigneTableauMesuree {
                cellules: [c0, c1],
                hauteur: 2.0 * TAB_PAD_Y + nb as f32 * hauteur_ligne + 1.0,
            }
        })
        .collect();

    MiseEnPageTableau {
        largeurs,
        hauteur_entete: TAB_HEAD_Y + hauteur_ligne + TAB_HEAD_Y + 1.5,
        lignes: lignes_mesurees,
    }
}

fn mesurer_section(polices: &Polices, section: &Section, largeur_px: f32) -> MesureSection {
    match &section.contenu {
        ContenuSection::Tableau { lignes } => {
            let mise_en_page = mettre_en_page_tableau(polices, lignes, largeur_px);
            let hauteurs = mise_en_page.lignes.iter().map(|l| l.hauteur).collect();
            MesureSection::Tableau {
                entete: TITRE_SECTION_H + mise_en_page.hauteur_entete,
                hauteurs,
                mise_en_page,
            }
        }
        ContenuSection::Liste(items) => {
            let lignes: Vec<Vec<String>> = items
                .iter()
                .map(|it| {
                    enrouler_texte(
                        polices,
                        it,
                        (largeur_px - 18.0).max(20.0),
                        12.0,
                        false,
                        false,
                    )
                })
                .collect();
            let hauteurs = lignes
                .iter()
                .map(|l| l.len().max(1) as f32 * 18.0)
                .collect();
            MesureSection::Liste {
                entete: TITRE_SECTION_H,
                hauteurs,
                lignes,
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dessiner_section(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    section: &Section,
    mesure: &MesureSection,
    debut: usize,
    fin: usize,
    x_px: f32,
    mut y_px: f32,
) -> f32 {
    let titre = if section.suite {
        format!("{} (suite)", section.titre)
    } else {
        section.titre.clone()
    };
    dessiner_texte(
        surface,
        polices,
        k_normal,
        k_gras,
        &titre.to_uppercase(),
        x_px,
        y_px,
        14.0,
        true,
        ORANGE,
        false,
        false,
        14.0 * INTERLIGNE,
    );
    y_px += TITRE_SECTION_H;

    match mesure {
        MesureSection::Tableau { mise_en_page, .. } => {
            let total = mise_en_page.largeurs[0] + mise_en_page.largeurs[1];
            let hauteur_ligne = TAB_TAILLE * INTERLIGNE;
            let mut gauche = x_px;
            for (col, titre_col) in ["Champ", "Valeur"].iter().enumerate() {
                dessiner_texte(
                    surface,
                    polices,
                    k_normal,
                    k_gras,
                    titre_col,
                    gauche + TAB_PAD_X,
                    y_px + TAB_HEAD_Y,
                    TAB_TAILLE,
                    false,
                    ENCRE,
                    false,
                    false,
                    hauteur_ligne,
                );
                gauche += mise_en_page.largeurs[col];
            }
            y_px += mise_en_page.hauteur_entete;
            remplir_rect(surface, x_px, y_px - 1.5, total, 1.5, ENCRE);

            for ligne in &mise_en_page.lignes[debut..fin] {
                let mut gauche = x_px;
                for col in 0..2 {
                    let gras = col == 0;
                    for (k, txt) in ligne.cellules[col].iter().enumerate() {
                        dessiner_texte(
                            surface,
                            polices,
                            k_normal,
                            k_gras,
                            txt,
                            gauche + TAB_PAD_X,
                            y_px + TAB_PAD_Y + k as f32 * hauteur_ligne,
                            TAB_TAILLE,
                            gras,
                            ENCRE,
                            false,
                            false,
                            hauteur_ligne,
                        );
                    }
                    gauche += mise_en_page.largeurs[col];
                }
                remplir_rect(surface, x_px, y_px + ligne.hauteur - 1.0, total, 1.0, FILET);
                y_px += ligne.hauteur;
            }
            y_px
        }
        MesureSection::Liste { lignes, .. } => {
            for item in &lignes[debut..fin] {
                let mut pb = PathBuilder::new();
                ajouter_cercle(
                    &mut pb,
                    (x_px + 8.0) * PT_PAR_PX,
                    (y_px + 9.0) * PT_PAR_PX,
                    1.6 * PT_PAR_PX,
                );
                if let Some(path) = pb.finish() {
                    surface.set_fill(remplissage(ENCRE));
                    surface.set_stroke(None);
                    surface.draw_path(&path);
                }
                for (k, txt) in item.iter().enumerate() {
                    dessiner_texte(
                        surface,
                        polices,
                        k_normal,
                        k_gras,
                        txt,
                        x_px + 18.0,
                        y_px + k as f32 * 18.0,
                        12.0,
                        false,
                        ENCRE,
                        false,
                        false,
                        18.0,
                    );
                }
                y_px += item.len().max(1) as f32 * 18.0;
            }
            y_px
        }
    }
}

fn repartir_sections(
    polices: &Polices,
    sections: &[Section],
    largeur_px: f32,
    disponible_px: f32,
) -> (Vec<SectionPlacee>, Vec<Section>) {
    let mut placees = Vec::new();
    let mut reste = Vec::new();
    let mut utilisee = 0.0_f32;

    for (i, section) in sections.iter().enumerate() {
        let m = mesurer_section(polices, section, largeur_px);
        let ecart = if placees.is_empty() { 0.0 } else { 16.0 };
        let hauteurs = m.hauteurs();
        let n = hauteurs.len();
        let total = m.entete() + hauteurs.iter().sum::<f32>();
        if utilisee + ecart + total <= disponible_px {
            placees.push(SectionPlacee {
                section: section.clone(),
                debut: 0,
                fin: n,
            });
            utilisee += ecart + total;
            continue;
        }
        let mut gardees = 0usize;
        let mut h = utilisee + ecart + m.entete();
        while gardees < n && h + hauteurs[gardees] <= disponible_px {
            h += hauteurs[gardees];
            gardees += 1;
        }
        if n.saturating_sub(gardees) == 1 {
            gardees = gardees.saturating_sub(1);
        }
        if gardees < 2 {
            gardees = if placees.is_empty() { n.min(2) } else { 0 };
        }
        if gardees == n {
            placees.push(SectionPlacee {
                section: section.clone(),
                debut: 0,
                fin: n,
            });
            utilisee += ecart + total;
            continue;
        }
        if gardees > 0 {
            placees.push(SectionPlacee {
                section: section.clone(),
                debut: 0,
                fin: gardees,
            });
            let contenu_suite = match &section.contenu {
                ContenuSection::Tableau { lignes } => ContenuSection::Tableau {
                    lignes: lignes[gardees..].to_vec(),
                },
                ContenuSection::Liste(items) => ContenuSection::Liste(items[gardees..].to_vec()),
            };
            reste.push(Section {
                titre: section.titre.clone(),
                suite: true,
                contenu: contenu_suite,
            });
        } else {
            reste.push(section.clone());
        }
        reste.extend(sections[i + 1..].iter().cloned());
        break;
    }

    (placees, reste)
}

fn preparer_pied(polices: &Polices, fiche: &FicheObjetPdf) -> PiedDePage {
    let qr = QrCode::with_error_correction_level(fiche.lien_photo.as_bytes(), EcLevel::M).ok();
    let utile = PAGE_UTILE - if qr.is_some() { QR_PX + 16.0 } else { 0.0 };
    let taille = 11.5_f32;
    let hauteur_ligne = taille * INTERLIGNE;

    let texte_fin = if fiche.legende_photo.is_empty() {
        format!(" · instance {}", fiche.instance)
    } else {
        format!(" · {} · instance {}", fiche.legende_photo, fiche.instance)
    };
    let info_segments = [
        SegmentTexte {
            texte: "Photo ".to_owned(),
            gras: false,
            couleur: GRIS,
        },
        SegmentTexte {
            texte: fiche.photo_id.clone(),
            gras: true,
            couleur: ENCRE,
        },
        SegmentTexte {
            texte: texte_fin,
            gras: false,
            couleur: GRIS,
        },
    ];
    let lignes_info = enrouler_segments(polices, &info_segments, utile, taille);
    let lignes_lien = enrouler_texte(polices, &fiche.lien_photo, utile, taille, false, true);
    let hauteur_texte = (lignes_info.len() + lignes_lien.len()) as f32 * hauteur_ligne + 3.0;
    let hauteur_contenu = hauteur_texte.max(if qr.is_some() { QR_PX } else { 0.0 });
    PiedDePage {
        hauteur: 1.0 + 10.0 + hauteur_contenu,
        lignes_info,
        lignes_lien,
        qr,
        hauteur_contenu,
        hauteur_texte,
    }
}

fn dessiner_pied_surface(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    pied: &PiedDePage,
    haut_px: f32,
) -> Vec<Rect> {
    let taille = 11.5_f32;
    let hauteur_ligne = taille * INTERLIGNE;
    let mut rectangles_liens = Vec::new();

    remplir_rect(surface, MARGE_X, haut_px, PAGE_UTILE, 1.0, FILET);
    let mut y = haut_px + 11.0 + (pied.hauteur_contenu - pied.hauteur_texte) * 0.5;
    for ligne in &pied.lignes_info {
        dessiner_ligne_segments(
            surface,
            polices,
            k_normal,
            k_gras,
            ligne,
            MARGE_X,
            y,
            taille,
            hauteur_ligne,
        );
        y += hauteur_ligne;
    }
    y += 3.0;
    for ligne in &pied.lignes_lien {
        dessiner_texte(
            surface,
            polices,
            k_normal,
            k_gras,
            ligne,
            MARGE_X,
            y,
            taille,
            false,
            BLEU_LIEN,
            false,
            false,
            hauteur_ligne,
        );
        if !ligne.is_empty() {
            let w = largeur_texte(polices, ligne, taille, false);
            if let Some(rect) = Rect::from_xywh(
                MARGE_X * PT_PAR_PX,
                y * PT_PAR_PX,
                w * PT_PAR_PX,
                hauteur_ligne * PT_PAR_PX,
            ) {
                rectangles_liens.push(rect);
            }
        }
        y += hauteur_ligne;
    }

    if let Some(qr) = &pied.qr {
        let x_qr = (PAGE_DROITE - QR_PX) * PT_PAR_PX;
        let y_qr = (haut_px + 11.0 + (pied.hauteur_contenu - QR_PX) * 0.5) * PT_PAR_PX;
        let cote_pt = QR_PX * PT_PAR_PX;
        let n = qr.width();
        if n > 0 {
            let pas = cote_pt / n as f32;
            let mut pb = PathBuilder::new();
            for row in 0..n {
                for col in 0..n {
                    if qr[(col, row)] == QrColor::Dark
                        && let Some(rect) = Rect::from_xywh(
                            x_qr + col as f32 * pas,
                            y_qr + row as f32 * pas,
                            pas,
                            pas,
                        )
                    {
                        pb.push_rect(rect);
                    }
                }
            }
            if let Some(path) = pb.finish() {
                surface.set_fill(remplissage(ENCRE));
                surface.set_stroke(None);
                surface.draw_path(&path);
            }
        }
    }

    rectangles_liens
}

fn dessiner_carte(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    fiche: &FicheObjetPdf,
    haut_px: f32,
    disponible_px: f32,
) -> Result<(), String> {
    let x = PAGE_DROITE - CARTE_W;
    let legende = format!("Fond de carte {}", fiche.nom_fond);
    let lignes_legende = enrouler_texte(polices, &legende, CARTE_W, 12.0, false, false);
    let hauteur_legende = 5.0 + lignes_legende.len() as f32 * 12.0 * INTERLIGNE;
    let y = haut_px + ((disponible_px - CARTE_H - hauteur_legende) * 0.5).max(0.0);

    if let Some(carte_jpeg) = &fiche.carte_jpeg {
        dessiner_image_jpeg(surface, carte_jpeg, x, y, CARTE_W, CARTE_H)?;
    } else if let Some(path) = chemin_rect_arrondi(
        x * PT_PAR_PX,
        y * PT_PAR_PX,
        CARTE_W * PT_PAR_PX,
        CARTE_H * PT_PAR_PX,
        4.0 * PT_PAR_PX,
    ) {
        surface.set_fill(None);
        surface.set_stroke(Some(Stroke {
            paint: rgb::Color::new(0x88, 0x88, 0x88).into(),
            width: 1.5 * PT_PAR_PX,
            dash: Some(StrokeDash {
                array: vec![3.0 * PT_PAR_PX, 3.0 * PT_PAR_PX],
                offset: 0.0,
            }),
            ..Stroke::default()
        }));
        surface.draw_path(&path);
        let msg = enrouler_texte(
            polices,
            "Mini-carte indisponible (carte détachée ou repliée)",
            CARTE_W - 16.0,
            12.0,
            false,
            false,
        );
        let h_msg = msg.len() as f32 * 12.0 * INTERLIGNE;
        for (k, l) in msg.iter().enumerate() {
            dessiner_texte(
                surface,
                polices,
                k_normal,
                k_gras,
                l,
                x + CARTE_W * 0.5,
                y + (CARTE_H - h_msg) * 0.5 + k as f32 * 12.0 * INTERLIGNE,
                12.0,
                false,
                ATTENUE,
                false,
                true,
                12.0 * INTERLIGNE,
            );
        }
    }

    for (k, l) in lignes_legende.iter().enumerate() {
        dessiner_texte(
            surface,
            polices,
            k_normal,
            k_gras,
            l,
            x + CARTE_W * 0.5,
            y + CARTE_H + 5.0 + k as f32 * 12.0 * INTERLIGNE,
            12.0,
            false,
            ATTENUE,
            false,
            true,
            12.0 * INTERLIGNE,
        );
    }
    Ok(())
}

fn dessiner_fiche(
    document: &mut Document,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    fiche: &FicheObjetPdf,
) -> Result<(), String> {
    let mut sections = vec![Section {
        titre: "Attributs".to_owned(),
        suite: false,
        contenu: ContenuSection::Tableau {
            lignes: fiche.attributs.clone(),
        },
    }];
    if !fiche.methode_precision.is_empty() {
        sections.push(Section {
            titre: "Méthode et précision".to_owned(),
            suite: false,
            contenu: ContenuSection::Liste(fiche.methode_precision.clone()),
        });
    }

    let pied = preparer_pied(polices, fiche);
    let mut page1 = document.start_page_with(taille_a4());
    let mut reste;
    let rectangles_liens;
    {
        let mut surface = page1.surface();
        let mut y = dessiner_entete(
            &mut surface,
            polices,
            k_normal,
            k_gras,
            &fiche.sous_titre,
            &fiche.date_edition,
            false,
        );

        let segments_lieu: Vec<SegmentTexte> = fiche
            .lieu
            .iter()
            .map(|m| SegmentTexte {
                texte: m.texte.clone(),
                gras: m.gras,
                couleur: ENCRE,
            })
            .collect();
        let lignes_lieu = enrouler_segments(polices, &segments_lieu, PAGE_UTILE, 16.0);
        for (k, l) in lignes_lieu.iter().enumerate() {
            dessiner_ligne_segments(
                &mut surface,
                polices,
                k_normal,
                k_gras,
                l,
                MARGE_X,
                y + k as f32 * 16.0 * INTERLIGNE,
                16.0,
                16.0 * INTERLIGNE,
            );
        }
        y += lignes_lieu.len().max(1) as f32 * 16.0 * INTERLIGNE + 3.0;
        dessiner_texte(
            &mut surface,
            polices,
            k_normal,
            k_gras,
            &nettoyer(&fiche.position_texte),
            MARGE_X,
            y,
            13.0,
            false,
            GRIS,
            false,
            false,
            13.0 * INTERLIGNE,
        );
        y += 13.0 * INTERLIGNE + ECART;

        let photo_h = PAGE_UTILE * 356.0 / 698.0;
        dessiner_image_jpeg(
            &mut surface,
            &fiche.photo_jpeg,
            MARGE_X,
            y,
            PAGE_UTILE,
            photo_h,
        )?;
        y += photo_h + ECART;

        let bas = PAGE_BAS - pied.hauteur - ECART;
        let largeur_gauche = PAGE_UTILE - CARTE_W - 24.0;
        let (placees, r) =
            repartir_sections(polices, &sections, largeur_gauche, (bas - y).max(60.0));
        reste = r;
        dessiner_carte(&mut surface, polices, k_normal, k_gras, fiche, y, bas - y)?;

        let mut at = y;
        for part in &placees {
            let m = mesurer_section(polices, &part.section, largeur_gauche);
            at = dessiner_section(
                &mut surface,
                polices,
                k_normal,
                k_gras,
                &part.section,
                &m,
                part.debut,
                part.fin,
                MARGE_X,
                at,
            ) + 16.0;
        }
        rectangles_liens = dessiner_pied_surface(
            &mut surface,
            polices,
            k_normal,
            k_gras,
            &pied,
            PAGE_BAS - pied.hauteur,
        );
        surface.finish();
    }
    for rect in rectangles_liens {
        page1.add_annotation(Annotation::new_link(
            LinkAnnotation::new(
                rect,
                Target::Action(Action::Link(LinkAction::new(fiche.lien_photo.clone()))),
            ),
            None,
        ));
    }
    page1.finish();

    let mut nb_pages = 1usize;
    while !reste.is_empty() && nb_pages < MAX_PAGES_PAR_FICHE {
        nb_pages += 1;
        let mut page = document.start_page_with(taille_a4());
        let mut surface = page.surface();
        let top = dessiner_entete(
            &mut surface,
            polices,
            k_normal,
            k_gras,
            &fiche.sous_titre,
            &fiche.date_edition,
            true,
        );
        let (placees, r) = repartir_sections(polices, &reste, PAGE_UTILE, PAGE_BAS - top);
        reste = r;
        let mut at = top;
        for part in &placees {
            let m = mesurer_section(polices, &part.section, PAGE_UTILE);
            at = dessiner_section(
                &mut surface,
                polices,
                k_normal,
                k_gras,
                &part.section,
                &m,
                part.debut,
                part.fin,
                MARGE_X,
                at,
            ) + 16.0;
        }
        surface.finish();
        page.finish();
    }

    Ok(())
}

fn ajouter_cercle(pb: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
    let k = r * 0.552_284_8;
    pb.move_to(cx + r, cy);
    pb.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
    pb.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
    pb.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
    pb.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
    pb.close();
}

fn remplissage(c: Color32) -> Option<Fill> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Some(Fill {
        paint: rgb::Color::new(r, g, b).into(),
        opacity: NormalizedF32::new(f32::from(a) / 255.0).unwrap_or(NormalizedF32::ONE),
        rule: FillRule::NonZero,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "7af95369-e007-4f15-b189-a908a82a78c7";

    fn jpeg_factice(w: u32, h: u32) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        let b = if w > h { 90_u8 } else { 200_u8 };
        for y in 0..h {
            let g = ((y * 255) / h.max(1)) as u8;
            for x in 0..w {
                let r = ((x * 255) / w.max(1)) as u8;
                rgb.extend_from_slice(&[r, g, b]);
            }
        }
        encoder_jpeg_rgb(w, h, &rgb).expect("JPEG factice")
    }

    fn fiche_exemple(nb_attributs: usize, avec_carte: bool) -> FicheObjetPdf {
        let attributs = (0..nb_attributs)
            .map(|i| {
                (
                    format!("Champ_{i}"),
                    format!("Valeur de l'attribut numéro {i}"),
                )
            })
            .collect();
        FicheObjetPdf {
            nom_objet: "P-12".to_owned(),
            sous_titre: "Fiche d'objet — Panneaux, objet P-12".to_owned(),
            date_edition: "21/12/2026 · 21:00".to_owned(),
            lieu: vec![
                MorceauLieu {
                    texte: "D974".to_owned(),
                    gras: true,
                },
                MorceauLieu {
                    texte: " – PR 12 +0150 – ".to_owned(),
                    gras: false,
                },
                MorceauLieu {
                    texte: "Beaune".to_owned(),
                    gras: true,
                },
            ],
            position_texte: "Objet P-12 : 47,02345° N · 4,83912° E".to_owned(),
            photo_jpeg: jpeg_factice(64, 32),
            carte_jpeg: avec_carte.then(|| jpeg_factice(46, 60)),
            nom_fond: "Photographies aériennes (IGN)".to_owned(),
            attributs,
            methode_precision: vec![
                "Position GPS : ± 0,10 m (RTK vérifié)".to_owned(),
                "Altitude au sol : LiDAR HD".to_owned(),
            ],
            photo_id: UUID.to_owned(),
            legende_photo: "CD21 · 21/12/2026 · Etalab 2.0".to_owned(),
            instance: "https://api.panoramax.xyz".to_owned(),
            lien_photo: format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}"),
        }
    }

    #[test]
    fn largeurs_colonnes_sans_negatif_ni_depassement() {
        let w = largeurs_colonnes([80.0, 200.0], [50.0, 90.0], [true, false], 300.0);
        assert!((w[0] - 80.0).abs() < 1e-4);
        assert!((w[1] - 220.0).abs() < 1e-4);

        let depasse = largeurs_colonnes([200.0, 200.0], [100.0, 120.0], [true, false], 240.0);
        assert!(depasse[0] > 0.0 && depasse[1] > 0.0);
        assert!((depasse[0] + depasse[1] - 240.0).abs() < 1e-3);

        let zero = largeurs_colonnes([0.0, 0.0], [0.0, 0.0], [false, false], 0.0);
        assert_eq!(zero, [0.0, 0.0]);
    }

    #[test]
    fn pdf_objet_unique_contient_uuid_lien_et_deux_images() {
        let pdf = encoder_fiches_pdf(&[fiche_exemple(4, true)], "Fiche P-12").expect("PDF");
        let texte = String::from_utf8_lossy(&pdf);
        assert!(texte.starts_with("%PDF-"));
        assert!(texte.contains("/Count 1"));
        assert!(texte.contains(&format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")));
        assert!(texte.contains("/Link") && texte.contains("/URI"));
        assert!(texte.contains("/XObject"));
        assert_eq!(texte.matches("/Subtype/Image").count(), 2);
        assert_eq!(texte.matches("/DCTDecode").count(), 2);
    }

    #[test]
    fn pdf_sans_mini_carte_contient_une_seule_image() {
        let pdf = encoder_fiches_pdf(&[fiche_exemple(4, false)], "Fiche P-12").expect("PDF");
        let texte = String::from_utf8_lossy(&pdf);
        assert!(texte.starts_with("%PDF-"));
        assert_eq!(texte.matches("/Subtype/Image").count(), 1);
        assert_eq!(texte.matches("/DCTDecode").count(), 1);
    }

    #[test]
    fn pdf_multi_pages_quand_beaucoup_d_attributs() {
        let pdf = encoder_fiches_pdf(&[fiche_exemple(45, false)], "Fiche longue").expect("PDF");
        let texte = String::from_utf8_lossy(&pdf);
        assert!(texte.starts_with("%PDF-"));
        assert!(!texte.contains("/Count 1\n"));
        assert!(!texte.contains("/Count 1 "));
    }

    #[test]
    fn pdf_plusieurs_objets_enchaine_les_fiches() {
        let pdf = encoder_fiches_pdf(
            &[fiche_exemple(3, true), fiche_exemple(3, false)],
            "Fiches de 2 objets",
        )
        .expect("PDF");
        let texte = String::from_utf8_lossy(&pdf);
        assert!(texte.starts_with("%PDF-"));
        assert!(texte.contains("/Count 2"));
    }

    #[test]
    fn pied_sans_legende_ne_double_pas_le_separateur() {
        let mut fiche = fiche_exemple(1, false);
        fiche.legende_photo.clear();
        let polices = Polices::charger().expect("polices");
        let pied = preparer_pied(polices, &fiche);
        let texte: String = pied
            .lignes_info
            .iter()
            .flat_map(|ligne| ligne.iter().map(|s| s.texte.as_str()))
            .collect();
        assert!(!texte.contains("·  ·"), "séparateur doublé : {texte}");
        assert!(texte.contains(&format!(" · instance {}", fiche.instance)));
    }
}
