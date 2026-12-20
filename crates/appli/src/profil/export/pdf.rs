// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export PDF A4 paysage vectoriel du profil en travers, avec 2e page en option pour le profil en long,
//! police Inter intégrée, lien cliquable et QR code vers la photo Panoramax.

use ab_glyph::{Font, ScaleFont};
use eframe::egui::Color32;
use interface::theme::{INTER_GRAS, INTER_NORMAL};
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point as KPoint, Rect, Transform};
use krilla::num::NormalizedF32;
use krilla::page::{Page, PageSettings};
use krilla::paint::{Fill, FillRule, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font as KFont, TextDirection};
use krilla::{Data, Document};
use qrcode::{EcLevel, QrCode};

use super::polices::{Morceau, MorceauPlace, Polices, couper_en_lignes};
use crate::profil::dessin::Palette;
use crate::profil::en_long::Graphique;
use crate::profil::etiquettes::Boite;
use crate::profil::legende::Ligne as LigneResultat;
use crate::profil::scene::{Align, Encre, Forme, Point, Scene, Texte};

const PT_PAR_MM: f32 = 72.0 / 25.4;
const LARGEUR_A4: f32 = 297.0 * PT_PAR_MM;
const HAUTEUR_A4: f32 = 210.0 * PT_PAR_MM;
const MARGE_X: f32 = 11.0 * PT_PAR_MM;
const MARGE_HAUT: f32 = 9.0 * PT_PAR_MM;
const MARGE_BAS: f32 = 7.0 * PT_PAR_MM;
const ECART_COLONNES: f32 = 7.0 * PT_PAR_MM;
const HAUTEUR_PIED: f32 = 5.6 * PT_PAR_MM;
/// Côté du QR code (19,05 mm, identique à `web-measures/src/pdf.js`).
const COTE_QR: f32 = 19.05 * PT_PAR_MM;
const MARGE_QR: f32 = 2.0 * PT_PAR_MM;

const TEXTE_SOMBRE: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1c);
const ORANGE_FILET: Color32 = Color32::from_rgb(0xe6, 0x51, 0x00);
const BLEU_LIEN: Color32 = Color32::from_rgb(0x1a, 0x56, 0xc4);

/// Données prêtes pour la génération du PDF vectoriel.
pub struct DonneesPdf {
    pub lieu: Option<String>,
    pub date_edition: String,
    pub photo_id: String,
    pub lien_photo: String,
    pub scene_travers: Scene,
    pub taille_scene: (f32, f32),
    pub graphique_long: Option<Graphique>,
    pub largeur_long: f32,
    pub resultats: Vec<LigneResultat>,
    pub lecture_travers: Vec<String>,
    pub lecture_long: Option<String>,
}

