// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export PDF A4 paysage (1 page) du profil en travers, dans le style visuel des fiches de pose
//! de Trajecta : en-tête à cartouche routier et QR code, coupe en travers avec légende dessous,
//! contexte visuel (photo Panoramax et Plan IGN de situation avec communes encadrantes), profil
//! en long et tableau synthétique des mesures.

use ab_glyph::{Font, ScaleFont};
use eframe::egui::Color32;
use geo::geodesie::LonLat;
use interface::theme::{INTER_GRAS, INTER_NORMAL, nombre};
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point as KPoint, Rect, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font as KFont, TextDirection};
use krilla::{Data, Document};
use qrcode::{Color as QrColor, EcLevel, QrCode};

use super::medias::{
    CommuneBord, FondSituationPdf, HAUTEUR_VIGNETTE_PX, LARGEUR_VIGNETTE_PX, ProjectionCarte,
};
use super::polices::{Morceau, Polices, couper_en_lignes};
use crate::profil::dessin::Palette;
use crate::profil::en_long::Graphique;
use crate::profil::etiquettes::Boite;
use crate::profil::legende::Ligne as LigneResultat;
use crate::profil::scene::{Align, Forme, Mot, Point, Scene, Texte};

const PT_PAR_MM: f32 = 72.0 / 25.4;
/// A4 paysage : 297 × 210 mm.
const LARGEUR_A4: f32 = 297.0 * PT_PAR_MM;
const HAUTEUR_A4: f32 = 210.0 * PT_PAR_MM;
const MARGE_X: f32 = 10.5 * PT_PAR_MM;
const MARGE_Y: f32 = 9.0 * PT_PAR_MM;

// Palette de la charte Trajecta (`fiches_pose/pdf.rs`).
const ENCRE: Color32 = Color32::from_rgb(0x18, 0x20, 0x28);
const TEXTE_2: Color32 = Color32::from_rgb(0x46, 0x52, 0x5e);
const TEXTE_3: Color32 = Color32::from_rgb(0x64, 0x72, 0x80);
const BORD: Color32 = Color32::from_rgb(0xc9, 0xd1, 0xd9);
const BORD_FORT: Color32 = Color32::from_rgb(0x8b, 0x98, 0xa5);
const BORD_LIGNE: Color32 = Color32::from_rgb(0xe3, 0xe7, 0xec);
const FOND_BLOC: Color32 = Color32::from_rgb(0xf4, 0xf6, 0xf8);
const FOND_ENTETE_TAB: Color32 = Color32::from_rgb(0xee, 0xf1, 0xf4);
const FOND_CARTE_VIDE: Color32 = Color32::from_rgb(0xee, 0xf1, 0xea);
const BLEU: Color32 = Color32::from_rgb(0x1d, 0x5f, 0xd6);
const BLEU_FOND: Color32 = Color32::from_rgb(0xe8, 0xf0, 0xfe);
const BLEU_BORD: Color32 = Color32::from_rgb(0xb7, 0xcf, 0xf9);
const JAUNE_D: Color32 = Color32::from_rgb(0xff, 0xd6, 0x24);
const ROUGE_N: Color32 = Color32::from_rgb(0xc9, 0x2a, 0x2a);
const CAMERA_BLEU: Color32 = Color32::from_rgb(0x0b, 0x6f, 0xb6);

// Dimensions structurelles de la maquette A2 (points PDF).
const HAUTEUR_ENTETE: f32 = 44.0;
const HAUTEUR_PIED: f32 = 12.0;
const HAUTEUR_TITRE_BLOC: f32 = 12.0;
const ECART_COL: f32 = 10.0;
const ECART_BLOCS_V: f32 = 8.0;
const HAUTEUR_BAS: f32 = 118.0;
const HAUTEUR_BANDEAU_LEGENDE_1: f32 = 18.0;
const HAUTEUR_BANDEAU_LEGENDE_2: f32 = 27.0;
const HAUTEUR_BANDEAU_MEDIA: f32 = 13.0;
const COTE_QR: f32 = 31.0;
const RAYON_CARTE: f32 = 3.0;
const PART_GAUCHE_HAUT: f32 = 0.66;
const PART_GAUCHE_BAS: f32 = 0.61;

/// Source altimétrique réellement utilisée pour le profil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceTerrainPdf {
    NuageLidarHd,
    MntLidarHd,
    RgeAlti,
}

impl SourceTerrainPdf {
    fn pastille(self) -> &'static str {
        match self {
            Self::NuageLidarHd | Self::MntLidarHd => "LiDAR HD",
            Self::RgeAlti => "RGE ALTI",
        }
    }

    fn sous_titre(self) -> &'static str {
        match self {
            Self::NuageLidarHd => "nuage LiDAR HD IGN",
            Self::MntLidarHd => "MNT LiDAR HD IGN",
            Self::RgeAlti => "MNT RGE ALTI IGN",
        }
    }

    fn libelle_tableau(self) -> &'static str {
        match self {
            Self::NuageLidarHd => "Nuage LiDAR HD IGN",
            Self::MntLidarHd => "MNT LiDAR HD IGN",
            Self::RgeAlti => "RGE ALTI IGN",
        }
    }
}

