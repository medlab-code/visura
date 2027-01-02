// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mise en page PDF A4 paysage des fiches d'objets SIG (modèle D1, style Trajecta aligné sur le
//! nouveau PDF des profils en travers) : en-tête à cartouche routier et QR code Panoramax, médias
//! côte à côte (photo 64 % / plan de situation 36 %), tableau d'attributs en 2 colonnes équilibrées
//! avec pagination automatique, bandeau « Méthode et précision » et pied de page sur une ligne.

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
use krilla::paint::{Fill, FillRule, Stroke};
use krilla::surface::Surface;
use krilla::text::{Font as KFont, TextDirection};
use krilla::{Data, Document};
use qrcode::{Color as QrColor, EcLevel, QrCode};

use crate::profil::export::polices::{Morceau, Polices, couper_en_lignes};

const PT_PAR_MM: f32 = 72.0 / 25.4;
/// A4 paysage : 297 × 210 mm.
const LARGEUR_A4: f32 = 297.0 * PT_PAR_MM;
const HAUTEUR_A4: f32 = 210.0 * PT_PAR_MM;
const MARGE_X: f32 = 10.5 * PT_PAR_MM;
const MARGE_Y: f32 = 9.0 * PT_PAR_MM;

// Palette exacte de la charte Trajecta (`profil/export/pdf.rs`).
const ENCRE: Color32 = Color32::from_rgb(0x18, 0x20, 0x28);
const TEXTE_2: Color32 = Color32::from_rgb(0x46, 0x52, 0x5e);
const TEXTE_3: Color32 = Color32::from_rgb(0x64, 0x72, 0x80);
const BORD: Color32 = Color32::from_rgb(0xc9, 0xd1, 0xd9);
const BORD_FORT: Color32 = Color32::from_rgb(0x8b, 0x98, 0xa5);
const BORD_LIGNE: Color32 = Color32::from_rgb(0xe3, 0xe7, 0xec);
const FOND_BLOC: Color32 = Color32::from_rgb(0xf4, 0xf6, 0xf8);
const FOND_ENTETE_TAB: Color32 = Color32::from_rgb(0xee, 0xf1, 0xf4);
const FOND_PAIR: Color32 = Color32::from_rgb(0xfa, 0xfb, 0xfc);
const FOND_CARTE_VIDE: Color32 = Color32::from_rgb(0xee, 0xf1, 0xea);
const BLEU: Color32 = Color32::from_rgb(0x1d, 0x5f, 0xd6);
const BLEU_FOND: Color32 = Color32::from_rgb(0xe8, 0xf0, 0xfe);
const BLEU_BORD: Color32 = Color32::from_rgb(0xb7, 0xcf, 0xf9);
const JAUNE_D: Color32 = Color32::from_rgb(0xff, 0xd6, 0x24);
const ROUGE_N: Color32 = Color32::from_rgb(0xc9, 0x2a, 0x2a);
const ORANGE_SIG: Color32 = Color32::from_rgb(0xd9, 0x5d, 0x11);

// Dimensions structurelles du modèle D1 (points PDF).
const HAUTEUR_ENTETE: f32 = 44.0;
const HAUTEUR_PIED: f32 = 12.0;
const ECART_COL: f32 = 10.0;
const ECART_BLOCS_V: f32 = 8.0;
const HAUTEUR_TITRE_BLOC: f32 = 11.5;
const HAUTEUR_BANDEAU_MEDIA: f32 = 13.0;
const HAUTEUR_IMAGE_MEDIA: f32 = 248.0;
const PART_PHOTO: f32 = 0.64;
const COTE_QR: f32 = 31.0;
const RAYON_CARTE: f32 = 3.0;
const MAX_PAGES_PAR_FICHE: usize = 100;

// Typographie du tableau d'attributs (points PDF).
const TAB_TAILLE: f32 = 6.9;
const TAB_INTERLIGNE: f32 = 8.7;
const TAB_ENTETE_H: f32 = 13.5;
const TAB_PAD_X: f32 = 5.5;
const TAB_PAD_Y: f32 = 2.9;
const TAB_PAD_Y_MAX: f32 = 4.6;
const PART_CLE_MIN: f32 = 0.20;
const PART_CLE_MAX: f32 = 0.36;

/// Données complètes d'une fiche d'objet SIG prête pour la mise en page PDF A4 paysage (D1).
#[derive(Clone)]
pub struct FicheObjetPdf {
    pub titre: String,
    pub nom_couche: String,
    pub nom_objet: String,
    pub voie: Option<String>,
    pub lieu_texte: String,
    pub coordonnees: String,
    pub date_edition: String,
    pub date_photo: Option<String>,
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

struct Ctx<'a> {
    polices: &'a Polices,
    k_normal: &'a KFont,
    k_gras: &'a KFont,
}

#[derive(Clone, Copy)]
struct Zone {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Zone {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

struct PiedDePage<'a> {
    photo_id: &'a str,
    rang_objet: usize,
    total_objets: usize,
    num_page: usize,
    nb_pages: usize,
}

struct TableauAttributs<'a> {
    lignes: &'a [LigneMesuree],
    total: usize,
    part_cle: f32,
    non_affiches: usize,
}

#[derive(Clone, Copy)]
struct StyleTexte {
    taille: f32,
    gras: bool,
    couleur: Color32,
}