/// Génère un PDF A4 paysage vectoriel (1 page, ou 2 avec le profil en long).
pub fn encoder_pdf(donnees: &DonneesPdf) -> Result<Vec<u8>, String> {
    let polices = Polices::charger()?;
    let mut palette = Palette::clair();
    palette.fond = Color32::WHITE;
    let k_normal = KFont::new(Data::from(INTER_NORMAL), 0)
        .ok_or_else(|| "police PDF normale illisible".to_owned())?;
    let k_gras = KFont::new(Data::from(INTER_GRAS), 0)
        .ok_or_else(|| "police PDF grasse illisible".to_owned())?;
    let qr = QrCode::with_error_correction_level(donnees.lien_photo.as_bytes(), EcLevel::M).ok();

    let mut document = Document::new();
    let largeur_utile = LARGEUR_A4 - 2.0 * MARGE_X;
    let y_pied = HAUTEUR_A4 - MARGE_BAS - HAUTEUR_PIED;
    let place_qr = if qr.is_some() {
        COTE_QR + 2.0 * MARGE_QR
    } else {
        0.0
    };
    let a_deuxieme_page = donnees.graphique_long.is_some();

    // --- 1re page : profil en travers + légende sur 2 colonnes ---
    let mut page1 = document
        .start_page_with(PageSettings::from_wh(LARGEUR_A4, HAUTEUR_A4).expect("format A4 valide"));
    {
        let mut surface = page1.surface();
        let sous_entete = dessiner_entete(
            &mut surface,
            &polices,
            &k_normal,
            &k_gras,
            "Profil en travers",
            donnees.lieu.as_deref(),
            &donnees.date_edition,
            largeur_utile,
        ) + 2.5 * PT_PAR_MM;

        let largeur_col = (largeur_utile - ECART_COLONNES) * 0.5;
        let specs_travers = preparer_specs_travers(donnees, &palette);
        let reserve_qr_p1 = if a_deuxieme_page { 0.0 } else { place_qr };

        let mut h_mm = 125.0_f32;
        let mut taille_leg = 8.5_f32;
        let (mut boite_scene, mut mise_en_page) = ajuster_page1(
            &donnees.taille_scene,
            largeur_utile,
            h_mm * PT_PAR_MM,
            &specs_travers,
            largeur_col,
            taille_leg,
            &polices,
        );
        while sous_entete + boite_scene.h + 2.5 * PT_PAR_MM + mise_en_page.hauteur
            > y_pied - 1.0 * PT_PAR_MM - reserve_qr_p1
            && h_mm > 70.0
        {
            h_mm -= 5.0;
            (boite_scene, mise_en_page) = ajuster_page1(
                &donnees.taille_scene,
                largeur_utile,
                h_mm * PT_PAR_MM,
                &specs_travers,
                largeur_col,
                taille_leg,
                &polices,
            );
        }
        while sous_entete + boite_scene.h + 2.5 * PT_PAR_MM + mise_en_page.hauteur
            > y_pied - 1.0 * PT_PAR_MM - reserve_qr_p1
            && taille_leg > 6.0
        {
            taille_leg -= 0.5;
            (boite_scene, mise_en_page) = ajuster_page1(
                &donnees.taille_scene,
                largeur_utile,
                h_mm * PT_PAR_MM,
                &specs_travers,
                largeur_col,
                taille_leg,
                &polices,
            );
        }

        dessiner_scene(
            &mut surface,
            &palette,
            &polices,
            &k_normal,
            &k_gras,
            &donnees.scene_travers,
            boite_scene.x,
            sous_entete,
            boite_scene.echelle,
        );
        dessiner_legende(
            &mut surface,
            &k_normal,
            &k_gras,
            &mise_en_page,
            MARGE_X,
            sous_entete + boite_scene.h + 2.5 * PT_PAR_MM,
            largeur_col,
            ECART_COLONNES,
        );
        dessiner_pied(
            &mut surface,
            &k_normal,
            &polices,
            y_pied,
            largeur_utile,
            &donnees.photo_id,
        );
        if !a_deuxieme_page && let Some(qr_code) = &qr {
            dessiner_qr_et_lien(
                &mut surface,
                &k_normal,
                &polices,
                qr_code,
                &donnees.lien_photo,
                y_pied,
                largeur_utile,
            );
        }
        surface.finish();
    }
    if !a_deuxieme_page && qr.is_some() {
        ajouter_annotation_lien(
            &mut page1,
            &polices,
            &donnees.lien_photo,
            y_pied,
            largeur_utile,
        );
    }
    page1.finish();

    // --- 2e page en option : profil en long ---
    if let Some(long) = &donnees.graphique_long {
        let mut page2 = document.start_page_with(
            PageSettings::from_wh(LARGEUR_A4, HAUTEUR_A4).expect("format A4 valide"),
        );
        {
            let mut surface = page2.surface();
            let depart = dessiner_entete(
                &mut surface,
                &polices,
                &k_normal,
                &k_gras,
                "Profil en long",
                donnees.lieu.as_deref(),
                &donnees.date_edition,
                largeur_utile,
            ) + 2.5 * PT_PAR_MM;
            let fin = y_pied - place_qr;
            let specs_long = preparer_specs_long(donnees.lecture_long.as_deref(), &palette);

            let mut h_long_mm = 150.0_f32;
            let mut taille_long = 10.0_f32;
            let (mut boite_long, mut layout_long) = ajuster_page2(
                (donnees.largeur_long, long.hauteur),
                largeur_utile,
                h_long_mm * PT_PAR_MM,
                &specs_long,
                taille_long,
                &polices,
            );
            let ecart_long = 3.0 * PT_PAR_MM;
            while boite_long.h + ecart_long + layout_long.hauteur > fin - depart && h_long_mm > 60.0
            {
                h_long_mm -= 5.0;
                (boite_long, layout_long) = ajuster_page2(
                    (donnees.largeur_long, long.hauteur),
                    largeur_utile,
                    h_long_mm * PT_PAR_MM,
                    &specs_long,
                    taille_long,
                    &polices,
                );
            }
            while boite_long.h + ecart_long + layout_long.hauteur > fin - depart
                && taille_long > 6.0
            {
                taille_long -= 0.5;
                (boite_long, layout_long) = ajuster_page2(
                    (donnees.largeur_long, long.hauteur),
                    largeur_utile,
                    h_long_mm * PT_PAR_MM,
                    &specs_long,
                    taille_long,
                    &polices,
                );
            }

            let contenu_h = boite_long.h + ecart_long + layout_long.hauteur;
            let y0 = depart + ((fin - depart - contenu_h) * 0.5).max(0.0);

            dessiner_graphique_long(
                &mut surface,
                &palette,
                &polices,
                &k_normal,
                &k_gras,
                long,
                boite_long.x,
                y0,
                boite_long.echelle,
            );
            dessiner_legende(
                &mut surface,
                &k_normal,
                &k_gras,
                &layout_long,
                MARGE_X,
                y0 + boite_long.h + ecart_long,
                largeur_utile,
                0.0,
            );
            dessiner_pied(
                &mut surface,
                &k_normal,
                &polices,
                y_pied,
                largeur_utile,
                &donnees.photo_id,
            );
            if let Some(qr_code) = &qr {
                dessiner_qr_et_lien(
                    &mut surface,
                    &k_normal,
                    &polices,
                    qr_code,
                    &donnees.lien_photo,
                    y_pied,
                    largeur_utile,
                );
            }
            surface.finish();
        }
        if qr.is_some() {
            ajouter_annotation_lien(
                &mut page2,
                &polices,
                &donnees.lien_photo,
                y_pied,
                largeur_utile,
            );
        }
        page2.finish();
    }

    document
        .finish()
        .map_err(|e| format!("génération du PDF impossible : {e:?}"))
}