/// Données prêtes pour la génération du PDF A4 paysage (maquette A2).
pub(crate) struct DonneesPdf {
    pub lieu: Option<String>,
    pub voie: Option<String>,
    pub date_edition: String,
    pub date_photo: Option<String>,
    pub photo_id: String,
    pub lien_photo: String,
    pub position: Option<LonLat>,
    pub cap_deg: Option<f64>,
    pub hauteur_camera: f64,
    pub zone_m: f64,
    pub coupes_voisines: Vec<f64>,
    pub source_terrain: SourceTerrainPdf,
    pub cle_travers: Vec<Mot>,
    pub scene_travers: Scene,
    pub taille_scene: (f32, f32),
    pub graphique_long: Option<Graphique>,
    pub largeur_long: f32,
    pub resultats: Vec<LigneResultat>,
    pub vignette_photo: Option<Vec<u8>>,
    pub carte_situation: Option<FondSituationPdf>,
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

/// Génère un PDF A4 paysage vectoriel d'une page (style Trajecta, maquette A2).
pub fn encoder_pdf(donnees: &DonneesPdf) -> Result<Vec<u8>, String> {
    let polices = Polices::charger()?;
    let mut palette = Palette::clair();
    palette.fond = Color32::WHITE;
    let k_normal = KFont::new(Data::from(INTER_NORMAL), 0)
        .ok_or_else(|| "police PDF normale illisible".to_owned())?;
    let k_gras = KFont::new(Data::from(INTER_GRAS), 0)
        .ok_or_else(|| "police PDF grasse illisible".to_owned())?;
    let ctx = Ctx {
        polices,
        k_normal: &k_normal,
        k_gras: &k_gras,
    };
    let qr = QrCode::with_error_correction_level(donnees.lien_photo.as_bytes(), EcLevel::M).ok();

    let mut document = Document::new();
    let mut page = document
        .start_page_with(PageSettings::from_wh(LARGEUR_A4, HAUTEUR_A4).expect("format A4 valide"));

    let x0 = MARGE_X;
    let w = LARGEUR_A4 - 2.0 * MARGE_X;
    let y0 = MARGE_Y;
    let rect_qr;

    {
        let mut surface = page.surface();

        let (bas_entete, qr_rect) = dessiner_entete(
            &mut surface,
            &ctx,
            Zone::new(x0, y0, w, HAUTEUR_ENTETE),
            donnees,
            qr.as_ref(),
        );
        rect_qr = qr_rect;

        let y_pied = HAUTEUR_A4 - MARGE_Y - HAUTEUR_PIED;
        let y_bas_bloc = y_pied - 7.0 - HAUTEUR_BAS;
        let y_haut_titres = bas_entete + 7.0;
        let y_haut_corps = y_haut_titres + HAUTEUR_TITRE_BLOC;
        let h_haut_corps = (y_bas_bloc - 9.0 - y_haut_corps).max(120.0);

        // --- Zone haute : 66 % coupe en travers / 34 % contexte visuel ---
        let w_gauche = (w - ECART_COL) * PART_GAUCHE_HAUT;
        let x_droite = x0 + w_gauche + ECART_COL;
        let w_droite = w - w_gauche - ECART_COL;

        dessiner_bloc_travers(
            &mut surface,
            &ctx,
            &palette,
            Zone::new(x0, y_haut_titres, w_gauche, h_haut_corps),
            donnees,
        );
        dessiner_contexte_visuel(
            &mut surface,
            &ctx,
            x_droite,
            y_haut_titres,
            w_droite,
            h_haut_corps,
            donnees,
        );

        // --- Zone basse : 61 % profil en long / 39 % tableau des mesures ---
        let y_bas_corps = y_bas_bloc + HAUTEUR_TITRE_BLOC;
        let h_bas_corps = HAUTEUR_BAS - HAUTEUR_TITRE_BLOC;

        if let Some(long) = &donnees.graphique_long {
            let w_long = (w - ECART_COL) * PART_GAUCHE_BAS;
            let x_tab = x0 + w_long + ECART_COL;
            let w_tab = w - w_long - ECART_COL;

            dessiner_bloc_long(
                &mut surface,
                &ctx,
                &palette,
                Zone::new(x0, y_bas_bloc, w_long, h_bas_corps),
                long,
                donnees.largeur_long,
            );
            dessiner_tableau_mesures(
                &mut surface,
                &ctx,
                x_tab,
                y_bas_bloc,
                w_tab,
                h_bas_corps,
                donnees,
            );
        } else {
            dessiner_tableau_mesures(&mut surface, &ctx, x0, y_bas_bloc, w, h_bas_corps, donnees);
        }
        let _ = y_bas_corps;

        dessiner_pied(&mut surface, &ctx, x0, y_pied, w, &donnees.photo_id);
        surface.finish();
    }

    // Lien cliquable sur l'encadré QR vers la photo Panoramax.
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
            Target::Action(Action::Link(LinkAction::new(donnees.lien_photo.clone()))),
        );
        page.add_annotation(Annotation::new_link(
            annot,
            Some(donnees.lien_photo.clone()),
        ));
    }

    page.finish();
    document
        .finish()
        .map_err(|e| format!("génération du PDF impossible : {e:?}"))
}