impl StyleTexte {
    const fn new(taille: f32, gras: bool, couleur: Color32) -> Self {
        Self {
            taille,
            gras,
            couleur,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CartoucheStyle {
    fond: Color32,
    bord: Color32,
    texte: Color32,
}

struct LigneMesuree {
    cle: Vec<String>,
    valeur: Vec<String>,
    vide: bool,
    hauteur: f32,
}

struct PageAttributs {
    gauche: Vec<usize>,
    droite: Vec<usize>,
}

/// Encode une image RGB8 (`largeur × hauteur × 3`) en JPEG qualité 90.
#[cfg(test)]
pub fn encoder_jpeg_rgb(largeur: u32, hauteur: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    let mut sortie = Vec::new();
    let mut encodeur = JpegEncoder::new_with_quality(Cursor::new(&mut sortie), 90);
    encodeur
        .encode(rgb, largeur, hauteur, ExtendedColorType::Rgb8)
        .map_err(|e| format!("encodage JPEG impossible : {e}"))?;
    Ok(sortie)
}

/// Encode une image RGB8 en JPEG qualité 85 en plafonnant sa largeur à `largeur_max` si besoin.
pub fn encoder_jpeg_plafonne(
    largeur: u32,
    hauteur: u32,
    rgb: &[u8],
    largeur_max: u32,
) -> Result<Vec<u8>, String> {
    let mut sortie = Vec::new();
    let mut encodeur = JpegEncoder::new_with_quality(Cursor::new(&mut sortie), 85);
    if largeur_max > 0 && largeur > largeur_max && hauteur > 0 {
        let nouvelle_h =
            ((u64::from(hauteur) * u64::from(largeur_max)) / u64::from(largeur)).max(1) as u32;
        if let Some(src) = image::RgbImage::from_raw(largeur, hauteur, rgb.to_vec()) {
            let redim = image::imageops::resize(
                &src,
                largeur_max,
                nouvelle_h,
                image::imageops::FilterType::Triangle,
            );
            encodeur
                .encode(
                    redim.as_raw(),
                    largeur_max,
                    nouvelle_h,
                    ExtendedColorType::Rgb8,
                )
                .map_err(|e| format!("encodage JPEG impossible : {e}"))?;
            return Ok(sortie);
        }
    }
    encodeur
        .encode(rgb, largeur, hauteur, ExtendedColorType::Rgb8)
        .map_err(|e| format!("encodage JPEG impossible : {e}"))?;
    Ok(sortie)
}

/// Écrivain PDF incrémental : encode chaque fiche dès sa réception sans retenir toutes les images en mémoire.
pub struct EcrivainPdf {
    polices: &'static Polices,
    k_normal: KFont,
    k_gras: KFont,
    document: Document,
    nb_fiches: usize,
    total_prevu: usize,
}

impl EcrivainPdf {
    pub fn nouveau(titre_document: &str, total_prevu: usize) -> Result<Self, String> {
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
        Ok(Self {
            polices,
            k_normal,
            k_gras,
            document,
            nb_fiches: 0,
            total_prevu: total_prevu.max(1),
        })
    }

    pub fn ajouter_fiche(&mut self, fiche: &FicheObjetPdf) -> Result<(), String> {
        let ctx = Ctx {
            polices: self.polices,
            k_normal: &self.k_normal,
            k_gras: &self.k_gras,
        };
        let rang = self.nb_fiches + 1;
        let total = self.total_prevu.max(rang);
        dessiner_fiche(&mut self.document, &ctx, fiche, rang, total)?;
        self.nb_fiches = rang;
        Ok(())
    }

    pub fn terminer(self) -> Result<(Vec<u8>, usize), String> {
        if self.nb_fiches == 0 {
            return Err("aucune fiche à générer".to_owned());
        }
        let octets = self
            .document
            .finish()
            .map_err(|e| format!("génération PDF impossible : {e:?}"))?;
        Ok((octets, self.nb_fiches))
    }
}

/// Génère un document PDF A4 paysage (modèle D1) contenant une fiche par objet et ses pages de suite.
#[cfg(test)]
pub fn encoder_fiches_pdf(
    fiches: &[FicheObjetPdf],
    titre_document: &str,
) -> Result<Vec<u8>, String> {
    if fiches.is_empty() {
        return Err("aucune fiche à générer".to_owned());
    }
    let mut ecrivain = EcrivainPdf::nouveau(titre_document, fiches.len())?;
    for fiche in fiches {
        ecrivain.ajouter_fiche(fiche)?;
    }
    ecrivain.terminer().map(|(octets, _)| octets)
}

fn nettoyer(s: &str) -> String {
    s.replace('\r', "")
}

fn taille_a4_paysage() -> PageSettings {
    PageSettings::from_wh(LARGEUR_A4, HAUTEUR_A4).expect("format A4 paysage valide")
}

// =========================================================================
// Rendu d'une fiche (page 1 D1 + pages de suite éventuelles)
// =========================================================================

fn dessiner_fiche(
    document: &mut Document,
    ctx: &Ctx,
    fiche: &FicheObjetPdf,
    rang_objet: usize,
    total_objets: usize,
) -> Result<(), String> {
    let x0 = MARGE_X;
    let w = LARGEUR_A4 - 2.0 * MARGE_X;
    let y0 = MARGE_Y;
    let y_pied = HAUTEUR_A4 - MARGE_Y - HAUTEUR_PIED;
    let qr = QrCode::with_error_correction_level(fiche.lien_photo.as_bytes(), EcLevel::M).ok();

    let bas_entete = y0 + HAUTEUR_ENTETE;
    let y_medias_titre = bas_entete + 7.5;
    let h_bloc_medias = HAUTEUR_TITRE_BLOC + HAUTEUR_IMAGE_MEDIA + HAUTEUR_BANDEAU_MEDIA;
    let y_bas_medias = y_medias_titre + h_bloc_medias;

    // Bandeau « Méthode et précision » en bas de page 1 (omis s'il est vide).
    let lignes_methode = if fiche.methode_precision.is_empty() {
        Vec::new()
    } else {
        disposer_methode(ctx.polices, &fiche.methode_precision, w)
    };
    let h_methode = if lignes_methode.is_empty() {
        0.0
    } else {
        hauteur_bandeau_methode(&lignes_methode)
    };
    let y_methode = y_pied - 6.0 - h_methode;

    // Cadre du tableau d'attributs en page 1.
    let y_attr_titre_p1 = y_bas_medias + ECART_BLOCS_V;
    let y_attr_cadre_p1 = y_attr_titre_p1 + HAUTEUR_TITRE_BLOC;
    let bas_attr_p1 = if lignes_methode.is_empty() {
        y_pied - 7.0
    } else {
        y_methode - 7.0
    };
    let h_attr_cadre_p1 = (bas_attr_p1 - y_attr_cadre_p1).max(32.0);
    let h_corps_p1 = (h_attr_cadre_p1 - TAB_ENTETE_H).max(16.0);

    // Cadre du tableau d'attributs sur les pages de suite.
    let y_attr_titre_suite = bas_entete + 8.0;
    let y_attr_cadre_suite = y_attr_titre_suite + HAUTEUR_TITRE_BLOC;
    let h_attr_cadre_suite = (y_pied - 7.0 - y_attr_cadre_suite).max(60.0);
    let h_corps_suite = (h_attr_cadre_suite - TAB_ENTETE_H).max(24.0);

    let w_demi = w * 0.5;
    let part_cle = calculer_part_cle(ctx.polices, &fiche.attributs, w_demi);
    let mut lignes_mesurees =
        mesurer_attributs(ctx.polices, &fiche.attributs, w_demi, part_cle, TAB_PAD_Y);
    let (pages, non_affiches) = paginer_attributs(&lignes_mesurees, h_corps_p1, h_corps_suite);
    if pages.len() == 1 && !lignes_mesurees.is_empty() {
        let plan = &pages[0];
        let hg: f32 = plan
            .gauche
            .iter()
            .map(|&i| lignes_mesurees[i].hauteur)
            .sum();
        let hd: f32 = plan
            .droite
            .iter()
            .map(|&i| lignes_mesurees[i].hauteur)
            .sum();
        let max_lignes = plan.gauche.len().max(plan.droite.len()).max(1) as f32;
        let marge_v = (h_corps_p1 - hg.max(hd)).max(0.0);
        let pad_y = (TAB_PAD_Y + (marge_v / max_lignes) * 0.25).clamp(TAB_PAD_Y, TAB_PAD_Y_MAX);
        if pad_y > TAB_PAD_Y + 0.05 {
            lignes_mesurees =
                mesurer_attributs(ctx.polices, &fiche.attributs, w_demi, part_cle, pad_y);
        }
    }
    let nb_pages = pages.len();

    for (num_page, plan) in pages.iter().enumerate() {
        let suite = num_page > 0;
        let mut page = document.start_page_with(taille_a4_paysage());
        let rect_qr;
        {
            let mut surface = page.surface();
            let (_, qrect) = dessiner_entete(
                &mut surface,
                ctx,
                Zone::new(x0, y0, w, HAUTEUR_ENTETE),
                fiche,
                qr.as_ref(),
                suite,
            );
            rect_qr = qrect;

            if !suite {
                let w_photo = (w - ECART_COL) * PART_PHOTO;
                let w_carte = w - w_photo - ECART_COL;
                let x_carte = x0 + w_photo + ECART_COL;

                dessiner_bloc_photo(&mut surface, ctx, x0, y_medias_titre, w_photo, fiche)?;
                dessiner_bloc_carte(&mut surface, ctx, x_carte, y_medias_titre, w_carte, fiche)?;

                let tableau = TableauAttributs {
                    lignes: &lignes_mesurees,
                    total: fiche.attributs.len(),
                    part_cle,
                    non_affiches: if num_page + 1 == nb_pages {
                        non_affiches
                    } else {
                        0
                    },
                };
                let h_cadre = hauteur_cadre_page(&lignes_mesurees, plan, h_attr_cadre_p1);
                dessiner_bloc_attributs(
                    &mut surface,
                    ctx,
                    Zone::new(x0, y_attr_titre_p1, w, h_cadre),
                    &tableau,
                    plan,
                    false,
                );

                if !lignes_methode.is_empty() {
                    dessiner_bandeau_methode(&mut surface, ctx, x0, y_methode, w, &lignes_methode);
                }
            } else {
                let tableau = TableauAttributs {
                    lignes: &lignes_mesurees,
                    total: fiche.attributs.len(),
                    part_cle,
                    non_affiches: if num_page + 1 == nb_pages {
                        non_affiches
                    } else {
                        0
                    },
                };
                let h_cadre = hauteur_cadre_page(&lignes_mesurees, plan, h_attr_cadre_suite);
                dessiner_bloc_attributs(
                    &mut surface,
                    ctx,
                    Zone::new(x0, y_attr_titre_suite, w, h_cadre),
                    &tableau,
                    plan,
                    true,
                );
            }

            let pied = PiedDePage {
                photo_id: &fiche.photo_id,
                rang_objet,
                total_objets,
                num_page: num_page + 1,
                nb_pages,
            };
            dessiner_pied(&mut surface, ctx, x0, y_pied, w, &pied);
            surface.finish();
        }

        if let Some(Zone {
            x: qx,
            y: qy,
            w: qw,
            h: qh,
        }) = rect_qr
            && let Some(rect) = Rect::from_xywh(qx, qy, qw, qh)
        {
            let annot = LinkAnnotation::new(
                rect,
                Target::Action(Action::Link(LinkAction::new(fiche.lien_photo.clone()))),
            );
            page.add_annotation(Annotation::new_link(annot, Some(fiche.lien_photo.clone())));
        }

        page.finish();
    }

    Ok(())
}

// =========================================================================
// En-tête et pied de page (charte Trajecta)
// =========================================================================

fn parser_cartouche(voie: &str) -> (String, CartoucheStyle) {
    let nettoye = voie.trim();
    let maj = nettoye.to_ascii_uppercase();
    let formater = |prefixe: &str, reste: &str| {
        let r = reste.trim();
        if r.is_empty() {
            prefixe.to_owned()
        } else {
            format!("{prefixe} {r}")
        }
    };
    if let Some(reste) = maj.strip_prefix('D')
        && reste.starts_with(|c: char| c.is_ascii_digit() || c == ' ')
    {
        return (
            formater("D", reste),
            CartoucheStyle {
                fond: JAUNE_D,
                bord: ENCRE,
                texte: ENCRE,
            },
        );
    }
    if let Some(reste) = maj.strip_prefix('N')
        && reste.starts_with(|c: char| c.is_ascii_digit() || c == ' ')
    {
        return (
            formater("N", reste),
            CartoucheStyle {
                fond: ROUGE_N,
                bord: ROUGE_N,
                texte: Color32::WHITE,
            },
        );
    }
    if let Some(reste) = maj.strip_prefix('A')
        && reste.starts_with(|c: char| c.is_ascii_digit() || c == ' ')
    {
        return (
            formater("A", reste),
            CartoucheStyle {
                fond: ROUGE_N,
                bord: ROUGE_N,
                texte: Color32::WHITE,
            },
        );
    }
    (
        nettoye.to_owned(),
        CartoucheStyle {
            fond: FOND_BLOC,
            bord: BORD_FORT,
            texte: ENCRE,
        },
    )
}

fn dessiner_entete(
    surface: &mut Surface,
    ctx: &Ctx,
    zone: Zone,
    fiche: &FicheObjetPdf,
    qr: Option<&QrCode>,
    suite: bool,
) -> (f32, Option<Zone>) {
    let Zone {
        x: x0, y: y0, w, ..
    } = zone;
    let centre_y = y0 + HAUTEUR_ENTETE * 0.5 - 1.5;

    // 1. Cartouche routier à gauche.
    let mut tx = x0;
    if let Some(voie) = fiche.voie.as_deref().filter(|v| !v.trim().is_empty()) {
        let (libelle, style) = parser_cartouche(voie);
        let style_t = StyleTexte::new(11.0, true, style.texte);
        let cw = (ctx.polices.largeur(&libelle, style_t.taille, true) + 14.0).max(38.0);
        let ch = 22.0;
        let cy = centre_y - 1.0 - ch * 0.5;
        let zone_cartouche = Zone::new(x0, cy, cw, ch);
        rect_arrondi(
            surface,
            zone_cartouche,
            3.5,
            Some(style.fond),
            Some((style.bord, 1.3)),
        );
        texte_centre_boite(surface, ctx, &libelle, zone_cartouche, style_t);
        tx = x0 + cw + 9.0;
    }

    // 2. Encadré QR code à droite.
    let qr_box_w = COTE_QR + 8.0;
    let qr_box_h = COTE_QR + 9.5;
    let qr_box_x = x0 + w - qr_box_w;
    let qr_box_y = y0 + (HAUTEUR_ENTETE - qr_box_h - 3.0) * 0.5;
    let rect_qr = if let Some(code) = qr {
        let zone_qr = Zone::new(qr_box_x, qr_box_y, qr_box_w, qr_box_h);
        rect_arrondi(
            surface,
            zone_qr,
            2.5,
            Some(Color32::WHITE),
            Some((BORD, 0.7)),
        );
        let qx = qr_box_x + 4.0;
        let qy = qr_box_y + 2.0;
        dessiner_qr(surface, code, qx, qy, COTE_QR);
        texte_centre_boite(
            surface,
            ctx,
            "Photo Panoramax",
            Zone::new(qr_box_x, qy + COTE_QR + 0.3, qr_box_w, 7.0),
            StyleTexte::new(4.2, true, TEXTE_2),
        );
        Some(zone_qr)
    } else {
        None
    };

    // 3. Métadonnées alignées à droite avant le QR.
    let bx_droite = if rect_qr.is_some() {
        qr_box_x - 9.0
    } else {
        x0 + w
    };
    let titre_affiche = sans_extension_sig(&nettoyer(&fiche.titre)).to_owned();
    let couche_propre = sans_extension_sig(fiche.nom_couche.trim()).to_owned();
    let lib_type = "Fiche d’objet SIG";
    let lib_edit = format!("Édition : {}", nettoyer(&fiche.date_edition));
    let lib_couche =
        if couche_propre.is_empty() || couche_propre.eq_ignore_ascii_case(titre_affiche.trim()) {
            None
        } else {
            Some(format!("Couche : {couche_propre}"))
        };
    let mut largeur_meta = ctx.polices.largeur(lib_type, 6.2, true);
    largeur_meta = largeur_meta.max(ctx.polices.largeur(&lib_edit, 6.0, false));
    if let Some(ref lc) = lib_couche {
        largeur_meta = largeur_meta.max(ctx.polices.largeur(lc, 6.0, false));
    }
    let y_type = if lib_couche.is_some() {
        y0 + 13.0
    } else {
        y0 + 16.5
    };
    texte_droite(
        surface,
        ctx,
        lib_type,
        bx_droite,
        y_type,
        StyleTexte::new(6.2, true, TEXTE_2),
    );
    texte_droite(
        surface,
        ctx,
        &lib_edit,
        bx_droite,
        y_type + 9.0,
        StyleTexte::new(6.0, false, TEXTE_3),
    );
    if let Some(ref lc) = lib_couche {
        let lc_coupe = tronquer(ctx.polices, lc, 150.0, 6.0, false);
        texte_droite(
            surface,
            ctx,
            &lc_coupe,
            bx_droite,
            y_type + 17.5,
            StyleTexte::new(6.0, false, TEXTE_3),
        );
    }

    // 4. Titre + pastille objet (ou Suite) + sous-titre (lieu · coordonnées).
    let largeur_titres = (bx_droite - largeur_meta.min(150.0) - 12.0 - tx).max(80.0);
    let libelle_objet = libelle_pastille_objet(&fiche.nom_objet);
    let pastille_texte = if suite {
        format!("{libelle_objet} · Suite")
    } else {
        libelle_objet
    };
    let pastille_w = ctx.polices.largeur(&pastille_texte, 6.6, true) + 9.0;
    let pastille_h = 11.5;
    let titre_max = (largeur_titres - pastille_w - 7.0).max(40.0);
    let titre = tronquer(ctx.polices, &titre_affiche, titre_max, 11.5, true);
    let y_titre = centre_y - 3.5;
    texte_gauche(
        surface,
        ctx,
        &titre,
        tx,
        y_titre,
        StyleTexte::new(11.5, true, ENCRE),
    );
    let px = tx + ctx.polices.largeur(&titre, 11.5, true) + 6.5;
    let py = y_titre - 9.2;
    let zone_pastille = Zone::new(px, py, pastille_w, pastille_h);
    rect_arrondi(
        surface,
        zone_pastille,
        2.5,
        Some(BLEU_FOND),
        Some((BLEU_BORD, 0.7)),
    );
    texte_centre_boite(
        surface,
        ctx,
        &pastille_texte,
        zone_pastille,
        StyleTexte::new(6.6, true, BLEU),
    );

    let sous_titre = assembler_sous_titre(&fiche.lieu_texte, &fiche.coordonnees);
    let sous_titre_coupe = tronquer(ctx.polices, &sous_titre, largeur_titres, 7.2, false);
    texte_gauche(
        surface,
        ctx,
        &sous_titre_coupe,
        tx,
        centre_y + 8.0,
        StyleTexte::new(7.2, false, TEXTE_2),
    );

    let bas = y0 + HAUTEUR_ENTETE;
    ligne(surface, x0, bas, x0 + w, bas, ENCRE, 1.2);
    (bas, rect_qr)
}

fn assembler_sous_titre(lieu_texte: &str, coordonnees: &str) -> String {
    let lieu = nettoyer(lieu_texte);
    let lieu = lieu.trim();
    let coord = nettoyer(coordonnees);
    let coord = coord.trim();
    match (lieu.is_empty(), coord.is_empty()) {
        (false, false) => format!("{lieu} · {coord}"),
        (false, true) => lieu.to_owned(),
        (true, false) => coord.to_owned(),
        (true, true) => String::new(),
    }
}

fn sans_extension_sig(nom: &str) -> &str {
    let min = nom.to_ascii_lowercase();
    for ext in [".geojson", ".gpkg", ".shp", ".csv", ".json"] {
        if min.ends_with(ext) {
            return &nom[..nom.len() - ext.len()];
        }
    }
    nom
}

fn libelle_pastille_objet(nom_objet: &str) -> String {
    let propre = nettoyer(nom_objet);
    let t = propre.trim();
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
        format!("Objet {t}")
    } else {
        t.to_owned()
    }
}

fn domaine_instance(instance: &str) -> String {
    let s = instance.trim();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let s = s.trim_end_matches('/');
    let s = s.strip_suffix("/api").unwrap_or(s);
    s.trim_end_matches('/').to_owned()
}

fn nettoyer_nom_fond(nom_fond: &str) -> String {
    let s = nom_fond.trim();
    if let Some(base) = s.strip_suffix(" (IGN)")
        && base.contains("IGN")
    {
        return base.to_owned();
    }
    s.to_owned()
}

fn dessiner_pied(
    surface: &mut Surface,
    ctx: &Ctx,
    x0: f32,
    y_pied: f32,
    w: f32,
    pied: &PiedDePage<'_>,
) {
    ligne(surface, x0, y_pied, x0 + w, y_pied, BORD, 0.5);
    let gauche = format!(
        "Visura · Fiche d’objet SIG · Photo Panoramax {}",
        pied.photo_id
    );
    texte_gauche(
        surface,
        ctx,
        &gauche,
        x0,
        y_pied + 8.5,
        StyleTexte::new(5.8, false, TEXTE_3),
    );
    let droite = if pied.total_objets > 1 {
        format!(
            "Objet {} / {} · Page {} / {}",
            pied.rang_objet, pied.total_objets, pied.num_page, pied.nb_pages
        )
    } else {
        format!("Page {} / {}", pied.num_page, pied.nb_pages)
    };
    texte_droite(
        surface,
        ctx,
        &droite,
        x0 + w,
        y_pied + 8.5,
        StyleTexte::new(5.8, true, TEXTE_2),
    );
}

// =========================================================================
// Rangée haute : Photo Panoramax (64 %) & Plan de situation (36 %)
// =========================================================================

fn dessiner_bloc_photo(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y_titre: f32,
    w: f32,
    fiche: &FicheObjetPdf,
) -> Result<(), String> {
    let droite = fiche
        .date_photo
        .as_deref()
        .filter(|d| !d.trim().is_empty())
        .map(|d| format!("Prise de vue : {}", d.trim()));
    dessiner_titre_section(
        surface,
        ctx,
        "PHOTO PANORAMAX",
        droite.as_deref(),
        x,
        y_titre,
        w,
    );

    let y_cadre = y_titre + HAUTEUR_TITRE_BLOC;
    let h_cadre = HAUTEUR_IMAGE_MEDIA + HAUTEUR_BANDEAU_MEDIA;
    if let Some(clip) = chemin_rect_arrondi(x, y_cadre, w, h_cadre, RAYON_CARTE) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        rect(surface, x, y_cadre, w, HAUTEUR_IMAGE_MEDIA, Color32::BLACK);
        dessiner_image_jpeg(
            surface,
            &fiche.photo_jpeg,
            x,
            y_cadre,
            w,
            HAUTEUR_IMAGE_MEDIA,
        )?;

        let y_bandeau = y_cadre + HAUTEUR_IMAGE_MEDIA;
        rect(surface, x, y_bandeau, w, HAUTEUR_BANDEAU_MEDIA, FOND_BLOC);
        ligne(surface, x, y_bandeau, x + w, y_bandeau, BORD_LIGNE, 0.5);
        let gauche = if fiche.legende_photo.trim().is_empty() {
            "Photo Panoramax".to_owned()
        } else {
            nettoyer(fiche.legende_photo.trim())
        };
        let droite_bandeau = domaine_instance(&nettoyer(&fiche.instance));
        let w_droite = ctx.polices.largeur(&droite_bandeau, 5.6, false);
        let w_gauche = (w - 14.0 - w_droite - 8.0).max(40.0);
        texte_gauche(
            surface,
            ctx,
            &tronquer(ctx.polices, &gauche, w_gauche, 5.6, true),
            x + 7.0,
            y_bandeau + 8.6,
            StyleTexte::new(5.6, true, TEXTE_2),
        );
        if !droite_bandeau.is_empty() {
            texte_droite(
                surface,
                ctx,
                &droite_bandeau,
                x + w - 7.0,
                y_bandeau + 8.6,
                StyleTexte::new(5.6, false, TEXTE_3),
            );
        }
        surface.pop();
    }
    rect_arrondi(
        surface,
        Zone::new(x, y_cadre, w, h_cadre),
        RAYON_CARTE,
        None,
        Some((BORD, 0.7)),
    );
    Ok(())
}

fn dessiner_bloc_carte(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y_titre: f32,
    w: f32,
    fiche: &FicheObjetPdf,
) -> Result<(), String> {
    dessiner_titre_section(surface, ctx, "PLAN DE SITUATION", None, x, y_titre, w);

    let y_cadre = y_titre + HAUTEUR_TITRE_BLOC;
    let h_cadre = HAUTEUR_IMAGE_MEDIA + HAUTEUR_BANDEAU_MEDIA;
    if let Some(clip) = chemin_rect_arrondi(x, y_cadre, w, h_cadre, RAYON_CARTE) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        if let Some(ref carte_jpeg) = fiche.carte_jpeg {
            dessiner_image_jpeg(surface, carte_jpeg, x, y_cadre, w, HAUTEUR_IMAGE_MEDIA)?;
        } else {
            rect(surface, x, y_cadre, w, HAUTEUR_IMAGE_MEDIA, FOND_CARTE_VIDE);
            texte_centre_boite(
                surface,
                ctx,
                "Carte non capturée (fenêtre détachée)",
                Zone::new(x + 8.0, y_cadre, w - 16.0, HAUTEUR_IMAGE_MEDIA),
                StyleTexte::new(6.8, false, TEXTE_3),
            );
        }

        let y_bandeau = y_cadre + HAUTEUR_IMAGE_MEDIA;
        rect(surface, x, y_bandeau, w, HAUTEUR_BANDEAU_MEDIA, FOND_BLOC);
        ligne(surface, x, y_bandeau, x + w, y_bandeau, BORD_LIGNE, 0.5);
        let fond = if fiche.nom_fond.trim().is_empty() {
            "Fond de carte".to_owned()
        } else {
            nettoyer_nom_fond(&nettoyer(&fiche.nom_fond))
        };
        let coord = nettoyer(fiche.coordonnees.trim());
        let w_coord = ctx.polices.largeur(&coord, 5.5, false);
        let w_fond = (w - 14.0 - w_coord - 8.0).max(40.0);
        texte_gauche(
            surface,
            ctx,
            &tronquer(ctx.polices, &fond, w_fond, 5.6, true),
            x + 7.0,
            y_bandeau + 8.6,
            StyleTexte::new(5.6, true, TEXTE_2),
        );
        if !coord.is_empty() {
            texte_droite(
                surface,
                ctx,
                &coord,
                x + w - 7.0,
                y_bandeau + 8.6,
                StyleTexte::new(5.5, false, TEXTE_3),
            );
        }
        surface.pop();
    }
    rect_arrondi(
        surface,
        Zone::new(x, y_cadre, w, h_cadre),
        RAYON_CARTE,
        None,
        Some((BORD, 0.7)),
    );
    Ok(())
}