struct BoitePlacee {
    x: f32,
    h: f32,
    echelle: f32,
}

fn placer_boite(taille_src: (f32, f32), largeur_max: f32, hauteur_max: f32) -> BoitePlacee {
    let k = (largeur_max / taille_src.0.max(1.0)).min(hauteur_max / taille_src.1.max(1.0));
    let w = taille_src.0 * k;
    BoitePlacee {
        x: MARGE_X + (largeur_max - w) * 0.5,
        h: taille_src.1 * k,
        echelle: k,
    }
}

fn ajuster_page1(
    taille_scene: &(f32, f32),
    largeur_utile: f32,
    hauteur_max: f32,
    specs: &[SpecLigne],
    largeur_col: f32,
    taille: f32,
    polices: &Polices,
) -> (BoitePlacee, MiseEnPageLegende) {
    let boite = placer_boite(*taille_scene, largeur_utile, hauteur_max);
    let layout = mettre_en_page_legende(specs, largeur_col, taille, 2, polices);
    (boite, layout)
}

fn ajuster_page2(
    taille_long: (f32, f32),
    largeur_utile: f32,
    hauteur_max: f32,
    specs: &[SpecLigne],
    taille: f32,
    polices: &Polices,
) -> (BoitePlacee, MiseEnPageLegende) {
    let boite = placer_boite(taille_long, largeur_utile, hauteur_max);
    let layout = mettre_en_page_legende(specs, largeur_utile, taille, 1, polices);
    (boite, layout)
}