// =========================================================================
// En-tête et pied de page (charte Trajecta)
// =========================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CartoucheStyle {
    fond: Color32,
    bord: Color32,
    texte: Color32,
}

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
    donnees: &DonneesPdf,
    qr: Option<&QrCode>,
) -> (f32, Option<Zone>) {
    let Zone {
        x: x0, y: y0, w, ..
    } = zone;
    let centre_y = y0 + HAUTEUR_ENTETE * 0.5 - 1.5;

    // 1. Cartouche routier à gauche (centré verticalement sur le couple titre + sous-titre).
    let mut tx = x0;
    if let Some(voie) = donnees.voie.as_deref().filter(|v| !v.trim().is_empty()) {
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

    // 2. Encadré QR code aligné exactement sur x0 + w.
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

    // 3. Métadonnées + pastille source à droite (alignées à droite avant le QR).
    let bx_droite = if rect_qr.is_some() {
        qr_box_x - 9.0
    } else {
        x0 + w
    };
    let mut largeur_meta =
        ctx.polices
            .largeur(&format!("Édition : {}", donnees.date_edition), 6.2, false);
    texte_droite(
        surface,
        ctx,
        &format!("Édition : {}", donnees.date_edition),
        bx_droite,
        y0 + 11.5,
        StyleTexte::new(6.2, false, TEXTE_3),
    );
    let y_pill = if let Some(date_photo) = &donnees.date_photo {
        let lib = format!("Photo : {date_photo}");
        largeur_meta = largeur_meta.max(ctx.polices.largeur(&lib, 6.2, false));
        texte_droite(
            surface,
            ctx,
            &lib,
            bx_droite,
            y0 + 19.5,
            StyleTexte::new(6.2, false, TEXTE_2),
        );
        y0 + 24.5
    } else {
        y0 + 17.5
    };
    let lib_source = donnees.source_terrain.pastille();
    let pw = ctx.polices.largeur(lib_source, 5.8, true) + 9.0;
    let ph = 11.0;
    largeur_meta = largeur_meta.max(pw);
    let zone_pill = Zone::new(bx_droite - pw, y_pill, pw, ph);
    rect_arrondi(
        surface,
        zone_pill,
        2.5,
        Some(BLEU_FOND),
        Some((BLEU_BORD, 0.7)),
    );
    texte_centre_boite(
        surface,
        ctx,
        lib_source,
        zone_pill,
        StyleTexte::new(5.8, true, BLEU),
    );

    // 4. Titre principal + sous-titre parfaitement alignés verticalement avec le cartouche.
    let largeur_titres = (bx_droite - largeur_meta - 10.0 - tx).max(80.0);
    let titre = match extraire_pr(donnees.lieu.as_deref()) {
        Some(pr) => format!("Profil en travers — {pr}"),
        None => "Profil en travers".to_owned(),
    };
    let sous_titre = construire_sous_titre(donnees);
    texte_tronque(
        surface,
        ctx,
        &titre,
        tx,
        centre_y - 1.0,
        largeur_titres,
        StyleTexte::new(12.2, true, ENCRE),
    );
    texte_tronque(
        surface,
        ctx,
        &sous_titre,
        tx,
        centre_y + 9.5,
        largeur_titres,
        StyleTexte::new(7.4, false, TEXTE_2),
    );

    // Filet inférieur épais 1,4 pt en ENCRE (signature Trajecta).
    ligne(
        surface,
        x0,
        y0 + HAUTEUR_ENTETE,
        x0 + w,
        y0 + HAUTEUR_ENTETE,
        ENCRE,
        1.4,
    );
    (y0 + HAUTEUR_ENTETE, rect_qr)
}

fn extraire_pr(lieu: Option<&str>) -> Option<String> {
    let lieu = lieu?;
    lieu.split('–')
        .map(str::trim)
        .find(|p| p.starts_with("PR"))
        .map(ToOwned::to_owned)
}

fn construire_sous_titre(donnees: &DonneesPdf) -> String {
    let mut parts = Vec::new();
    if let Some(lieu) = &donnees.lieu {
        let morceaux: Vec<&str> = lieu
            .split('–')
            .map(str::trim)
            .filter(|m| !m.is_empty() && !m.starts_with("PR"))
            .collect();
        if let Some(commune) = morceaux.last() {
            parts.push((*commune).to_owned());
        }
    }
    if let Some(pos) = donnees.position {
        parts.push(formater_coordonnees(pos));
    }
    parts.push(donnees.source_terrain.sous_titre().to_owned());
    parts.join(" · ")
}

fn formater_coordonnees(p: LonLat) -> String {
    let lat_ns = if p.lat >= 0.0 { 'N' } else { 'S' };
    let lon_eo = if p.lon >= 0.0 { 'E' } else { 'O' };
    format!(
        "{}° {lat_ns}, {}° {lon_eo}",
        nombre(p.lat.abs(), 5),
        nombre(p.lon.abs(), 5)
    )
}

fn dessiner_pied(surface: &mut Surface, ctx: &Ctx, x0: f32, y: f32, w: f32, photo_id: &str) {
    ligne(surface, x0, y, x0 + w, y, BORD, 0.5);
    let y_base = y_base_centree(ctx.polices, y + 1.5, HAUTEUR_PIED - 1.5, 5.9, false);
    texte(
        surface,
        ctx,
        "Visura — Profil en travers (IGN · Panoramax)",
        x0,
        y_base,
        StyleTexte::new(5.9, false, TEXTE_3),
    );
    let droite = if photo_id.is_empty() {
        "Page 1/1".to_owned()
    } else {
        format!("{photo_id} · Page 1/1")
    };
    texte_droite(
        surface,
        ctx,
        &droite,
        x0 + w,
        y_base,
        StyleTexte::new(5.9, true, TEXTE_2),
    );
}

fn dessiner_titre_bloc(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y: f32,
    w: f32,
    titre: &str,
    note: &str,
) -> f32 {
    let y_base = y_base_centree(ctx.polices, y, HAUTEUR_TITRE_BLOC - 2.0, 6.8, true);
    texte(
        surface,
        ctx,
        titre,
        x,
        y_base,
        StyleTexte::new(6.8, true, TEXTE_2),
    );
    if !note.is_empty() {
        texte_droite(
            surface,
            ctx,
            note,
            x + w,
            y_base,
            StyleTexte::new(6.1, false, TEXTE_3),
        );
    }
    y + HAUTEUR_TITRE_BLOC
}

// =========================================================================
// Zone haute gauche : Coupe en travers + bandeau légende en dessous
// =========================================================================

fn dessiner_bloc_travers(
    surface: &mut Surface,
    ctx: &Ctx,
    palette: &Palette,
    zone: Zone,
    donnees: &DonneesPdf,
) {
    let Zone {
        x,
        y: y_titres,
        w,
        h: h_corps,
    } = zone;
    let note = texte_note_zone(donnees.zone_m, &donnees.coupes_voisines);
    let y = dessiner_titre_bloc(surface, ctx, x, y_titres, w, "COUPE EN TRAVERS", &note);

    rect_arrondi(
        surface,
        Zone::new(x, y, w, h_corps),
        RAYON_CARTE,
        Some(Color32::WHITE),
        Some((BORD, 0.7)),
    );

    let rangees = repartir_cle_en_rangees(&donnees.cle_travers, ctx.polices, w - 16.0);
    let h_bandeau = if rangees.len() > 1 {
        HAUTEUR_BANDEAU_LEGENDE_2
    } else {
        HAUTEUR_BANDEAU_LEGENDE_1
    };

    let pad = 6.0;
    let h_graph = (h_corps - h_bandeau - 2.0 * pad).max(40.0);
    let w_graph = (w - 2.0 * pad).max(40.0);
    let k =
        (w_graph / donnees.taille_scene.0.max(1.0)).min(h_graph / donnees.taille_scene.1.max(1.0));
    let sw = donnees.taille_scene.0 * k;
    let sh = donnees.taille_scene.1 * k;
    let sx = x + pad + (w_graph - sw) * 0.5;
    let sy = y + pad + (h_graph - sh) * 0.5;

    dessiner_scene(surface, ctx, palette, &donnees.scene_travers, (sx, sy), k);

    // Bandeau de légende dynamique sous le graphique, aux coins bas arrondis.
    let y_leg = y + h_corps - h_bandeau;
    if let Some(path) = chemin_coins_bas_arrondis(
        x + 0.35,
        y_leg,
        w - 0.7,
        h_bandeau - 0.35,
        RAYON_CARTE - 0.3,
    ) {
        surface.set_fill(remplissage(FOND_BLOC));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
    ligne(surface, x, y_leg, x + w, y_leg, BORD, 0.6);
    dessiner_bandeau_legende(
        surface,
        ctx,
        palette,
        Zone::new(x + 8.0, y_leg, w - 16.0, h_bandeau),
        &rangees,
    );
}

fn texte_note_zone(zone_m: f64, coupes: &[f64]) -> String {
    let base = format!("Zone ±{} m", nombre(zone_m, 0));
    if coupes.is_empty() {
        return base;
    }
    let mut vals: Vec<f64> = coupes.iter().map(|c| c.abs()).collect();
    vals.sort_by(|a, b| a.total_cmp(b));
    vals.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    let liste: Vec<String> = vals.iter().map(|v| format!("±{}", nombre(*v, 0))).collect();
    format!("{base} · coupes {} m", liste.join(" / "))
}

const TAILLE_LEGENDE: f32 = 5.7;
const LONGUEUR_ECHANTILLON: f32 = 12.0;
const ECART_ECHANTILLON_MOT: f32 = 3.5;
const ECART_ENTRE_MOTS: f32 = 9.0;

fn repartir_cle_en_rangees<'a>(
    mots: &'a [Mot],
    polices: &Polices,
    largeur_max: f32,
) -> Vec<Vec<&'a Mot>> {
    let x_depart = polices.largeur("LÉGENDE :", TAILLE_LEGENDE, true) + 9.0;
    let mut rangees: Vec<Vec<&'a Mot>> = vec![Vec::new()];
    let mut cx = x_depart;
    for mot in mots {
        let w_item = LONGUEUR_ECHANTILLON
            + ECART_ECHANTILLON_MOT
            + polices.largeur(&mot.texte, TAILLE_LEGENDE, false);
        if cx > x_depart && cx + w_item > largeur_max && rangees.len() < 2 {
            rangees.push(Vec::new());
            cx = x_depart;
        }
        rangees.last_mut().expect("au moins une rangée").push(mot);
        cx += w_item + ECART_ENTRE_MOTS;
    }
    rangees
}

fn dessiner_bandeau_legende(
    surface: &mut Surface,
    ctx: &Ctx,
    palette: &Palette,
    zone: Zone,
    rangees: &[Vec<&Mot>],
) {
    let Zone { x, y, w, h } = zone;
    let titre = "LÉGENDE :";
    let x_depart = x + ctx.polices.largeur(titre, TAILLE_LEGENDE, true) + 9.0;
    let y_base_lbl = y_base_centree(ctx.polices, y, h, TAILLE_LEGENDE, true);
    texte(
        surface,
        ctx,
        titre,
        x,
        y_base_lbl,
        StyleTexte::new(TAILLE_LEGENDE, true, TEXTE_3),
    );

    let nb = rangees.len().max(1);
    let h_rangee = h / nb as f32;
    let style = StyleTexte::new(TAILLE_LEGENDE, false, TEXTE_2);

    for (r, rangee) in rangees.iter().enumerate() {
        let ry = y + r as f32 * h_rangee;
        let y_milieu = ry + h_rangee * 0.5;
        let y_base = y_base_centree(ctx.polices, ry, h_rangee, style.taille, false);
        let mut cx = x_depart;
        for mot in rangee {
            let w_txt = ctx.polices.largeur(&mot.texte, style.taille, false);
            if cx + LONGUEUR_ECHANTILLON + ECART_ECHANTILLON_MOT + w_txt > x + w {
                break;
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx, y_milieu);
            pb.line_to(cx + LONGUEUR_ECHANTILLON, y_milieu);
            if let Some(path) = pb.finish() {
                let ep = (mot.epaisseur * 0.72).clamp(0.9, 3.0);
                let tirets = mot.tirets.map(|(a, b)| (a * 0.65, b * 0.65));
                surface.set_fill(None);
                surface.set_stroke(trait_simple(palette.couleur(mot.encre), ep, tirets));
                surface.draw_path(&path);
            }
            texte(
                surface,
                ctx,
                &mot.texte,
                cx + LONGUEUR_ECHANTILLON + ECART_ECHANTILLON_MOT,
                y_base,
                style,
            );
            cx += LONGUEUR_ECHANTILLON + ECART_ECHANTILLON_MOT + w_txt + ECART_ENTRE_MOTS;
        }
    }
}