// =========================================================================
// Tableau d'attributs en 2 colonnes équilibrées & pagination pré-calculée
// =========================================================================

fn calculer_part_cle(polices: &Polices, attributs: &[(String, String)], w_demi: f32) -> f32 {
    if attributs.is_empty() || w_demi <= 0.0 {
        return 0.30;
    }
    let max_cle = attributs
        .iter()
        .map(|(k, _)| polices.largeur(&nettoyer(k), TAB_TAILLE, true))
        .fold(polices.largeur("CHAMP", 5.7, true), f32::max);
    let part = (max_cle + 2.0 * TAB_PAD_X + 6.0) / w_demi;
    part.clamp(PART_CLE_MIN, PART_CLE_MAX)
}

fn mesurer_attributs(
    polices: &Polices,
    attributs: &[(String, String)],
    w_demi: f32,
    part_cle: f32,
    pad_y: f32,
) -> Vec<LigneMesuree> {
    let w_cle_texte = (w_demi * part_cle - 2.0 * TAB_PAD_X).max(20.0);
    let w_val_texte = (w_demi * (1.0 - part_cle) - 2.0 * TAB_PAD_X).max(30.0);
    attributs
        .iter()
        .map(|(k, v)| {
            let cle = enrouler_texte(polices, &nettoyer(k), w_cle_texte, TAB_TAILLE, true);
            let v_propre = nettoyer(v);
            let vide = v_propre.trim().is_empty();
            let valeur = if vide {
                vec!["—".to_owned()]
            } else {
                enrouler_texte(polices, &v_propre, w_val_texte, TAB_TAILLE, false)
            };
            let nb_lignes = cle.len().max(valeur.len()).max(1);
            let hauteur = nb_lignes as f32 * TAB_INTERLIGNE + 2.0 * pad_y;
            LigneMesuree {
                cle,
                valeur,
                vide,
                hauteur,
            }
        })
        .collect()
}