#[allow(clippy::too_many_arguments)]
fn dessiner_entete(
    surface: &mut Surface,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    titre: &str,
    lieu: Option<&str>,
    date_edition: &str,
    largeur_utile: f32,
) -> f32 {
    let mut base = MARGE_HAUT + 18.0;
    surface.set_fill(remplissage(TEXTE_SOMBRE));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy(MARGE_X, base),
        k_gras.clone(),
        20.0,
        titre,
        false,
        TextDirection::Auto,
    );

    if let Some(lieu) = lieu.filter(|l| !l.is_empty()) {
        base += 20.0;
        let place_date = 45.0 * PT_PAR_MM;
        let mut taille = 14.0_f32;
        while taille >= 9.0 && polices.largeur(lieu, taille, false) > largeur_utile - place_date {
            taille -= 0.5;
        }
        surface.set_fill(remplissage(TEXTE_SOMBRE));
        surface.draw_text(
            KPoint::from_xy(MARGE_X, base),
            k_normal.clone(),
            taille,
            lieu,
            false,
            TextDirection::Auto,
        );
    }

    let w_date = polices.largeur(date_edition, 11.0, false);
    surface.set_fill(remplissage(Color32::from_rgb(0x55, 0x55, 0x55)));
    surface.draw_text(
        KPoint::from_xy(MARGE_X + largeur_utile - w_date, base),
        k_normal.clone(),
        11.0,
        date_edition,
        false,
        TextDirection::Auto,
    );

    let y_filet = base + 4.0 + 2.5;
    let mut pb = PathBuilder::new();
    pb.move_to(MARGE_X, y_filet);
    pb.line_to(MARGE_X + largeur_utile, y_filet);
    if let Some(path) = pb.finish() {
        surface.set_fill(None);
        surface.set_stroke(trait_simple(ORANGE_FILET, 2.5, None));
        surface.draw_path(&path);
    }
    y_filet + 1.25
}

fn dessiner_pied(
    surface: &mut Surface,
    k_normal: &KFont,
    polices: &Polices,
    y_pied: f32,
    largeur_utile: f32,
    photo_id: &str,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(MARGE_X, y_pied);
    pb.line_to(MARGE_X + largeur_utile, y_pied);
    if let Some(path) = pb.finish() {
        surface.set_fill(None);
        surface.set_stroke(trait_simple(Color32::from_rgb(0xdd, 0xdd, 0xdd), 1.0, None));
        surface.draw_path(&path);
    }
    let gris = Color32::from_rgb(0x66, 0x66, 0x66);
    let base = y_pied + 2.0 * PT_PAR_MM + 0.97 * 8.0 + 0.1 * PT_PAR_MM;
    surface.set_fill(remplissage(gris));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy(MARGE_X, base),
        k_normal.clone(),
        8.0,
        "Visura — terrain IGN (MNT LiDAR HD ou RGE ALTI), tronçons BD TOPO",
        false,
        TextDirection::Auto,
    );
    if !photo_id.is_empty() {
        let droite = format!("Photo Panoramax {photo_id}");
        let w = polices.largeur(&droite, 8.0, false);
        surface.draw_text(
            KPoint::from_xy(MARGE_X + largeur_utile - w, base),
            k_normal.clone(),
            8.0,
            &droite,
            false,
            TextDirection::Auto,
        );
    }
}

fn dessiner_qr_et_lien(
    surface: &mut Surface,
    k_normal: &KFont,
    polices: &Polices,
    qr: &QrCode,
    lien: &str,
    y_pied: f32,
    largeur_utile: f32,
) {
    let top = y_pied - MARGE_QR - COTE_QR;
    let x_qr = MARGE_X + largeur_utile - COTE_QR;
    let n = qr.width();
    if n > 0 {
        let pas = COTE_QR / n as f32;
        let mut pb = PathBuilder::new();
        for row in 0..n {
            for col in 0..n {
                if qr[(col, row)] == qrcode::Color::Dark
                    && let Some(rect) =
                        Rect::from_xywh(x_qr + col as f32 * pas, top + row as f32 * pas, pas, pas)
                {
                    pb.push_rect(rect);
                }
            }
        }
        if let Some(path) = pb.finish() {
            surface.set_fill(remplissage(Color32::BLACK));
            surface.set_stroke(None);
            surface.draw_path(&path);
        }
    }

    let w_lien = polices.largeur(lien, 11.5, false);
    let lh = 11.5 * 1.21;
    let y_lien = top + (COTE_QR - lh) * 0.5;
    surface.set_fill(remplissage(BLEU_LIEN));
    surface.set_stroke(None);
    surface.draw_text(
        KPoint::from_xy(x_qr - 4.0 * PT_PAR_MM - w_lien, y_lien + 0.969 * 11.5),
        k_normal.clone(),
        11.5,
        lien,
        false,
        TextDirection::Auto,
    );
}