// =========================================================================
// Zone haute droite : Photo Panoramax + Plan IGN de situation
// =========================================================================

fn dessiner_contexte_visuel(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y_titres: f32,
    w: f32,
    h_corps: f32,
    donnees: &DonneesPdf,
) {
    let y = dessiner_titre_bloc(
        surface,
        ctx,
        x,
        y_titres,
        w,
        "CONTEXTE VISUEL",
        "Photo & plan",
    );
    let h_vignette = (h_corps - ECART_BLOCS_V) * 0.5;
    let y_carte = y + h_vignette + ECART_BLOCS_V;

    // 1. Photo Panoramax
    let gauche_photo = match &donnees.date_photo {
        Some(d) => format!("Photo Panoramax · {d}"),
        None => "Photo Panoramax".to_owned(),
    };
    let droite_photo = donnees
        .cap_deg
        .map(|c| format!("Cap {}°", nombre(c.rem_euclid(360.0), 0)))
        .unwrap_or_default();
    dessiner_vignette_photo(
        surface,
        ctx,
        Zone::new(x, y, w, h_vignette),
        donnees.vignette_photo.as_deref(),
        &gauche_photo,
        &droite_photo,
    );

    // 2. Plan IGN de situation
    let droite_carte = donnees
        .carte_situation
        .as_ref()
        .map(|c| {
            let h_img = h_vignette - HAUTEUR_BANDEAU_MEDIA;
            let brute = metres_par_pt_carte(&c.projection, w, h_img) * (72.0 / 0.0254);
            let arrondie = ((brute / 1_000.0).round() as i64).max(1) * 1_000;
            format!("~1/{}", formater_milliers(arrondie))
        })
        .unwrap_or_default();
    dessiner_vignette_carte(
        surface,
        ctx,
        Zone::new(x, y_carte, w, h_vignette),
        donnees.carte_situation.as_ref(),
        "Situation IGN",
        &droite_carte,
    );
}

/// Taille à laquelle une image `iw × ih` couvre la zone `w × h`, sans déformation : ce qui dépasse
/// est rogné.
fn taille_couvrante(iw: f32, ih: f32, w: f32, h: f32) -> (f32, f32) {
    let k = (w / iw).max(h / ih);
    (iw * k, ih * k)
}

/// Résolution de la carte de situation telle qu'elle est dessinée dans la zone `w × h_img`.
fn metres_par_pt_carte(projection: &ProjectionCarte, w: f32, h_img: f32) -> f64 {
    let (largeur_dessinee, _) = taille_couvrante(
        LARGEUR_VIGNETTE_PX as f32,
        HAUTEUR_VIGNETTE_PX as f32,
        w,
        h_img,
    );
    projection.metres_par_pt(largeur_dessinee)
}

fn dessiner_vignette_photo(
    surface: &mut Surface,
    ctx: &Ctx,
    zone: Zone,
    jpeg: Option<&[u8]>,
    legende_g: &str,
    legende_d: &str,
) {
    let Zone { x, y, w, h } = zone;
    let h_img = (h - HAUTEUR_BANDEAU_MEDIA).max(10.0);
    if let Some(clip) = chemin_rect_arrondi(x, y, w, h, RAYON_CARTE) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        if let Some(octets) = jpeg
            && dessiner_image_jpeg_couvre(surface, octets, x, y, w, h_img).is_ok()
        {
            // image dessinée
        } else {
            remplir_rect(surface, x, y, w, h_img, FOND_BLOC);
            texte_centre_boite(
                surface,
                ctx,
                "Photo non disponible",
                Zone::new(x, y, w, h_img),
                StyleTexte::new(6.8, false, TEXTE_3),
            );
        }
        dessiner_bandeau_media(
            surface,
            ctx,
            Zone::new(x, y + h_img, w, HAUTEUR_BANDEAU_MEDIA),
            legende_g,
            legende_d,
        );
        surface.pop();
    }
    rect_arrondi(surface, zone, RAYON_CARTE, None, Some((BORD, 0.7)));
}

fn dessiner_vignette_carte(
    surface: &mut Surface,
    ctx: &Ctx,
    zone: Zone,
    fond: Option<&FondSituationPdf>,
    legende_g: &str,
    legende_d: &str,
) {
    let Zone { x, y, w, h } = zone;
    let h_img = (h - HAUTEUR_BANDEAU_MEDIA).max(10.0);
    if let Some(clip) = chemin_rect_arrondi(x, y, w, h, RAYON_CARTE) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        let img_ok = fond.and_then(|f| f.jpeg.as_deref()).is_some_and(|octets| {
            dessiner_image_jpeg_couvre(surface, octets, x, y, w, h_img).is_ok()
        });
        if !img_ok {
            remplir_rect(surface, x, y, w, h_img, FOND_CARTE_VIDE);
            if fond.is_none() {
                texte_centre_boite(
                    surface,
                    ctx,
                    "Plan IGN non disponible",
                    Zone::new(x, y, w, h_img),
                    StyleTexte::new(6.8, false, TEXTE_3),
                );
            }
        }

        if let Some(f) = fond {
            let (u, v) = f.projection.projeter(f.position);
            let px = x + u * w;
            let py = y + v * h_img;
            if let Some(cap) = f.cap_deg {
                dessiner_cone_visee(surface, px, py, cap);
            }
            // Repère photo : disque bleu cerclé blanc.
            let mut pb = PathBuilder::new();
            ajouter_cercle(&mut pb, px, py, 3.8);
            if let Some(path) = pb.finish() {
                surface.set_fill(remplissage(CAMERA_BLEU));
                surface.set_stroke(trait_simple(Color32::WHITE, 1.3, None));
                surface.draw_path(&path);
            }
            dessiner_fleche_nord(surface, x + 13.0, y + 13.0);
            dessiner_echelle_carte(
                surface,
                ctx,
                x + w - 7.0,
                y + h_img - 6.0,
                metres_par_pt_carte(&f.projection, w, h_img),
            );
            dessiner_communes_bords(surface, ctx, x, y, w, h_img, &f.communes_bords);
        }

        dessiner_bandeau_media(
            surface,
            ctx,
            Zone::new(x, y + h_img, w, HAUTEUR_BANDEAU_MEDIA),
            legende_g,
            legende_d,
        );
        surface.pop();
    }
    rect_arrondi(surface, zone, RAYON_CARTE, None, Some((BORD, 0.7)));
}

fn dessiner_cone_visee(surface: &mut Surface, cx: f32, cy: f32, cap_deg: f64) {
    let rad = cap_deg.to_radians();
    let demi = 28.0_f64.to_radians();
    let r = 20.0_f32;
    let x1 = cx + (rad - demi).sin() as f32 * r;
    let y1 = cy - (rad - demi).cos() as f32 * r;
    let x2 = cx + (rad + demi).sin() as f32 * r;
    let y2 = cy - (rad + demi).cos() as f32 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy);
    pb.line_to(x1, y1);
    pb.line_to(x2, y2);
    pb.close();
    if let Some(path) = pb.finish() {
        surface.set_fill(remplissage(Color32::from_rgba_unmultiplied(
            0x0b, 0x6f, 0xb6, 0x45,
        )));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
}