fn paginer_attributs(
    lignes: &[LigneMesuree],
    h_corps_p1: f32,
    h_corps_suite: f32,
) -> (Vec<PageAttributs>, usize) {
    if lignes.is_empty() {
        return (
            vec![PageAttributs {
                gauche: Vec::new(),
                droite: Vec::new(),
            }],
            0,
        );
    }

    // Cas courant : tout tient sur la page 1 en partage équilibré gauche / droite.
    let mid = lignes.len().div_ceil(2);
    let h_g: f32 = lignes[..mid].iter().map(|l| l.hauteur).sum();
    let h_d: f32 = lignes[mid..].iter().map(|l| l.hauteur).sum();
    if h_g <= h_corps_p1 && h_d <= h_corps_p1 {
        return (
            vec![PageAttributs {
                gauche: (0..mid).collect(),
                droite: (mid..lignes.len()).collect(),
            }],
            0,
        );
    }

    // Sinon : remplissage colonne gauche puis droite sans jamais couper une ligne.
    let mut pages = Vec::new();
    let mut idx = 0usize;
    while idx < lignes.len() && pages.len() < MAX_PAGES_PAR_FICHE {
        let cap = if pages.is_empty() {
            h_corps_p1
        } else {
            h_corps_suite
        };
        let mut gauche = Vec::new();
        let mut droite = Vec::new();
        let mut h_col = 0.0_f32;
        while idx < lignes.len() {
            let hl = lignes[idx].hauteur;
            if !gauche.is_empty() && h_col + hl > cap {
                break;
            }
            gauche.push(idx);
            h_col += hl;
            idx += 1;
        }
        let mut h_col_d = 0.0_f32;
        while idx < lignes.len() {
            let hl = lignes[idx].hauteur;
            if !droite.is_empty() && h_col_d + hl > cap {
                break;
            }
            droite.push(idx);
            h_col_d += hl;
            idx += 1;
        }
        pages.push(PageAttributs { gauche, droite });
    }
    (pages, lignes.len().saturating_sub(idx))
}

