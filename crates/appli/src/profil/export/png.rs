// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export PNG double résolution (1520 px de large) du graphique du profil, de son titre et de sa légende.

use ab_glyph::{Font, ScaleFont, point};
use eframe::egui::Color32;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Rect, Stroke,
    StrokeDash, Transform,
};

use super::polices::{Morceau, Polices, couper_en_lignes};
use crate::profil::dessin::Palette;
use crate::profil::etiquettes::Boite;
use crate::profil::legende::Ligne as LigneResultat;
use crate::profil::scene::{Align, Encre, Forme, Point, Scene, Texte};

const LARGEUR_LOGIQUE: f32 = 760.0;
const ECHELLE: f32 = 2.0;
const MARGE: f32 = 16.0;
const HAUT_TITRE: f32 = 42.0;
const TAILLE_TITRE: f32 = 18.0;
const TAILLE_RESULTAT: f32 = 13.0;
const INTERLIGNE_RESULTAT: f32 = 18.0;
const TAILLE_LECTURE: f32 = 12.0;
const INTERLIGNE_LECTURE: f32 = 17.0;
const OPACITE_FOND_TEXTE: f32 = 0.85;

/// Données prêtes pour l'encodage PNG (sans dépendance à l'interface).
pub struct DonneesPng {
    pub titre: String,
    pub scene: Scene,
    pub hauteur_scene: f32,
    pub resultats: Vec<LigneResultat>,
    pub lecture: Vec<String>,
    pub sombre: bool,
}

pub fn largeur_logique() -> f32 {
    LARGEUR_LOGIQUE
}