fn dessiner_fleche_nord(surface: &mut Surface, cx: f32, cy: f32) {
    let mut pb = PathBuilder::new();
    ajouter_cercle(&mut pb, cx, cy, 8.0);
    if let Some(path) = pb.finish() {
        surface.set_fill(remplissage(Color32::from_rgba_unmultiplied(
            255, 255, 255, 232,
        )));
        surface.set_stroke(trait_simple(BORD, 0.6, None));
        surface.draw_path(&path);
    }
    let mut fl = PathBuilder::new();
    fl.move_to(cx, cy - 5.2);
    fl.line_to(cx + 2.8, cy + 2.6);
    fl.line_to(cx, cy + 0.8);
    fl.line_to(cx - 2.8, cy + 2.6);
    fl.close();
    if let Some(path) = fl.finish() {
        surface.set_fill(remplissage(ENCRE));
        surface.set_stroke(None);
        surface.draw_path(&path);
    }
}

fn choisir_echelle_m(metres_par_pt: f64, largeur_max_pt: f32) -> (f64, f32) {
    let candidats = [500.0, 1_000.0, 2_000.0, 5_000.0];
    let mut retenu = 1_000.0;
    for &c in &candidats {
        let w = (c / metres_par_pt.max(1e-6)) as f32;
        if w <= largeur_max_pt && w >= 18.0 {
            retenu = c;
        }
    }
    let w = (retenu / metres_par_pt.max(1e-6)) as f32;
    (retenu, w.clamp(18.0, largeur_max_pt))
}

fn dessiner_echelle_carte(
    surface: &mut Surface,
    ctx: &Ctx,
    x_droite: f32,
    y_bas: f32,
    metres_par_pt: f64,
) {
    let (long_m, bw) = choisir_echelle_m(metres_par_pt, 54.0);
    let bx = x_droite - bw;
    let by = y_bas - 3.2;
    rect_arrondi(
        surface,
        Zone::new(bx - 4.0, by - 9.0, bw + 8.0, 14.0),
        2.0,
        Some(Color32::from_rgba_unmultiplied(255, 255, 255, 224)),
        None,
    );
    remplir_rect(surface, bx, by, bw * 0.5, 3.0, ENCRE);
    remplir_rect(surface, bx + bw * 0.5, by, bw * 0.5, 3.0, Color32::WHITE);
    if let Some(rect) = Rect::from_xywh(bx, by, bw, 3.0) {
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        if let Some(path) = pb.finish() {
            surface.set_fill(None);
            surface.set_stroke(trait_simple(ENCRE, 0.55, None));
            surface.draw_path(&path);
        }
    }
    let libelle = if long_m >= 1_000.0 {
        format!("{} km", nombre(long_m / 1_000.0, 0))
    } else {
        format!("{} m", nombre(long_m, 0))
    };
    texte(
        surface,
        ctx,
        "0",
        bx,
        by - 2.0,
        StyleTexte::new(5.2, true, ENCRE),
    );
    texte_droite(
        surface,
        ctx,
        &libelle,
        bx + bw,
        by - 2.0,
        StyleTexte::new(5.2, true, ENCRE),
    );
}

fn dessiner_communes_bords(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    communes: &[CommuneBord],
) {
    let style = StyleTexte::new(5.6, true, ENCRE);
    let ph = 12.0;
    let marge = 5.0;
    for c in communes.iter().take(2) {
        let fleche = fleche_direction(c.dx, c.dy);
        let texte_brut = if c.dx < 0.0 {
            format!("{fleche} {}", c.nom)
        } else {
            format!("{} {fleche}", c.nom)
        };
        let pw = (ctx.polices.largeur(&texte_brut, style.taille, true) + 9.0).min(w * 0.48);
        let px = if c.dx < 0.0 {
            x + marge
        } else {
            x + w - marge - pw
        };
        // Évite le nord (haut gauche) et l'échelle (bas droite).
        let py = if c.dx < 0.0 {
            if c.dy < -0.3 {
                y + 25.0
            } else {
                y + h - marge - ph
            }
        } else if c.dy > 0.3 {
            y + h - marge - ph - 18.0
        } else {
            y + marge
        };
        rect_arrondi(
            surface,
            Zone::new(px, py, pw, ph),
            2.5,
            Some(Color32::from_rgba_unmultiplied(255, 255, 255, 240)),
            Some((BORD_FORT, 0.7)),
        );
        texte_centre_boite_tronque(
            surface,
            ctx,
            &texte_brut,
            Zone::new(px + 3.0, py, pw - 6.0, ph),
            style,
        );
    }
}

fn fleche_direction(dx: f32, dy: f32) -> &'static str {
    let angle = dy.atan2(dx).to_degrees();
    if (-22.5..22.5).contains(&angle) {
        "→"
    } else if (22.5..67.5).contains(&angle) {
        "↘"
    } else if (67.5..112.5).contains(&angle) {
        "↓"
    } else if (112.5..157.5).contains(&angle) {
        "↙"
    } else if (-67.5..-22.5).contains(&angle) {
        "↗"
    } else if (-112.5..-67.5).contains(&angle) {
        "↑"
    } else if (-157.5..-112.5).contains(&angle) {
        "↖"
    } else {
        "←"
    }
}

fn dessiner_bandeau_media(
    surface: &mut Surface,
    ctx: &Ctx,
    zone: Zone,
    gauche: &str,
    droite: &str,
) {
    let Zone { x, y, w, h } = zone;
    remplir_rect(surface, x, y, w, h, FOND_ENTETE_TAB);
    ligne(surface, x, y, x + w, y, BORD, 0.6);
    let y_base = y_base_centree(ctx.polices, y, h, 5.5, true);
    let wd = if droite.is_empty() {
        0.0
    } else {
        ctx.polices.largeur(droite, 5.3, false) + 6.0
    };
    texte_tronque(
        surface,
        ctx,
        gauche,
        x + 6.0,
        y_base,
        (w - 12.0 - wd).max(20.0),
        StyleTexte::new(5.5, true, TEXTE_2),
    );
    if !droite.is_empty() {
        texte_droite(
            surface,
            ctx,
            droite,
            x + w - 6.0,
            y_base,
            StyleTexte::new(5.3, false, TEXTE_3),
        );
    }
}

// =========================================================================
// Zone basse : Profil en long + Tableau synthétique des mesures
// =========================================================================

fn dessiner_bloc_long(
    surface: &mut Surface,
    ctx: &Ctx,
    palette: &Palette,
    zone: Zone,
    long: &Graphique,
    largeur_long: f32,
) {
    let Zone {
        x,
        y: y_titres,
        w,
        h: h_corps,
    } = zone;
    let y = dessiner_titre_bloc(
        surface,
        ctx,
        x,
        y_titres,
        w,
        "PROFIL EN LONG",
        "Axe de la route",
    );
    rect_arrondi(
        surface,
        Zone::new(x, y, w, h_corps),
        RAYON_CARTE,
        Some(Color32::WHITE),
        Some((BORD, 0.7)),
    );
    let pad = 5.0;
    let w_avail = (w - 2.0 * pad).max(20.0);
    let h_avail = (h_corps - 2.0 * pad).max(20.0);
    let k = (w_avail / largeur_long.max(1.0)).min(h_avail / long.hauteur.max(1.0));
    let sw = largeur_long * k;
    let sh = long.hauteur * k;
    let sx = x + pad + (w_avail - sw) * 0.5;
    let sy = y + pad + (h_avail - sh) * 0.5;
    dessiner_graphique_long(surface, ctx, palette, long, largeur_long, (sx, sy), k);
}