fn hauteur_cadre_page(lignes: &[LigneMesuree], plan: &PageAttributs, h_max: f32) -> f32 {
    if plan.gauche.is_empty() && plan.droite.is_empty() {
        return h_max.min(48.0);
    }
    let hg: f32 = plan.gauche.iter().map(|&i| lignes[i].hauteur).sum();
    let hd: f32 = plan.droite.iter().map(|&i| lignes[i].hauteur).sum();
    (TAB_ENTETE_H + hg.max(hd)).min(h_max)
}

fn dessiner_bloc_attributs(
    surface: &mut Surface,
    ctx: &Ctx,
    zone: Zone,
    tableau: &TableauAttributs<'_>,
    plan: &PageAttributs,
    suite: bool,
) {
    let Zone {
        x,
        y: y_titre,
        w,
        h: h_cadre,
    } = zone;
    let total_attributs = tableau.total;
    let titre = if suite {
        "ATTRIBUTS (SUITE)"
    } else {
        "ATTRIBUTS"
    };
    let meta = if tableau.non_affiches > 0 {
        format!(
            "{total_attributs} champs · … et {} autres attributs non affichés (limite de {MAX_PAGES_PAR_FICHE} pages)",
            tableau.non_affiches
        )
    } else {
        format!(
            "{total_attributs} champ{}",
            if total_attributs > 1 { "s" } else { "" }
        )
    };
    dessiner_titre_section(surface, ctx, titre, Some(&meta), x, y_titre, w);

    let y_cadre = y_titre + HAUTEUR_TITRE_BLOC;
    if let Some(clip) = chemin_rect_arrondi(x, y_cadre, w, h_cadre, RAYON_CARTE) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        rect(surface, x, y_cadre, w, h_cadre, Color32::WHITE);

        if total_attributs == 0 {
            texte_centre_boite(
                surface,
                ctx,
                "Aucun champ attributaire sélectionné",
                Zone::new(x, y_cadre, w, h_cadre),
                StyleTexte::new(7.0, false, TEXTE_3),
            );
        } else {
            let w_demi = w * 0.5;
            dessiner_demi_tableau(surface, ctx, (x, y_cadre), w_demi, tableau, &plan.gauche);
            dessiner_demi_tableau(
                surface,
                ctx,
                (x + w_demi, y_cadre),
                w_demi,
                tableau,
                &plan.droite,
            );
            ligne(
                surface,
                x + w_demi,
                y_cadre,
                x + w_demi,
                y_cadre + h_cadre,
                BORD,
                0.7,
            );
        }
        surface.pop();
    }
    rect_arrondi(
        surface,
        Zone::new(x, y_cadre, w, h_cadre),
        RAYON_CARTE,
        None,
        Some((BORD, 0.7)),
    );
}