/// Rend le graphique, le titre et la légende en PNG double résolution.
pub fn encoder_png(donnees: &DonneesPng) -> Result<Vec<u8>, String> {
    let polices = Polices::charger()?;
    let palette = if donnees.sombre {
        Palette::sombre()
    } else {
        Palette::clair()
    };
    let couleur_vigilance =
        interface::theme::texte_colore_selon(donnees.sombre, interface::theme::COULEUR_VIGILANCE);
    let largeur_utile = LARGEUR_LOGIQUE - 2.0 * MARGE;

    // Prépare la mise en page de la légende pour connaître la hauteur totale de l'image.
    let mut blocs: Vec<BlocLegende> = Vec::new();
    let mut y = HAUT_TITRE + donnees.hauteur_scene + 10.0;

    for ligne in &donnees.resultats {
        let couleur = if ligne.vigilance {
            couleur_vigilance
        } else {
            palette.texte
        };
        let morceaux = vec![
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
        ];
        let indent = 14.0;
        let decoupe = couper_en_lignes(&morceaux, largeur_utile - indent, |t, g| {
            polices.largeur(t, TAILLE_RESULTAT, g)
        });
        blocs.push(BlocLegende {
            y_depart: y,
            puce: true,
            indent,
            taille: TAILLE_RESULTAT,
            interligne: INTERLIGNE_RESULTAT,
            couleur_puce: palette.texte,
            lignes: decoupe,
        });
        y += blocs.last().map_or(0.0, |b| b.lignes.len() as f32) * INTERLIGNE_RESULTAT + 3.0;
    }

    if !donnees.lecture.is_empty() {
        y += 6.0;
    }
    let discret = palette.couleur(Encre::Discret);
    for phrase in &donnees.lecture {
        let morceaux = vec![Morceau {
            texte: phrase.clone(),
            gras: false,
            couleur: discret,
        }];
        let decoupe = couper_en_lignes(&morceaux, largeur_utile, |t, g| {
            polices.largeur(t, TAILLE_LECTURE, g)
        });
        blocs.push(BlocLegende {
            y_depart: y,
            puce: false,
            indent: 0.0,
            taille: TAILLE_LECTURE,
            interligne: INTERLIGNE_LECTURE,
            couleur_puce: discret,
            lignes: decoupe,
        });
        y += blocs.last().map_or(0.0, |b| b.lignes.len() as f32) * INTERLIGNE_LECTURE + 3.0;
    }

    let hauteur_totale = (y + MARGE)
        .ceil()
        .max(HAUT_TITRE + donnees.hauteur_scene + MARGE);
    let largeur_px = (LARGEUR_LOGIQUE * ECHELLE).round() as u32;
    let hauteur_px = (hauteur_totale * ECHELLE).round() as u32;
    let mut pixmap = Pixmap::new(largeur_px, hauteur_px)
        .ok_or_else(|| "allocation de l'image PNG impossible".to_owned())?;
    pixmap.fill(couleur_skia(palette.fond));

    let tf_echelle = Transform::from_scale(ECHELLE, ECHELLE);
    // Titre
    let mut taille_titre = TAILLE_TITRE;
    while taille_titre > 12.0 && polices.largeur(&donnees.titre, taille_titre, true) > largeur_utile
    {
        taille_titre -= 1.0;
    }
    let base_titre = MARGE + taille_titre;
    dessiner_texte(
        &mut pixmap,
        polices,
        &donnees.titre,
        (MARGE * ECHELLE, base_titre * ECHELLE),
        StyleTexte {
            taille_px: taille_titre * ECHELLE,
            gras: true,
            couleur: palette.texte,
        },
    );

    // Scène (décalée sous le titre)
    let tf_scene = tf_echelle.post_translate(0.0, HAUT_TITRE * ECHELLE);
    let masque_cadre = masque_boite(
        largeur_px,
        hauteur_px,
        &donnees.scene.cadre.boite,
        HAUT_TITRE,
    )?;
    for forme in &donnees.scene.formes {
        peindre_forme(&mut pixmap, &palette, forme, tf_scene, Some(&masque_cadre));
    }
    if !donnees.scene.formes_du_long.is_empty() {
        let masque_long = masque_boite(
            largeur_px,
            hauteur_px,
            &donnees.scene.boite_du_long,
            HAUT_TITRE,
        )?;
        for forme in &donnees.scene.formes_du_long {
            peindre_forme(&mut pixmap, &palette, forme, tf_scene, Some(&masque_long));
        }
    }
    for forme in &donnees.scene.formes_de_la_cle {
        peindre_forme(&mut pixmap, &palette, forme, tf_scene, None);
    }
    for texte in &donnees.scene.textes {
        peindre_texte_scene(&mut pixmap, polices, &palette, texte, HAUT_TITRE);
    }

    // Légende
    for bloc in &blocs {
        peindre_bloc_legende(&mut pixmap, polices, bloc, MARGE);
    }

    let mut rgba = pixmap.take();
    depremultiplier(&mut rgba);
    let mut sortie = Vec::new();
    PngEncoder::new(&mut sortie)
        .write_image(&rgba, largeur_px, hauteur_px, ExtendedColorType::Rgba8)
        .map_err(|e| format!("encodage PNG : {e}"))?;
    Ok(sortie)
}

struct BlocLegende {
    y_depart: f32,
    puce: bool,
    indent: f32,
    taille: f32,
    interligne: f32,
    couleur_puce: Color32,
    lignes: Vec<Vec<super::polices::MorceauPlace<Color32>>>,
}

fn peindre_bloc_legende(pixmap: &mut Pixmap, polices: &Polices, bloc: &BlocLegende, gauche: f32) {
    let scaled = polices
        .normal
        .as_scaled(polices.echelle(bloc.taille * ECHELLE, false));
    let decalage_base = (bloc.interligne * ECHELLE + scaled.ascent() + scaled.descent()) * 0.5;
    for (idx, ligne) in bloc.lignes.iter().enumerate() {
        let y_base = (bloc.y_depart + idx as f32 * bloc.interligne) * ECHELLE + decalage_base;
        if bloc.puce && idx == 0 {
            dessiner_texte(
                pixmap,
                polices,
                "•",
                ((gauche + 3.0) * ECHELLE, y_base),
                StyleTexte {
                    taille_px: bloc.taille * ECHELLE,
                    gras: false,
                    couleur: bloc.couleur_puce,
                },
            );
        }
        for morceau in ligne {
            dessiner_texte(
                pixmap,
                polices,
                &morceau.texte,
                ((gauche + bloc.indent + morceau.x) * ECHELLE, y_base),
                StyleTexte {
                    taille_px: bloc.taille * ECHELLE,
                    gras: morceau.gras,
                    couleur: morceau.couleur,
                },
            );
        }
    }
}