fn dessiner_tableau_mesures(
    surface: &mut Surface,
    ctx: &Ctx,
    x: f32,
    y_titres: f32,
    w: f32,
    h_corps: f32,
    donnees: &DonneesPdf,
) {
    let y = dessiner_titre_bloc(
        surface,
        ctx,
        x,
        y_titres,
        w,
        "MESURES",
        "Dans le sens de la photo",
    );
    let lignes = construire_lignes_tableau(donnees);
    let h_entete = 14.0;
    let col_cle = (w * 0.25).clamp(52.0, 88.0);
    let col_val = (w - col_cle - 16.0).max(40.0);
    let h_ligne = ((h_corps - h_entete) / lignes.len().max(1) as f32).min(20.0);
    let taille_base: f32 = if lignes.len() > 6 { 5.8 } else { 6.3 };
    let taille = taille_base.min((h_ligne / 1.35).max(4.0));

    if let Some(clip) = chemin_rect_arrondi(x, y, w, h_corps, RAYON_CARTE) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        remplir_rect(surface, x, y, w, h_corps, Color32::WHITE);
        remplir_rect(surface, x, y, w, h_entete, FOND_ENTETE_TAB);
        ligne(surface, x, y + h_entete, x + w, y + h_entete, BORD, 0.7);

        let y_entete = y_base_centree(ctx.polices, y, h_entete, 5.5, true);
        texte(
            surface,
            ctx,
            "PARAMÈTRE",
            x + 7.0,
            y_entete,
            StyleTexte::new(5.5, true, TEXTE_2),
        );
        texte(
            surface,
            ctx,
            "VALEUR",
            x + col_cle + 9.0,
            y_entete,
            StyleTexte::new(5.5, true, TEXTE_2),
        );

        let interligne = taille * 1.25;
        for (i, (cle, val)) in lignes.iter().enumerate() {
            let ly = y + h_entete + i as f32 * h_ligne;
            if i > 0 {
                ligne(surface, x, ly, x + w, ly, BORD_LIGNE, 0.55);
            }
            let morceaux = [Morceau {
                texte: val.clone(),
                gras: false,
                couleur: ENCRE,
            }];
            let decoupees =
                couper_en_lignes(&morceaux, col_val, |t, g| ctx.polices.largeur(t, taille, g));
            let nb = decoupees.len().min(2);
            let h_bloc = nb as f32 * interligne;
            let y_depart = ly + (h_ligne - h_bloc) * 0.5;
            let y_cle = y_base_centree(ctx.polices, ly, h_ligne, taille, true);
            texte_tronque(
                surface,
                ctx,
                cle,
                x + 7.0,
                y_cle,
                col_cle - 4.0,
                StyleTexte::new(taille, true, TEXTE_2),
            );
            for (j, ligne_placee) in decoupees.iter().take(nb).enumerate() {
                let y_val = y_base_centree(
                    ctx.polices,
                    y_depart + j as f32 * interligne,
                    interligne,
                    taille,
                    false,
                );
                let mut texte_ligne = String::new();
                for m in ligne_placee {
                    texte_ligne.push_str(&m.texte);
                }
                if j + 1 == nb && decoupees.len() > nb {
                    texte_tronque(
                        surface,
                        ctx,
                        &format!("{texte_ligne}…"),
                        x + col_cle + 9.0,
                        y_val,
                        col_val,
                        StyleTexte::new(taille, false, ENCRE),
                    );
                } else {
                    texte(
                        surface,
                        ctx,
                        &texte_ligne,
                        x + col_cle + 9.0,
                        y_val,
                        StyleTexte::new(taille, false, ENCRE),
                    );
                }
            }
        }
        surface.pop();
    }
    rect_arrondi(
        surface,
        Zone::new(x, y, w, h_corps),
        RAYON_CARTE,
        None,
        Some((BORD, 0.7)),
    );
}

/// Construit les lignes factuelles du tableau (sans aucun point de vigilance).
fn construire_lignes_tableau(donnees: &DonneesPdf) -> Vec<(String, String)> {
    let mut lignes = Vec::new();
    for res in &donnees.resultats {
        if res.vigilance {
            continue;
        }
        let titre = match res.titre {
            "Largeur de la plateforme" => "Plateforme",
            "Dévers de la plateforme" => "Dévers",
            "Hauteur de chute du tablier" => "Hauteur tablier",
            autre => autre,
        };
        lignes.push((titre.to_owned(), res.texte.clone()));
    }
    let source = donnees.source_terrain.libelle_tableau();
    lignes.push((
        "Source".to_owned(),
        format!("{source} · caméra {} m", nombre(donnees.hauteur_camera, 2)),
    ));
    lignes
}

// =========================================================================
// Rendu vectoriel des scènes (profil en travers et profil en long)
// =========================================================================

fn dessiner_scene(
    surface: &mut Surface,
    ctx: &Ctx,
    palette: &Palette,
    scene: &Scene,
    (x, y): (f32, f32),
    echelle: f32,
) {
    surface.push_transform(&Transform::from_row(echelle, 0.0, 0.0, echelle, x, y));
    if let Some(clip) = chemin_boite(&scene.cadre.boite) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        for forme in &scene.formes {
            dessiner_forme_pdf(surface, palette, forme);
        }
        surface.pop();
    }
    for forme in &scene.formes_de_la_cle {
        dessiner_forme_pdf(surface, palette, forme);
    }
    for texte in &scene.textes {
        dessiner_texte_scene_pdf(
            surface,
            palette,
            ctx.polices,
            ctx.k_normal,
            ctx.k_gras,
            texte,
        );
    }
    surface.pop();
}

fn dessiner_graphique_long(
    surface: &mut Surface,
    ctx: &Ctx,
    palette: &Palette,
    long: &Graphique,
    largeur_long: f32,
    (x, y): (f32, f32),
    echelle: f32,
) {
    surface.push_transform(&Transform::from_row(echelle, 0.0, 0.0, echelle, x, y));
    let boite = Boite {
        gauche: crate::profil::en_long::MARGE_GAUCHE,
        haut: 0.0,
        droite: largeur_long - crate::profil::en_long::MARGE_DROITE,
        bas: long.hauteur,
    };
    if let Some(clip) = chemin_boite(&boite) {
        surface.push_clip_path(&clip, &FillRule::NonZero);
        for forme in &long.formes {
            dessiner_forme_pdf(surface, palette, forme);
        }
        surface.pop();
    }
    for texte in &long.textes {
        dessiner_texte_scene_pdf(
            surface,
            palette,
            ctx.polices,
            ctx.k_normal,
            ctx.k_gras,
            texte,
        );
    }
    surface.pop();
}