fn dessiner_demi_tableau(
    surface: &mut Surface,
    ctx: &Ctx,
    (x, y): (f32, f32),
    w: f32,
    tableau: &TableauAttributs<'_>,
    indices: &[usize],
) {
    let w_cle = w * tableau.part_cle;
    rect(surface, x, y, w, TAB_ENTETE_H, FOND_ENTETE_TAB);
    ligne(
        surface,
        x,
        y + TAB_ENTETE_H,
        x + w,
        y + TAB_ENTETE_H,
        BORD,
        0.6,
    );
    let y_entete = y + 9.2;
    texte_gauche(
        surface,
        ctx,
        "CHAMP",
        x + TAB_PAD_X,
        y_entete,
        StyleTexte::new(5.7, true, TEXTE_2),
    );
    texte_gauche(
        surface,
        ctx,
        "VALEUR",
        x + w_cle + TAB_PAD_X,
        y_entete,
        StyleTexte::new(5.7, true, TEXTE_2),
    );

    let mut cy = y + TAB_ENTETE_H;
    let scaled_val = ctx
        .polices
        .font(false)
        .as_scaled(ctx.polices.echelle(TAB_TAILLE, false));
    for (rang, &idx) in indices.iter().enumerate() {
        let l = &tableau.lignes[idx];
        if rang % 2 == 1 {
            rect(surface, x, cy, w, l.hauteur, FOND_PAIR);
        }
        if rang + 1 < indices.len() {
            ligne(
                surface,
                x,
                cy + l.hauteur,
                x + w,
                cy + l.hauteur,
                BORD_LIGNE,
                0.45,
            );
        }
        let nb_lignes = l.cle.len().max(l.valeur.len()).max(1);
        let h_bloc_texte = (nb_lignes - 1) as f32 * TAB_INTERLIGNE;
        let y_debut = cy
            + (l.hauteur - h_bloc_texte) * 0.5
            + (scaled_val.ascent() + scaled_val.descent()) * 0.5;
        for (k, texte_cle) in l.cle.iter().enumerate() {
            texte_gauche(
                surface,
                ctx,
                texte_cle,
                x + TAB_PAD_X,
                y_debut + k as f32 * TAB_INTERLIGNE,
                StyleTexte::new(TAB_TAILLE, true, TEXTE_2),
            );
        }
        let couleur_val = if l.vide { TEXTE_3 } else { ENCRE };
        for (k, texte_val) in l.valeur.iter().enumerate() {
            texte_gauche(
                surface,
                ctx,
                texte_val,
                x + w_cle + TAB_PAD_X,
                y_debut + k as f32 * TAB_INTERLIGNE,
                StyleTexte::new(TAB_TAILLE, false, couleur_val),
            );
        }
        cy += l.hauteur;
    }
}

// =========================================================================
// Bandeau « Méthode et précision »
// =========================================================================

fn disposer_methode(polices: &Polices, elements: &[String], w_total: f32) -> Vec<Vec<String>> {
    let w_titre = polices.largeur("MÉTHODE ET PRÉCISION", 5.8, true) + 18.0;
    let w_dispo = (w_total - 18.0 - w_titre).max(160.0);
    let ecart = 14.0;
    let mut lignes: Vec<Vec<String>> = vec![Vec::new()];
    let mut x = 0.0_f32;
    for el in elements {
        let propre = nettoyer(el);
        let w_el = 7.5 + polices.largeur(&propre, 6.2, false);
        let ligne = lignes.last_mut().expect("au moins une ligne");
        if !ligne.is_empty() && x + ecart + w_el > w_dispo {
            lignes.push(vec![propre]);
            x = w_el;
        } else {
            if !ligne.is_empty() {
                x += ecart;
            }
            ligne.push(propre);
            x += w_el;
        }
    }
    lignes.retain(|l| !l.is_empty());
    lignes
}

fn hauteur_bandeau_methode(lignes: &[Vec<String>]) -> f32 {
    if lignes.len() <= 1 {
        19.0
    } else {
        10.0 + lignes.len() as f32 * 9.5
    }
}

fn dessiner_bandeau_methode(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y: f32,
    w: f32,
    lignes: &[Vec<String>],
) {
    let h = hauteur_bandeau_methode(lignes);
    rect_arrondi(
        surface,
        Zone::new(x, y, w, h),
        RAYON_CARTE,
        Some(FOND_BLOC),
        Some((BORD, 0.7)),
    );
    let titre = "MÉTHODE ET PRÉCISION";
    let w_titre = ctx.polices.largeur(titre, 5.8, true);
    let scaled_titre = ctx
        .polices
        .font(true)
        .as_scaled(ctx.polices.echelle(5.8, true));
    let y_centre_bandeau = y + h * 0.5;
    let y_titre = y_centre_bandeau + (scaled_titre.ascent() + scaled_titre.descent()) * 0.5;
    texte_gauche(
        surface,
        ctx,
        titre,
        x + 9.0,
        y_titre,
        StyleTexte::new(5.8, true, TEXTE_2),
    );
    let scaled_el = ctx
        .polices
        .font(false)
        .as_scaled(ctx.polices.echelle(6.2, false));
    let decal_base = (scaled_el.ascent() + scaled_el.descent()) * 0.5;
    let x_debut = x + 9.0 + w_titre + 16.0;
    let y_centre_premiere = if lignes.len() == 1 {
        y_centre_bandeau
    } else {
        y_centre_bandeau - (lignes.len() - 1) as f32 * 4.75
    };
    for (num, elements) in lignes.iter().enumerate() {
        let mut cx = x_debut;
        let cy_centre = y_centre_premiere + num as f32 * 9.5;
        let cy_base = cy_centre + decal_base;
        for el in elements {
            let couleur_point = if el.to_ascii_lowercase().contains("recal") {
                ORANGE_SIG
            } else {
                BLEU
            };
            cercle(surface, cx + 2.0, cy_centre, 2.0, couleur_point);
            cx += 7.5;
            texte_gauche(
                surface,
                ctx,
                el,
                cx,
                cy_base,
                StyleTexte::new(6.2, false, TEXTE_2),
            );
            cx += ctx.polices.largeur(el, 6.2, false) + 14.0;
        }
    }
}