fn ajouter_annotation_lien(
    page: &mut Page,
    polices: &Polices,
    lien: &str,
    y_pied: f32,
    largeur_utile: f32,
) {
    let top = y_pied - MARGE_QR - COTE_QR;
    let x_qr = MARGE_X + largeur_utile - COTE_QR;
    let w_lien = polices.largeur(lien, 11.5, false);
    let lh = 11.5 * 1.21;
    let y_lien = top + (COTE_QR - lh) * 0.5;
    let x_lien = x_qr - 4.0 * PT_PAR_MM - w_lien;
    if let Some(rect) = Rect::from_xywh(x_lien, y_lien, w_lien.max(1.0), lh) {
        let annot = LinkAnnotation::new(
            rect,
            Target::Action(Action::Link(LinkAction::new(lien.to_owned()))),
        );
        page.add_annotation(Annotation::new_link(annot, Some(lien.to_owned())));
    }
}

struct SpecLigne {
    puce: bool,
    morceaux: Vec<Morceau<Color32>>,
    avant_espace: f32,
}

fn preparer_specs_travers(donnees: &DonneesPdf, palette: &Palette) -> Vec<SpecLigne> {
    let vigilance =
        interface::theme::texte_colore_selon(false, interface::theme::COULEUR_VIGILANCE);
    let mut specs = Vec::new();
    for ligne in &donnees.resultats {
        let couleur = if ligne.vigilance {
            vigilance
        } else {
            TEXTE_SOMBRE
        };
        specs.push(SpecLigne {
            puce: true,
            morceaux: vec![
                Morceau {
                    texte: format!("{} : ", ligne.titre),
                    gras: true,
                    couleur,
                },
                Morceau {
                    texte: ligne.texte.clone(),
                    gras: false,
                    couleur,
                },
            ],
            avant_espace: 0.0,
        });
    }
    let discret = palette.couleur(Encre::Discret);
    for (i, phrase) in donnees.lecture_travers.iter().enumerate() {
        specs.push(SpecLigne {
            puce: false,
            morceaux: vec![Morceau {
                texte: phrase.clone(),
                gras: false,
                couleur: discret,
            }],
            avant_espace: if i == 0 && !donnees.resultats.is_empty() {
                1.0 * PT_PAR_MM
            } else {
                0.0
            },
        });
    }
    specs
}

fn preparer_specs_long(lecture_long: Option<&str>, palette: &Palette) -> Vec<SpecLigne> {
    let discret = palette.couleur(Encre::Discret);
    lecture_long
        .into_iter()
        .map(|texte| SpecLigne {
            puce: false,
            morceaux: vec![Morceau {
                texte: texte.to_owned(),
                gras: false,
                couleur: discret,
            }],
            avant_espace: 0.0,
        })
        .collect()
}

struct BlocPlace {
    puce: bool,
    avant_espace: f32,
    lignes: Vec<Vec<MorceauPlace<Color32>>>,
    hauteur: f32,
}

struct MiseEnPageLegende {
    colonnes: Vec<Vec<BlocPlace>>,
    hauteur: f32,
    taille: f32,
    interligne: f32,
    retrait: f32,
}