fn masque_boite(
    largeur_px: u32,
    hauteur_px: u32,
    boite: &Boite,
    decalage_y: f32,
) -> Result<Mask, String> {
    let mut masque = Mask::new(largeur_px, hauteur_px)
        .ok_or_else(|| "allocation du masque PNG impossible".to_owned())?;
    let w = (boite.droite - boite.gauche).max(0.0);
    let h = (boite.bas - boite.haut).max(0.0);
    if let Some(rect) = Rect::from_xywh(
        boite.gauche * ECHELLE,
        (boite.haut + decalage_y) * ECHELLE,
        w * ECHELLE,
        h * ECHELLE,
    ) {
        let path = PathBuilder::from_rect(rect);
        masque.fill_path(&path, FillRule::Winding, true, Transform::identity());
    }
    Ok(masque)
}

fn peindre_forme(
    pixmap: &mut Pixmap,
    palette: &Palette,
    forme: &Forme,
    tf: Transform,
    masque: Option<&Mask>,
) {
    match forme {
        Forme::Trait {
            points,
            epaisseur,
            encre,
            tirets,
            ..
        } => {
            let Some(path) = chemin_polyligne(points, false) else {
                return;
            };
            let mut stroke = Stroke {
                width: *epaisseur,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            if let Some((tiret, vide)) = tirets {
                stroke.dash = StrokeDash::new(vec![*tiret, *vide], 0.0);
            }
            let paint = pinceau(palette.couleur(*encre));
            pixmap.stroke_path(&path, &paint, &stroke, tf, masque);
        }
        Forme::Surface { ligne, bas, encre } => {
            if ligne.len() < 2 {
                return;
            }
            let mut pb = PathBuilder::new();
            pb.move_to(ligne[0].0, ligne[0].1);
            for &(x, y) in &ligne[1..] {
                pb.line_to(x, y);
            }
            if let Some(dernier) = ligne.last() {
                pb.line_to(dernier.0, *bas);
            }
            pb.line_to(ligne[0].0, *bas);
            pb.close();
            if let Some(path) = pb.finish() {
                let paint = pinceau(palette.couleur(*encre));
                pixmap.fill_path(&path, &paint, FillRule::Winding, tf, masque);
            }
        }
        Forme::Triangle(sommets, encre) => {
            if let Some(path) = chemin_polyligne(sommets, true) {
                let paint = pinceau(palette.couleur(*encre));
                pixmap.fill_path(&path, &paint, FillRule::Winding, tf, masque);
            }
        }
        Forme::Disque {
            centre,
            rayon,
            encre,
        } => {
            if let Some(path) = PathBuilder::from_circle(centre.0, centre.1, *rayon) {
                let paint = pinceau(palette.couleur(*encre));
                pixmap.fill_path(&path, &paint, FillRule::Winding, tf, masque);
                let contour = Stroke {
                    width: 1.0,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &pinceau(palette.fond), &contour, tf, masque);
            }
        }
        Forme::Carre {
            centre,
            cote,
            encre,
        } => {
            let demi = *cote * 0.5;
            if let Some(rect) = Rect::from_xywh(centre.0 - demi, centre.1 - demi, *cote, *cote) {
                let path = PathBuilder::from_rect(rect);
                pixmap.fill_path(
                    &path,
                    &pinceau(palette.couleur(*encre)),
                    FillRule::Winding,
                    tf,
                    masque,
                );
                let contour = Stroke {
                    width: 1.0,
                    ..Stroke::default()
                };
                let gris = Color32::from_rgb(0x5f, 0x63, 0x68);
                pixmap.stroke_path(&path, &pinceau(gris), &contour, tf, masque);
            }
        }
        Forme::Encadre(boite, encre) => {
            let Some(path) = rectangle_arrondi(boite, 3.0) else {
                return;
            };
            pixmap.fill_path(&path, &pinceau(palette.fond), FillRule::Winding, tf, masque);
            let contour = Stroke {
                width: 1.5,
                ..Stroke::default()
            };
            pixmap.stroke_path(
                &path,
                &pinceau(palette.couleur(*encre)),
                &contour,
                tf,
                masque,
            );
        }
    }
}

fn peindre_texte_scene(
    pixmap: &mut Pixmap,
    polices: &Polices,
    palette: &Palette,
    texte: &Texte,
    decalage_y: f32,
) {
    let contenu = &texte.ligne.texte;
    if contenu.is_empty() {
        return;
    }
    let taille_px = texte.ligne.police.taille * ECHELLE;
    let gras = texte.ligne.police.grasse;
    let largeur = polices.largeur(contenu, texte.ligne.police.taille, gras);
    let x_logique = match texte.align {
        Align::Debut => texte.place.0,
        Align::Milieu => texte.place.0 - largeur * 0.5,
        Align::Fin => texte.place.0 - largeur,
    };
    let scaled = polices
        .font(gras)
        .as_scaled(polices.echelle(taille_px, gras));
    let y_centre = (texte.place.1 + decalage_y) * ECHELLE;
    let y_base = y_centre + (scaled.ascent() + scaled.descent()) * 0.5;

    if texte.sur_fond {
        let hauteur = scaled.ascent() - scaled.descent();
        let pad_x = 2.0 * ECHELLE;
        let boite = Boite {
            gauche: x_logique * ECHELLE - pad_x,
            haut: y_centre - hauteur * 0.5,
            droite: (x_logique + largeur) * ECHELLE + pad_x,
            bas: y_centre + hauteur * 0.5,
        };
        if let Some(path) = rectangle_arrondi(&boite, 3.0 * ECHELLE) {
            let [fr, fg, fb, _] = palette.fond.to_srgba_unmultiplied();
            let fond = Color32::from_rgba_unmultiplied(
                fr,
                fg,
                fb,
                (OPACITE_FOND_TEXTE * 255.0).round() as u8,
            );
            pixmap.fill_path(
                &path,
                &pinceau(fond),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    dessiner_texte(
        pixmap,
        polices,
        contenu,
        (x_logique * ECHELLE, y_base),
        StyleTexte {
            taille_px,
            gras,
            couleur: palette.couleur(texte.ligne.encre),
        },
    );
}

#[derive(Clone, Copy)]
struct StyleTexte {
    taille_px: f32,
    gras: bool,
    couleur: Color32,
}

fn dessiner_texte(
    pixmap: &mut Pixmap,
    polices: &Polices,
    texte: &str,
    (x_depart, y_base): (f32, f32),
    style: StyleTexte,
) {
    let StyleTexte {
        taille_px,
        gras,
        couleur,
    } = style;
    let font = polices.font(gras);
    let echelle = polices.echelle(taille_px, gras);
    let scaled = font.as_scaled(echelle);
    let mut curseur_x = x_depart;
    let mut precedent = None;
    let [cr, cg, cb, ca] = couleur.to_srgba_unmultiplied();
    if ca == 0 {
        return;
    }
    let largeur_px = pixmap.width() as i32;
    let hauteur_px = pixmap.height() as i32;
    let donnees = pixmap.data_mut();

    for c in texte.chars() {
        let gid = scaled.glyph_id(c);
        if let Some(prev) = precedent {
            curseur_x += scaled.kern(prev, gid);
        }
        let glyphe = gid.with_scale_and_position(echelle, point(curseur_x, y_base));
        curseur_x += scaled.h_advance(gid);
        precedent = Some(gid);

        if let Some(trace) = font.outline_glyph(glyphe) {
            let bornes = trace.px_bounds();
            let ox = bornes.min.x.floor() as i32;
            let oy = bornes.min.y.floor() as i32;
            trace.draw(|gx, gy, couverture| {
                let px = ox + gx as i32;
                let py = oy + gy as i32;
                if px < 0 || py < 0 || px >= largeur_px || py >= hauteur_px {
                    return;
                }
                let alpha = (couverture * (f32::from(ca) / 255.0)).clamp(0.0, 1.0);
                if alpha <= 0.001 {
                    return;
                }
                let idx = ((py * largeur_px + px) * 4) as usize;
                let inv = 1.0 - alpha;
                donnees[idx] =
                    (f32::from(cr) * alpha + f32::from(donnees[idx]) * inv).round() as u8;
                donnees[idx + 1] =
                    (f32::from(cg) * alpha + f32::from(donnees[idx + 1]) * inv).round() as u8;
                donnees[idx + 2] =
                    (f32::from(cb) * alpha + f32::from(donnees[idx + 2]) * inv).round() as u8;
                donnees[idx + 3] =
                    (255.0 * alpha + f32::from(donnees[idx + 3]) * inv).round() as u8;
            });
        }
    }
}

fn chemin_polyligne(points: &[Point], fermer: bool) -> Option<Path> {
    if points.len() < 2 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        pb.line_to(x, y);
    }
    if fermer {
        pb.close();
    }
    pb.finish()
}

fn rectangle_arrondi(boite: &Boite, r: f32) -> Option<Path> {
    let w = (boite.droite - boite.gauche).max(0.0);
    let h = (boite.bas - boite.haut).max(0.0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5);
    let (x0, y0, x1, y1) = (boite.gauche, boite.haut, boite.droite, boite.bas);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

fn pinceau(couleur: Color32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(couleur_skia(couleur));
    paint.anti_alias = true;
    paint
}

fn couleur_skia(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::from_rgba8(r, g, b, a)
}

fn depremultiplier(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let a = pixel[3];
        if a > 0 && a < 255 {
            let k = 255.0 / f32::from(a);
            pixel[0] = (f32::from(pixel[0]) * k).round().min(255.0) as u8;
            pixel[1] = (f32::from(pixel[1]) * k).round().min(255.0) as u8;
            pixel[2] = (f32::from(pixel[2]) * k).round().min(255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::Cas;
    use crate::profil::{legende, scene};

    #[test]
    fn le_png_est_valide_en_double_resolution_clair_et_sombre() {
        let cas = Cas::en_remblai();
        let sujet = cas.sujet();
        let polices = Polices::charger().expect("polices");
        let mesurer = |t: &str, p| polices.mesurer(t, p);
        let hauteur_scene = scene::hauteur_a_exporter(&sujet, largeur_logique(), &mesurer, true);
        let scene = scene::composer(&sujet, (largeur_logique(), hauteur_scene), &mesurer)
            .expect("scène composée");
        let lecture = if scene.formes_du_long.is_empty() {
            legende::lecture_travers(&sujet, scene.canopee)
        } else {
            legende::lecture(&sujet, scene.canopee)
        };
        for sombre in [false, true] {
            let octets = encoder_png(&DonneesPng {
                titre: "Profil en travers · D17 · Côte-d'Or".to_owned(),
                scene: scene.clone(),
                hauteur_scene,
                resultats: legende::resultats(&sujet),
                lecture: lecture.clone(),
                sombre,
            })
            .expect("encodage PNG");
            let image = image::load_from_memory(&octets).expect("PNG décodable");
            assert_eq!(image.width(), 1520);
            assert!(image.height() > 700);
            // Vérifie que l'image contient autre chose qu'une couleur unie.
            let rgba = image.to_rgba8();
            let premier = rgba.get_pixel(0, 0);
            assert!(rgba.pixels().any(|p| p != premier));
        }
    }
}