fn dessiner_forme_pdf(surface: &mut Surface, palette: &Palette, forme: &Forme) {
    match forme {
        Forme::Trait {
            points,
            epaisseur,
            encre,
            tirets,
            ..
        } => {
            if let Some(path) = chemin_polyligne_pdf(points, false) {
                surface.set_fill(None);
                surface.set_stroke(trait_simple(palette.couleur(*encre), *epaisseur, *tirets));
                surface.draw_path(&path);
            }
        }
        Forme::Surface { ligne, bas, encre } => {
            if ligne.len() < 2 {
                return;
            }
            let mut pb = PathBuilder::new();
            pb.move_to(ligne[0].0, ligne[0].1);
            for &(px, py) in &ligne[1..] {
                pb.line_to(px, py);
            }
            if let Some(dernier) = ligne.last() {
                pb.line_to(dernier.0, *bas);
            }
            pb.line_to(ligne[0].0, *bas);
            pb.close();
            if let Some(path) = pb.finish() {
                surface.set_fill(remplissage(palette.couleur(*encre)));
                surface.set_stroke(None);
                surface.draw_path(&path);
            }
        }
        Forme::Triangle(sommets, encre) => {
            if let Some(path) = chemin_polyligne_pdf(sommets, true) {
                surface.set_fill(remplissage(palette.couleur(*encre)));
                surface.set_stroke(None);
                surface.draw_path(&path);
            }
        }
        Forme::Disque {
            centre,
            rayon,
            encre,
        } => {
            let mut pb = PathBuilder::new();
            ajouter_cercle(&mut pb, centre.0, centre.1, *rayon);
            if let Some(path) = pb.finish() {
                surface.set_fill(remplissage(palette.couleur(*encre)));
                surface.set_stroke(trait_simple(palette.fond, 1.0, None));
                surface.draw_path(&path);
            }
        }
        Forme::Carre {
            centre,
            cote,
            encre,
        } => {
            let demi = *cote * 0.5;
            if let Some(rect) = Rect::from_xywh(centre.0 - demi, centre.1 - demi, *cote, *cote) {
                let mut pb = PathBuilder::new();
                pb.push_rect(rect);
                if let Some(path) = pb.finish() {
                    surface.set_fill(remplissage(palette.couleur(*encre)));
                    surface.set_stroke(trait_simple(
                        Color32::from_rgb(0x5f, 0x63, 0x68),
                        1.0,
                        None,
                    ));
                    surface.draw_path(&path);
                }
            }
        }
        Forme::Encadre(boite, encre) => {
            if let Some(path) = chemin_boite(boite) {
                surface.set_fill(remplissage(palette.fond));
                surface.set_stroke(trait_simple(palette.couleur(*encre), 1.5, None));
                surface.draw_path(&path);
            }
        }
    }
}

fn dessiner_texte_scene_pdf(
    surface: &mut Surface,
    palette: &Palette,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    texte_scene: &Texte,
) {
    let contenu = &texte_scene.ligne.texte;
    if contenu.is_empty() {
        return;
    }
    let taille = texte_scene.ligne.police.taille;
    let gras = texte_scene.ligne.police.grasse;
    let largeur = polices.largeur(contenu, taille, gras);
    let x = match texte_scene.align {
        Align::Debut => texte_scene.place.0,
        Align::Milieu => texte_scene.place.0 - largeur * 0.5,
        Align::Fin => texte_scene.place.0 - largeur,
    };
    let scaled = polices.font(gras).as_scaled(polices.echelle(taille, gras));
    let y_base = texte_scene.place.1 + (scaled.ascent() + scaled.descent()) * 0.5;

    if texte_scene.sur_fond {
        let hauteur = scaled.ascent() - scaled.descent();
        if let Some(rect) = Rect::from_xywh(
            x - 2.0,
            texte_scene.place.1 - hauteur * 0.5,
            largeur + 4.0,
            hauteur,
        ) {
            let mut pb = PathBuilder::new();
            pb.push_rect(rect);
            if let Some(path) = pb.finish() {
                surface.set_fill(remplissage(Color32::from_rgba_unmultiplied(
                    255, 255, 255, 217,
                )));
                surface.set_stroke(None);
                surface.draw_path(&path);
            }
        }
    }

    let font = if gras { k_gras } else { k_normal };
    surface.set_fill(remplissage(palette.couleur(texte_scene.ligne.encre)));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy(x, y_base),
        font.clone(),
        taille,
        contenu,
        false,
        TextDirection::Auto,
    );
}

// =========================================================================
// Primitives d'alignement, texte, QR code, images et tracés
// =========================================================================

fn formater_milliers(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    if n < 0 {
        out.push('-');
    }
    out.chars().rev().collect()
}

/// Ligne de base centrée verticalement dans `[y_top, y_top + h]` d'après les métriques `ab_glyph`.
fn y_base_centree(polices: &Polices, y_top: f32, h: f32, taille: f32, gras: bool) -> f32 {
    let scaled = polices.font(gras).as_scaled(polices.echelle(taille, gras));
    y_top + h * 0.5 + (scaled.ascent() + scaled.descent()) * 0.5
}

fn texte(surface: &mut Surface, ctx: &Ctx, s: &str, x: f32, y_base: f32, style: StyleTexte) {
    if s.is_empty() {
        return;
    }
    let font = if style.gras { ctx.k_gras } else { ctx.k_normal };
    surface.set_fill(remplissage(style.couleur));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy(x, y_base),
        font.clone(),
        style.taille,
        s,
        false,
        TextDirection::Auto,
    );
}

fn texte_droite(
    surface: &mut Surface,
    ctx: &Ctx,
    s: &str,
    x_fin: f32,
    y_base: f32,
    style: StyleTexte,
) {
    let w = ctx.polices.largeur(s, style.taille, style.gras);
    texte(surface, ctx, s, x_fin - w, y_base, style);
}

fn texte_centre_boite(surface: &mut Surface, ctx: &Ctx, s: &str, zone: Zone, style: StyleTexte) {
    let lw = ctx.polices.largeur(s, style.taille, style.gras);
    let y_base = y_base_centree(ctx.polices, zone.y, zone.h, style.taille, style.gras);
    texte(surface, ctx, s, zone.x + (zone.w - lw) * 0.5, y_base, style);
}

fn texte_centre_boite_tronque(
    surface: &mut Surface,
    ctx: &Ctx,
    s: &str,
    zone: Zone,
    style: StyleTexte,
) {
    let t = tronquer_texte(ctx.polices, s, zone.w, style.taille, style.gras);
    texte_centre_boite(surface, ctx, &t, zone, style);
}

fn texte_tronque(
    surface: &mut Surface,
    ctx: &Ctx,
    s: &str,
    x: f32,
    y_base: f32,
    largeur_max: f32,
    style: StyleTexte,
) {
    let t = tronquer_texte(ctx.polices, s, largeur_max, style.taille, style.gras);
    texte(surface, ctx, &t, x, y_base, style);
}

fn tronquer_texte(polices: &Polices, s: &str, largeur_max: f32, taille: f32, gras: bool) -> String {
    if polices.largeur(s, taille, gras) <= largeur_max {
        return s.to_owned();
    }
    let mut coupe = s.to_owned();
    while !coupe.is_empty() {
        coupe.pop();
        let essai = format!("{coupe}…");
        if polices.largeur(&essai, taille, gras) <= largeur_max {
            return essai;
        }
    }
    String::new()
}