// =========================================================================
// Primitives de dessin vectoriel, image, QR code et texte
// =========================================================================

fn dessiner_titre_section(
    surface: &mut Surface,
    ctx: &Ctx,
    titre: &str,
    droite: Option<&str>,
    x: f32,
    y_titre: f32,
    w: f32,
) {
    let yb = y_titre + 8.0;
    texte_gauche(
        surface,
        ctx,
        titre,
        x,
        yb,
        StyleTexte::new(6.4, true, TEXTE_2),
    );
    if let Some(d) = droite.filter(|s| !s.is_empty()) {
        texte_droite(
            surface,
            ctx,
            d,
            x + w,
            yb,
            StyleTexte::new(5.8, false, TEXTE_3),
        );
    }
}

fn enrouler_texte(
    polices: &Polices,
    texte: &str,
    largeur_max: f32,
    taille: f32,
    gras: bool,
) -> Vec<String> {
    let mut resultat = Vec::new();
    for paragraphe in texte.split('\n') {
        if paragraphe.is_empty() {
            resultat.push(String::new());
            continue;
        }
        let morceau = Morceau {
            texte: paragraphe.to_owned(),
            gras,
            couleur: (),
        };
        let lignes = couper_en_lignes(&[morceau], largeur_max, |t, g| {
            polices.largeur(t, taille, g)
        });
        for ligne in lignes {
            let mut s = String::new();
            for m in ligne {
                s.push_str(&m.texte);
            }
            resultat.push(s);
        }
    }
    if resultat.is_empty() {
        resultat.push(String::new());
    }
    resultat
}

fn tronquer(polices: &Polices, texte: &str, largeur_max: f32, taille: f32, gras: bool) -> String {
    if polices.largeur(texte, taille, gras) <= largeur_max {
        return texte.to_owned();
    }
    let ellipse = "…";
    let mut res = texte.to_owned();
    while !res.is_empty() {
        res.pop();
        let candidat = format!("{}{ellipse}", res.trim_end());
        if polices.largeur(&candidat, taille, gras) <= largeur_max {
            return candidat;
        }
    }
    ellipse.to_owned()
}

fn texte_gauche(
    surface: &mut Surface,
    ctx: &Ctx,
    texte: &str,
    x: f32,
    y_base: f32,
    style: StyleTexte,
) {
    if texte.is_empty() {
        return;
    }
    let font = if style.gras { ctx.k_gras } else { ctx.k_normal };
    surface.set_fill(remplissage(style.couleur));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy(x, y_base),
        font.clone(),
        style.taille,
        texte,
        false,
        TextDirection::Auto,
    );
}

fn texte_droite(
    surface: &mut Surface,
    ctx: &Ctx,
    texte: &str,
    x_droite: f32,
    y_base: f32,
    style: StyleTexte,
) {
    let w = ctx.polices.largeur(texte, style.taille, style.gras);
    texte_gauche(surface, ctx, texte, x_droite - w, y_base, style);
}

fn texte_centre_boite(
    surface: &mut Surface,
    ctx: &Ctx,
    texte: &str,
    zone: Zone,
    style: StyleTexte,
) {
    let tw = ctx.polices.largeur(texte, style.taille, style.gras);
    let scaled = ctx
        .polices
        .font(style.gras)
        .as_scaled(ctx.polices.echelle(style.taille, style.gras));
    let y_base = zone.y + zone.h * 0.5 + (scaled.ascent() + scaled.descent()) * 0.5;
    texte_gauche(
        surface,
        ctx,
        texte,
        zone.x + (zone.w - tw) * 0.5,
        y_base,
        style,
    );
}

fn ligne(
    surface: &mut Surface,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    couleur: Color32,
    epaisseur: f32,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(path) = pb.finish() {
        surface.set_fill(None);
        surface.set_stroke(contour(couleur, epaisseur));
        surface.draw_path(&path);
    }
}