fn mettre_en_page_legende(
    specs: &[SpecLigne],
    largeur: f32,
    taille: f32,
    nb_colonnes: usize,
    polices: &Polices,
) -> MiseEnPageLegende {
    let interligne = taille * 1.35;
    let retrait = 1.1 * taille;
    let ecart = if nb_colonnes > 1 {
        0.8 * PT_PAR_MM
    } else {
        1.0 * PT_PAR_MM
    };
    let mut blocs: Vec<BlocPlace> = specs
        .iter()
        .map(|spec| {
            let debut = if spec.puce { retrait } else { 0.0 };
            let lignes = couper_en_lignes(&spec.morceaux, (largeur - debut).max(10.0), |t, g| {
                polices.largeur(t, taille, g)
            });
            let hauteur = lignes.len() as f32 * interligne
                + if spec.puce { 0.8 * PT_PAR_MM } else { ecart }
                + spec.avant_espace;
            BlocPlace {
                puce: spec.puce,
                avant_espace: spec.avant_espace,
                lignes,
                hauteur,
            }
        })
        .collect();

    if nb_colonnes <= 1 {
        let hauteur = blocs.iter().map(|b| b.hauteur).sum();
        return MiseEnPageLegende {
            colonnes: vec![blocs],
            hauteur,
            taille,
            interligne,
            retrait,
        };
    }

    let total: f32 = blocs.iter().map(|b| b.hauteur).sum();
    let mut coupure = blocs.len();
    let mut meilleur = f32::INFINITY;
    let mut tete = 0.0_f32;
    for (i, bloc) in blocs.iter().enumerate() {
        let pire = tete.max(total - tete);
        if pire < meilleur {
            meilleur = pire;
            coupure = i;
        }
        tete += bloc.hauteur;
    }
    let droite = blocs.split_off(coupure);
    let h1: f32 = blocs.iter().map(|b| b.hauteur).sum();
    let h2: f32 = droite.iter().map(|b| b.hauteur).sum();
    MiseEnPageLegende {
        colonnes: vec![blocs, droite],
        hauteur: h1.max(h2),
        taille,
        interligne,
        retrait,
    }
}