fn dessiner_qr(surface: &mut Surface, qr: &QrCode, x: f32, y: f32, cote: f32) {
    let n = qr.width();
    if n == 0 {
        return;
    }
    let pas = cote / n as f32;
    let mut pb = PathBuilder::new();
    for row in 0..n {
        for col in 0..n {
            if qr[(col, row)] == QrColor::Dark
                && let Some(rect) = Rect::from_xywh(
                    x + col as f32 * pas,
                    y + row as f32 * pas,
                    pas + 0.04,
                    pas + 0.04,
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

fn dessiner_image_jpeg_couvre(
    surface: &mut Surface,
    octets_jpeg: &[u8],
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Result<(), String> {
    let img = Image::from_jpeg(Data::from(octets_jpeg.to_vec()), true)
        .map_err(|e| format!("image JPEG invalide : {e}"))?;
    let (iw, ih) = img.size();
    if iw == 0 || ih == 0 {
        return Err("image JPEG vide".to_owned());
    }
    let (dw, dh) = taille_couvrante(iw as f32, ih as f32, w, h);
    let ox = x + (w - dw) * 0.5;
    let oy = y + (h - dh) * 0.5;
    let Some(taille) = Size::from_wh(dw, dh) else {
        return Err("dimensions image invalides".to_owned());
    };
    if let Some(clip) = Rect::from_xywh(x, y, w, h) {
        let mut pb = PathBuilder::new();
        pb.push_rect(clip);
        if let Some(path) = pb.finish() {
            surface.push_clip_path(&path, &FillRule::NonZero);
            surface.push_transform(&Transform::from_translate(ox, oy));
            surface.draw_image(img, taille);
            surface.pop();
            surface.pop();
            return Ok(());
        }
    }
    surface.push_transform(&Transform::from_translate(ox, oy));
    surface.draw_image(img, taille);
    surface.pop();
    Ok(())
}

fn remplir_rect(surface: &mut Surface, x: f32, y: f32, w: f32, h: f32, couleur: Color32) {
    if let Some(rect) = Rect::from_xywh(x, y, w.max(0.0), h.max(0.0)) {
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        if let Some(path) = pb.finish() {
            surface.set_fill(remplissage(couleur));
            surface.set_stroke(None);
            surface.draw_path(&path);
        }
    }
}

fn rect_arrondi(
    surface: &mut Surface,
    zone: Zone,
    r: f32,
    fond: Option<Color32>,
    bord: Option<(Color32, f32)>,
) {
    if let Some(path) = chemin_rect_arrondi(zone.x, zone.y, zone.w, zone.h, r) {
        surface.set_fill(fond.and_then(remplissage));
        surface.set_stroke(bord.and_then(|(c, ep)| trait_simple(c, ep, None)));
        surface.draw_path(&path);
    }
}

fn chemin_rect_arrondi(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<krilla::geom::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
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

fn chemin_coins_bas_arrondis(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<krilla::geom::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x, y);
    pb.line_to(x + w, y);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.close();
    pb.finish()
}

fn ligne(surface: &mut Surface, x1: f32, y1: f32, x2: f32, y2: f32, couleur: Color32, ep: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(path) = pb.finish() {
        surface.set_fill(None);
        surface.set_stroke(trait_simple(couleur, ep, None));
        surface.draw_path(&path);
    }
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

fn chemin_boite(boite: &Boite) -> Option<krilla::geom::Path> {
    let w = (boite.droite - boite.gauche).max(0.0);
    let h = (boite.bas - boite.haut).max(0.0);
    let rect = Rect::from_xywh(boite.gauche, boite.haut, w, h)?;
    let mut pb = PathBuilder::new();
    pb.push_rect(rect);
    pb.finish()
}

fn chemin_polyligne_pdf(points: &[Point], fermer: bool) -> Option<krilla::geom::Path> {
    if points.len() < 2 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for &(px, py) in &points[1..] {
        pb.line_to(px, py);
    }
    if fermer {
        pb.close();
    }
    pb.finish()
}

fn remplissage(c: Color32) -> Option<Fill> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Some(Fill {
        paint: rgb::Color::new(r, g, b).into(),
        opacity: NormalizedF32::new(f32::from(a) / 255.0).unwrap_or(NormalizedF32::ONE),
        rule: FillRule::NonZero,
    })
}

fn trait_simple(c: Color32, epaisseur: f32, tirets: Option<(f32, f32)>) -> Option<Stroke> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Some(Stroke {
        paint: rgb::Color::new(r, g, b).into(),
        width: epaisseur,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        opacity: NormalizedF32::new(f32::from(a) / 255.0).unwrap_or(NormalizedF32::ONE),
        dash: tirets.map(|(t, v)| StrokeDash {
            array: vec![t, v],
            offset: 0.0,
        }),
        ..Stroke::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::Cas;
    use crate::profil::{en_long, legende, scene};

    const UUID: &str = "7af95369-e007-4f15-b189-a908a82a78c7";

    #[test]
    fn le_pdf_a2_est_une_page_paysage_avec_lien_et_sans_vigilance() {
        let cas = Cas::en_remblai();
        let sujet = cas.sujet();
        let polices = Polices::charger().expect("polices");
        let largeur = 760.0;
        let taille_scene = (largeur, 440.0);
        let scene_travers =
            scene::composer_travers_sans_cle(&sujet, taille_scene, &|t, p| polices.mesurer(t, p))
                .expect("scène travers");
        let cle_travers = scene::mots_de_la_cle(&sujet)
            .into_iter()
            .filter(|m| m.montre)
            .collect();
        let graphique_long =
            en_long::composer(&sujet, largeur, 155.0, &|t, p| polices.mesurer(t, p));

        let octets = encoder_pdf(&DonneesPdf {
            lieu: Some("D974 – PR 12 +0450 – Savigny-lès-Beaune".to_owned()),
            voie: Some("D974".to_owned()),
            date_edition: "30/12/2026".to_owned(),
            date_photo: Some("14/06/2025".to_owned()),
            photo_id: UUID.to_owned(),
            lien_photo: format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}"),
            position: Some(LonLat {
                lon: 4.81873,
                lat: 47.06241,
            }),
            cap_deg: Some(142.0),
            hauteur_camera: 1.62,
            zone_m: 15.0,
            coupes_voisines: vec![5.0, 10.0],
            source_terrain: SourceTerrainPdf::NuageLidarHd,
            cle_travers,
            scene_travers,
            taille_scene,
            graphique_long,
            largeur_long: largeur,
            resultats: legende::resultats(&sujet),
            vignette_photo: None,
            carte_situation: None,
        })
        .expect("PDF A2 généré");

        let texte = String::from_utf8_lossy(&octets);
        assert!(texte.starts_with("%PDF-"));
        assert!(texte.contains("/Count 1"));
        assert!(texte.contains(&format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")));
        assert!(texte.contains("/Link") && texte.contains("/URI"));
    }

    #[test]
    fn le_cartouche_colore_selon_le_type_de_route() {
        let (lib_d, style_d) = parser_cartouche("D974");
        assert_eq!(lib_d, "D 974");
        assert_eq!(style_d.fond, JAUNE_D);

        let (lib_n, style_n) = parser_cartouche("N7");
        assert_eq!(lib_n, "N 7");
        assert_eq!(style_n.fond, ROUGE_N);
        assert_eq!(style_n.texte, Color32::WHITE);

        let (lib_autre, style_autre) = parser_cartouche("VC 4");
        assert_eq!(lib_autre, "VC 4");
        assert_eq!(style_autre.fond, FOND_BLOC);
    }

    #[test]
    fn la_barre_d_echelle_choisit_une_valeur_ronde_lisible() {
        let (m, w) = choisir_echelle_m(30.0, 54.0);
        assert_eq!(m, 1_000.0);
        assert!((w - 33.33).abs() < 0.5, "w={w}");
    }

    #[test]
    fn l_echelle_du_plan_suit_la_largeur_reellement_dessinee() {
        let projection = ProjectionCarte::situation(
            LonLat {
                lon: 4.81873,
                lat: 47.06241,
            },
            640.0 / 340.0,
        );
        // Zone moins haute que l'image : l'image est dessinée plus large, puis rognée.
        let dessinee = 151.0 * 640.0 / 340.0;
        let obtenu = metres_par_pt_carte(&projection, 262.0, 151.0);
        assert!((obtenu - projection.metres_par_pt(dessinee)).abs() < 1e-3);
    }

    #[test]
    fn le_centrage_vertical_place_la_baseline_dans_la_boite() {
        let polices = Polices::charger().expect("polices");
        let base = y_base_centree(polices, 100.0, 20.0, 10.0, false);
        assert!(base > 108.0 && base < 118.0, "base={base}");
    }
}