fn rect(surface: &mut Surface, x: f32, y: f32, w: f32, h: f32, couleur: Color32) {
    let Some(r) = Rect::from_xywh(x, y, w.max(0.0), h.max(0.0)) else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.push_rect(r);
    if let Some(path) = pb.finish() {
        surface.set_fill(remplissage(couleur));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
}

fn rect_arrondi(
    surface: &mut Surface,
    zone: Zone,
    rayon: f32,
    fond: Option<Color32>,
    bord: Option<(Color32, f32)>,
) {
    let Some(path) = chemin_rect_arrondi(zone.x, zone.y, zone.w, zone.h, rayon) else {
        return;
    };
    surface.set_fill(fond.and_then(remplissage));
    surface.set_stroke(bord.and_then(|(c, e)| contour(c, e)));
    surface.draw_path(&path);
}

fn chemin_rect_arrondi(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<krilla::geom::Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn cercle(surface: &mut Surface, cx: f32, cy: f32, r: f32, couleur: Color32) {
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r, cy);
    pb.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
    pb.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
    pb.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
    pb.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
    pb.close();
    if let Some(path) = pb.finish() {
        surface.set_fill(remplissage(couleur));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
}

fn dessiner_image_jpeg(
    surface: &mut Surface,
    octets_jpeg: &[u8],
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Result<(), String> {
    let img = Image::from_jpeg(Data::from(octets_jpeg.to_vec()), true)
        .map_err(|e| format!("image JPEG invalide : {e}"))?;
    let Some(size) = Size::from_wh(w, h) else {
        return Ok(());
    };
    surface.push_transform(&Transform::from_translate(x, y));
    surface.draw_image(img, size);
    surface.pop();
    Ok(())
}

fn dessiner_qr(surface: &mut Surface, code: &QrCode, x: f32, y: f32, cote: f32) {
    let n = code.width();
    let module = cote / (n as f32 + 2.0);
    let mut pb = PathBuilder::new();
    for ligne_qr in 0..n {
        for col in 0..n {
            if code[(col, ligne_qr)] == QrColor::Dark {
                let mx = x + (col as f32 + 1.0) * module;
                let my = y + (ligne_qr as f32 + 1.0) * module;
                if let Some(r) = Rect::from_xywh(mx, my, module + 0.02, module + 0.02) {
                    pb.push_rect(r);
                }
            }
        }
    }
    if let Some(path) = pb.finish() {
        surface.set_fill(remplissage(ENCRE));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
}

fn remplissage(c: Color32) -> Option<Fill> {
    let [r, g, b, a] = c.to_array();
    if a == 0 {
        return None;
    }
    Some(Fill {
        paint: rgb::Color::new(r, g, b).into(),
        opacity: NormalizedF32::new(f32::from(a) / 255.0).unwrap_or(NormalizedF32::ONE),
        rule: FillRule::NonZero,
    })
}

fn contour(c: Color32, epaisseur: f32) -> Option<Stroke> {
    let [r, g, b, a] = c.to_array();
    if a == 0 || epaisseur <= 0.0 {
        return None;
    }
    Some(Stroke {
        paint: rgb::Color::new(r, g, b).into(),
        width: epaisseur,
        opacity: NormalizedF32::new(f32::from(a) / 255.0).unwrap_or(NormalizedF32::ONE),
        ..Default::default()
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
            titre: "Glissières de sécurité".to_owned(),
            nom_couche: "glissieres_d970".to_owned(),
            nom_objet: "GL-970-0412".to_owned(),
            voie: Some("D970".to_owned()),
            lieu_texte: "PR 41+736 · Auxant".to_owned(),
            coordonnees: "47,12845° N · 4,62910° E".to_owned(),
            date_edition: "30/12/2026 · 15:45".to_owned(),
            date_photo: Some("14/05/2025".to_owned()),
            photo_jpeg: jpeg_factice(64, 32),
            carte_jpeg: avec_carte.then(|| jpeg_factice(56, 50)),
            nom_fond: "Plan IGN".to_owned(),
            attributs,
            methode_precision: vec![
                "Hauteur de caméra : 2,15 m".to_owned(),
                "Position recalée manuellement sur cette photo".to_owned(),
                "Altitude des sommets : sol LiDAR HD ou, à défaut, RGE ALTI (IGN)".to_owned(),
            ],
            photo_id: UUID.to_owned(),
            legende_photo: "CD21 · 14/05/2025 · Etalab 2.0".to_owned(),
            instance: "https://api.panoramax.xyz".to_owned(),
            lien_photo: format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}"),
        }
    }

    #[test]
    fn pdf_a4_paysage_avec_uuid_lien_et_deux_images() {
        let pdf = encoder_fiches_pdf(&[fiche_exemple(8, true)], "Fiche GL-970-0412").expect("PDF");
        let texte = String::from_utf8_lossy(&pdf);
        assert!(texte.starts_with("%PDF-"));
        assert!(texte.contains("/Count 1"));
        assert!(
            texte.contains("/MediaBox[0 0 841.8898 595.2756]")
                || texte.contains("/MediaBox[0 0 841.89")
                || texte.contains("/MediaBox [0 0 841.89")
                || texte.contains("/MediaBox[0 0 841.889")
        );
        assert!(texte.contains(&format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")));
        assert!(texte.contains("/Link") && texte.contains("/URI"));
        assert_eq!(texte.matches("/Subtype/Image").count(), 2);
        assert_eq!(texte.matches("/DCTDecode").count(), 2);
    }

    #[test]
    fn pdf_sans_mini_carte_contient_une_seule_image() {
        let pdf = encoder_fiches_pdf(&[fiche_exemple(4, false)], "Fiche GL-970-0412").expect("PDF");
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
            &[fiche_exemple(6, true), fiche_exemple(6, false)],
            "Fiches de 2 objets",
        )
        .expect("PDF");
        let texte = String::from_utf8_lossy(&pdf);
        assert!(texte.starts_with("%PDF-"));
        assert!(texte.contains("/Count 2"));
    }

    #[test]
    fn pdf_cas_limites_sans_panique() {
        let mut fiche = fiche_exemple(0, false);
        fiche.voie = None;
        fiche.lieu_texte.clear();
        fiche.date_photo = None;
        fiche.methode_precision.clear();
        fiche.legende_photo.clear();
        let pdf = encoder_fiches_pdf(&[fiche], "Fiche minimale").expect("PDF minimal");
        assert!(pdf.starts_with(b"%PDF-"));

        let mut longue = fiche_exemple(2, true);
        longue.attributs[1].1 = "Mot ".repeat(120);
        let pdf_long = encoder_fiches_pdf(&[longue], "Valeur très longue").expect("PDF long");
        assert!(pdf_long.starts_with(b"%PDF-"));
    }

    #[test]
    fn sous_titre_sans_separateur_double() {
        assert_eq!(
            assembler_sous_titre("PR 41+736 · Auxant", "47,12845° N · 4,62910° E"),
            "PR 41+736 · Auxant · 47,12845° N · 4,62910° E"
        );
        assert_eq!(
            assembler_sous_titre("", "47,12845° N · 4,62910° E"),
            "47,12845° N · 4,62910° E"
        );
        assert_eq!(assembler_sous_titre("Auxant", ""), "Auxant");
        assert_eq!(assembler_sous_titre("", ""), "");
    }

    #[test]
    fn cartouche_reconnait_d_n_a_et_repli() {
        let (d, sd) = parser_cartouche("D970");
        assert_eq!(d, "D 970");
        assert_eq!(sd.fond, JAUNE_D);
        let (n, sn) = parser_cartouche("N74");
        assert_eq!(n, "N 74");
        assert_eq!(sn.fond, ROUGE_N);
        let (a, sa) = parser_cartouche("A6");
        assert_eq!(a, "A 6");
        assert_eq!(sa.fond, ROUGE_N);
        let (c, sc) = parser_cartouche("C12");
        assert_eq!(c, "C12");
        assert_eq!(sc.fond, FOND_BLOC);
    }

    #[test]
    fn nettoyages_textes_entete_et_bandeaux() {
        assert_eq!(
            sans_extension_sig("arbres filtrés.geojson"),
            "arbres filtrés"
        );
        assert_eq!(sans_extension_sig("couche.GPKG"), "couche");
        assert_eq!(sans_extension_sig("Panneaux"), "Panneaux");
        assert_eq!(libelle_pastille_objet("6"), "Objet 6");
        assert_eq!(libelle_pastille_objet("GL-970-0412"), "GL-970-0412");
        assert_eq!(
            domaine_instance("https://panoramax.ign.fr/api"),
            "panoramax.ign.fr"
        );
        assert_eq!(
            domaine_instance("https://api.panoramax.xyz/"),
            "api.panoramax.xyz"
        );
        assert_eq!(nettoyer_nom_fond("Plan IGN (IGN)"), "Plan IGN");
        assert_eq!(
            nettoyer_nom_fond("Photographies aériennes (IGN)"),
            "Photographies aériennes (IGN)"
        );
    }

    #[test]
    fn paginer_attributs_signale_les_lignes_tronquees() {
        let lignes: Vec<LigneMesuree> = (0..(2 * MAX_PAGES_PAR_FICHE + 5))
            .map(|_| LigneMesuree {
                cle: vec!["k".to_owned()],
                valeur: vec!["v".to_owned()],
                vide: false,
                hauteur: 100.0,
            })
            .collect();
        let (pages, non_affiches) = paginer_attributs(&lignes, 100.0, 100.0);
        assert_eq!(pages.len(), MAX_PAGES_PAR_FICHE);
        assert_eq!(non_affiches, 5);
    }

    #[test]
    fn ecrivain_pdf_incremental_produit_un_pdf_valide() {
        let mut ecrivain = EcrivainPdf::nouveau("Lot test", 2).expect("écrivain");
        ecrivain
            .ajouter_fiche(&fiche_exemple(4, false))
            .expect("fiche 1");
        ecrivain
            .ajouter_fiche(&fiche_exemple(6, true))
            .expect("fiche 2");
        let (octets, nb) = ecrivain.terminer().expect("fin PDF");
        assert_eq!(nb, 2);
        assert!(octets.starts_with(b"%PDF-"));
    }
}