#[allow(clippy::too_many_arguments)]
fn dessiner_legende(
    surface: &mut Surface,
    k_normal: &KFont,
    k_gras: &KFont,
    mise_en_page: &MiseEnPageLegende,
    x: f32,
    y: f32,
    largeur_col: f32,
    ecart_col: f32,
) {
    let fs = mise_en_page.taille;
    let lh = mise_en_page.interligne;
    for (c, colonne) in mise_en_page.colonnes.iter().enumerate() {
        let mut top = y;
        let gauche = x + c as f32 * (largeur_col + ecart_col);
        for bloc in colonne {
            top += bloc.avant_espace;
            let debut = if bloc.puce { mise_en_page.retrait } else { 0.0 };
            for (idx, ligne) in bloc.lignes.iter().enumerate() {
                let base = top + (lh - 1.21 * fs) * 0.5 + 0.97 * fs;
                if bloc.puce && idx == 0 {
                    let mut pb = PathBuilder::new();
                    ajouter_cercle(
                        &mut pb,
                        gauche + debut - 0.55 * fs,
                        base - 0.3 * fs,
                        0.11 * fs,
                    );
                    if let Some(path) = pb.finish() {
                        surface.set_fill(remplissage(TEXTE_SOMBRE));
                        surface.set_stroke(None);
                        surface.draw_path(&path);
                    }
                }
                for morceau in ligne {
                    let font = if morceau.gras { k_gras } else { k_normal };
                    surface.set_fill(remplissage(morceau.couleur));
                    surface.set_stroke(None);
                    surface.draw_text(
                        KPoint::from_xy(gauche + debut + morceau.x, base),
                        font.clone(),
                        fs,
                        &morceau.texte,
                        false,
                        TextDirection::Auto,
                    );
                }
                top += lh;
            }
            top += if bloc.puce {
                0.8 * PT_PAR_MM
            } else if !bloc.lignes.is_empty() {
                0.8 * PT_PAR_MM
            } else {
                0.0
            };
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dessiner_scene(
    surface: &mut Surface,
    palette: &Palette,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    scene: &Scene,
    x: f32,
    y: f32,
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
        dessiner_texte_scene_pdf(surface, palette, polices, k_normal, k_gras, texte);
    }
    surface.pop();
}

#[allow(clippy::too_many_arguments)]
fn dessiner_graphique_long(
    surface: &mut Surface,
    palette: &Palette,
    polices: &Polices,
    k_normal: &KFont,
    k_gras: &KFont,
    long: &Graphique,
    x: f32,
    y: f32,
    echelle: f32,
) {
    surface.push_transform(&Transform::from_row(echelle, 0.0, 0.0, echelle, x, y));
    for forme in &long.formes {
        dessiner_forme_pdf(surface, palette, forme);
    }
    for texte in &long.textes {
        dessiner_texte_scene_pdf(surface, palette, polices, k_normal, k_gras, texte);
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
    texte: &Texte,
) {
    let contenu = &texte.ligne.texte;
    if contenu.is_empty() {
        return;
    }
    let taille = texte.ligne.police.taille;
    let gras = texte.ligne.police.grasse;
    let largeur = polices.largeur(contenu, taille, gras);
    let x = match texte.align {
        Align::Debut => texte.place.0,
        Align::Milieu => texte.place.0 - largeur * 0.5,
        Align::Fin => texte.place.0 - largeur,
    };
    let scaled = polices.font(gras).as_scaled(polices.echelle(taille, gras));
    let y_base = texte.place.1 + (scaled.ascent() + scaled.descent()) * 0.5;

    if texte.sur_fond {
        let hauteur = scaled.ascent() - scaled.descent();
        if let Some(rect) = Rect::from_xywh(
            x - 2.0,
            texte.place.1 - hauteur * 0.5,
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
    surface.set_fill(remplissage(palette.couleur(texte.ligne.encre)));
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
    fn le_pdf_a_une_page_sans_long_et_deux_avec_long() {
        let cas = Cas::en_remblai();
        let sujet = cas.sujet();
        let polices = Polices::charger().expect("polices");
        let largeur = 760.0;
        let taille_scene = (largeur, 360.0);
        let scene_travers =
            scene::composer_travers(&sujet, taille_scene, &|t, p| polices.mesurer(t, p))
                .expect("scène travers");
        let resultats = legende::resultats(&sujet);
        let lecture_travers = legende::lecture_travers(&sujet, scene_travers.canopee);

        let sans_long = encoder_pdf(&DonneesPdf {
            lieu: Some("D17 · Côte-d'Or".to_owned()),
            date_edition: "20/12/2026".to_owned(),
            photo_id: UUID.to_owned(),
            lien_photo: format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}"),
            scene_travers: scene_travers.clone(),
            taille_scene,
            graphique_long: None,
            largeur_long: largeur,
            resultats: resultats.clone(),
            lecture_travers: lecture_travers.clone(),
            lecture_long: None,
        })
        .expect("PDF sans profil en long");
        let texte_1 = String::from_utf8_lossy(&sans_long);
        assert!(texte_1.starts_with("%PDF-"));
        assert!(texte_1.contains("/Count 1"));
        assert!(texte_1.contains(&format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")));
        assert!(texte_1.contains("/Link") && texte_1.contains("/URI"));

        let graphique_long =
            en_long::composer(&sujet, largeur, 260.0, &|t, p| polices.mesurer(t, p))
                .expect("profil en long présent dans le cas d'essai");
        let avec_long = encoder_pdf(&DonneesPdf {
            lieu: Some("D17 · Côte-d'Or".to_owned()),
            date_edition: "20/12/2026".to_owned(),
            photo_id: UUID.to_owned(),
            lien_photo: format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}"),
            scene_travers,
            taille_scene,
            graphique_long: Some(graphique_long),
            largeur_long: largeur,
            resultats,
            lecture_travers,
            lecture_long: legende::lecture_du_long(&sujet),
        })
        .expect("PDF avec profil en long");
        let texte_2 = String::from_utf8_lossy(&avec_long);
        assert!(texte_2.starts_with("%PDF-"));
        assert!(texte_2.contains("/Count 2"));
    }
}
