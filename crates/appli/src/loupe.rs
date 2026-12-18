// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Loupe ronde pendant le réglage d'un curseur de hauteur (glisser ou molette), comme `src/loupe.js` du site, et
//! pendant le pivot de la droite (centrée alors sur le point saisi, sans trait de curseur).
//!
//! La loupe est un second `Cadre` : une `Vue` centrée sur la direction du curseur, de petit champ, dans un carré de
//! 180 points dont la carte graphique ne dessine que le disque (`Cible::Loupe`). La droite verte et le trait du
//! curseur s'y tracent avec la même géométrie que dans la visionneuse (`Trace`, `direction_brute_a`), découpés au
//! disque par le calcul. Affichage seulement : aucune mesure ne s'appuie sur ce fichier.

use std::f64::consts::{FRAC_PI_2, TAU};

use coeur::calage::Calage;
use coeur::hauteur::Direction;
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{Align2, Color32, Context, FontId, Id, Painter, Pos2, Rect, Stroke, Ui, vec2};
use eframe::egui_wgpu::Callback;
use interface::theme::{nombre, nombre_signe};

use crate::dessin_hauteur::{
    Cadre, Curseur, EPAISSEUR_CURSEUR_SURVOL, EPAISSEUR_DROITE, Hauteurs, RAYON_POINT, ROUGE,
    SujetLoupe, Trace, hauteurs_affichees, largeur_hd, sujet_de_la_loupe, tracer_morceau,
};
use crate::mesure_hauteur::{Mesures, direction_brute_a, est_inclinee};
use crate::photo::PhotoOuverte;
use crate::rendu_photo::{Cible, Parametres, RappelPhoto};

/// Diamètre du disque (points).
const DIAMETRE: f32 = 180.0;
/// Agrandissement de la photo au point visé, par rapport à la visionneuse.
const AGRANDISSEMENT: f64 = 3.0;
/// Un texel natif de la photo HD ne dépasse pas ce nombre de pixels physiques : au-delà, l'image serait pixellisée.
const TEXEL_MAX: f64 = 1.5;
/// Écart (points) du disque au curseur.
const ECART: f32 = 30.0;
/// Hauteur sous le disque (points) : vide de 4 et légende de 22.
const HAUTEUR_LEGENDE: f32 = 26.0;
/// Longueur du trait du curseur dans la loupe (points), et rayon du vide autour du point visé.
const LONGUEUR_TRAIT: f32 = 56.0;
const VIDE_VISEE: f32 = 9.0;

/// Côté du curseur où se tient la loupe.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cote {
    Droite,
    Gauche,
}

/// Ce que la loupe garde d'une image à l'autre pendant un geste.
#[derive(Clone, Copy)]
struct Memoire {
    cote: Cote,
    /// Disque posé à la molette : il ne bouge pas pendant la série de crans.
    fixe: Option<Rect>,
}

fn id_memoire() -> Id {
    Id::unique("loupe_hauteur")
}

/// Loupe à dessiner pendant cette image.
pub struct Loupe {
    disque: Rect,
    sujet: SujetLoupe,
    /// Longueur (m) du point visé, sur la droite.
    h: f64,
    /// Luminosité et contraste de la photo agrandie, comme ceux de la photo (facteurs, 1 = inchangé).
    reglage: [f32; 2],
}

impl Loupe {
    /// Applique à la photo agrandie la luminosité et le contraste de la visionneuse.
    pub fn avec_reglage(self, reglage: [f32; 2]) -> Self {
        Self { reglage, ..self }
    }

    /// Loupe du curseur en cours de réglage ou de la droite en pivot, si la zone est assez grande et que le curseur est à l'écran.
    pub fn nouvelle(contexte: &Context, cadre: &Cadre, trace: &Trace) -> Option<Self> {
        let loupe = Self::placee(contexte, cadre, trace);
        if loupe.is_none() {
            contexte.data_mut(|d| d.insert_temp(id_memoire(), None::<Memoire>));
        }
        loupe
    }

    fn placee(contexte: &Context, cadre: &Cadre, trace: &Trace) -> Option<Self> {
        let sujet = sujet_de_la_loupe(contexte, trace)?;
        let (h, molette) = match sujet {
            SujetLoupe::Curseur { curseur, molette } => {
                (hauteurs_affichees(contexte, trace).de(curseur)?, molette)
            }
            SujetLoupe::Droite { h } => (h, false),
        };
        let visee = trace.position_a(h)?;
        let memoire = contexte
            .data(|d| d.get_temp::<Option<Memoire>>(id_memoire()))
            .flatten();
        let fixe = memoire
            .and_then(|m| m.fixe)
            .filter(|r| cadre.zone.contains_rect(encombrement(*r)));
        let disque = match fixe {
            Some(fixe) if molette => fixe,
            _ => {
                let (disque, cote) = placer(visee, cadre.zone, memoire.map(|m| m.cote))?;
                let fixe = molette.then_some(disque);
                contexte.data_mut(|d| d.insert_temp(id_memoire(), Some(Memoire { cote, fixe })));
                disque
            }
        };
        Some(Self {
            disque,
            sujet,
            h,
            reglage: [1.0, 1.0],
        })
    }

    /// Zone occupée, légende comprise : l'étiquette de valeur de la visionneuse ne s'y dessine pas.
    pub fn zone(&self) -> Rect {
        encombrement(self.disque)
    }

    /// Dessine la photo agrandie, la droite, le trait du curseur, l'anneau et la légende.
    pub fn dessiner(
        &self,
        ui: &Ui,
        photo: &PhotoOuverte,
        cadre: &Cadre,
        trace: &Trace,
        mesures: &Mesures,
        calage: &Calage,
    ) {
        let contexte = ui.ctx();
        let h = self.h;
        let Some(vue) = vue_de_la_loupe(contexte, cadre, trace, h, photo, mesures, calage) else {
            return;
        };
        let cadre_loupe = Cadre {
            vue,
            zone: self.disque,
            rapport: 1.0,
            ..*cadre
        };
        let Some(trace_loupe) = mesures.courante().and_then(|m| {
            Trace::nouvelle(
                &cadre_loupe,
                calage,
                m,
                &photo.fiche.id,
                largeur_hd(photo.fiche.dimensions.map(|d| d.0)),
            )
        }) else {
            return;
        };
        let peintre = ui.painter_at(cadre.zone);
        let pixels = contexte.pixels_per_point();
        let rappel = RappelPhoto {
            cible: Cible::Loupe,
            parametres: Parametres {
                vue,
                reglage: self.reglage,
                ..photo.parametres(1.0, [DIAMETRE * pixels; 2])
            },
            table: photo.table(),
            envois: photo.envois(),
        };
        peintre.add(Callback::new_paint_callback(self.disque, rappel));
        let centre = self.disque.center();
        let rayon = DIAMETRE / 2.0;
        for morceau in morceaux_du_disque(trace_loupe.points(), centre, rayon, VIDE_VISEE) {
            tracer_morceau(&peintre, morceau, EPAISSEUR_DROITE);
        }
        let texte = match self.sujet {
            SujetLoupe::Curseur { curseur, .. } => {
                if let Some(bouts) = trace_loupe.trait_de_longueur(h, LONGUEUR_TRAIT) {
                    trait_avec_vide(&peintre, bouts);
                }
                legende(&hauteurs_affichees(contexte, trace), curseur)
            }
            SujetLoupe::Droite { .. } => {
                peintre.circle_filled(centre, RAYON_POINT, Color32::WHITE);
                Some(legende_inclinaison(trace.axe()))
            }
        };
        anneau(&peintre, centre, rayon);
        if let Some(texte) = texte {
            dessiner_legende(&peintre, self.disque, &texte);
        }
    }
}

/// Disque et légende sous lui.
fn encombrement(disque: Rect) -> Rect {
    Rect::from_min_max(
        disque.min,
        Pos2::new(disque.right(), disque.bottom() + HAUTEUR_LEGENDE),
    )
}

/// Disque (carré de `DIAMETRE`) à côté du curseur en `visee`, et son côté : à droite, à gauche si la place manque ;
/// `garde` (côté du dernier geste) passe avant tant qu'il tient. Centré en hauteur sur le curseur, ramené dans la
/// zone. `None` si la zone est trop petite pour la loupe.
fn placer(visee: Pos2, zone: Rect, garde: Option<Cote>) -> Option<(Rect, Cote)> {
    if zone.height() < DIAMETRE + HAUTEUR_LEGENDE {
        return None;
    }
    let ordre = match garde {
        Some(Cote::Gauche) => [Cote::Gauche, Cote::Droite],
        _ => [Cote::Droite, Cote::Gauche],
    };
    let gauche_du_disque = |cote| match cote {
        Cote::Droite => visee.x + ECART,
        Cote::Gauche => visee.x - ECART - DIAMETRE,
    };
    let cote = ordre.into_iter().find(|cote| {
        let x = gauche_du_disque(*cote);
        x >= zone.left() && x + DIAMETRE <= zone.right()
    })?;
    let haut =
        (visee.y - DIAMETRE / 2.0).clamp(zone.top(), zone.bottom() - DIAMETRE - HAUTEUR_LEGENDE);
    let coin = Pos2::new(gauche_du_disque(cote), haut);
    Some((Rect::from_min_size(coin, vec2(DIAMETRE, DIAMETRE)), cote))
}

/// Angle (radians) entre deux directions.
fn ecart_angulaire(a: Direction, b: Direction) -> f64 {
    let vecteur = |d: Direction| {
        let (cap, elevation) = (d.cap.to_radians(), d.elevation.to_radians());
        [
            elevation.cos() * cap.sin(),
            elevation.sin(),
            elevation.cos() * cap.cos(),
        ]
    };
    let (u, v) = (vecteur(a), vecteur(b));
    let produit = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let sinus = produit.iter().map(|c| c * c).sum::<f64>().sqrt();
    sinus.atan2(u[0] * v[0] + u[1] * v[1] + u[2] * v[2])
}

/// Échelle de la photo à l'écran au point `point` : points par radian, moyenne des échelles horizontale et verticale
/// (la perspective étire la photo, différemment selon le sens, loin du centre).
fn echelle_en(cadre: &Cadre, point: Pos2) -> f64 {
    let echelle = |decalage| {
        let a = cadre.depuis_ecran(point - decalage);
        let b = cadre.depuis_ecran(point + decalage);
        f64::from(2.0 * decalage.length()) / ecart_angulaire(a, b)
    };
    (echelle(vec2(0.5, 0.0)) + echelle(vec2(0.0, 0.5))) / 2.0
}

/// Champ vertical (radians) de la loupe pour une photo qui s'affiche à `echelle` points par radian au point visé :
/// agrandissement ×3, sans que le pixel natif de la photo HD (`largeur_hd` pixels pour 360°) dépasse `TEXEL_MAX`
/// pixels physiques (`pixels_par_point` par point), et jamais moins de ×1.
fn champ_de_la_loupe(echelle: f64, pixels_par_point: f64, largeur_hd: f64) -> f64 {
    let texels_par_radian = largeur_hd / TAU;
    let agrandissement =
        (TEXEL_MAX * texels_par_radian / (echelle * pixels_par_point)).clamp(1.0, AGRANDISSEMENT);
    2.0 * (f64::from(DIAMETRE) / 2.0 / (echelle * agrandissement)).atan()
}

/// Vue de la loupe : centrée sur la direction du curseur à la hauteur `h`.
fn vue_de_la_loupe(
    contexte: &Context,
    cadre: &Cadre,
    trace: &Trace,
    h: f64,
    photo: &PhotoOuverte,
    mesures: &Mesures,
    calage: &Calage,
) -> Option<Vue> {
    let verticale = mesures.courante()?.calcul.verticale(&photo.fiche.id)?;
    let direction = direction_brute_a(calage, verticale, h);
    let echelle = echelle_en(cadre, trace.position_a(h)?);
    let largeur = largeur_hd(photo.fiche.dimensions.map(|d| d.0));
    Some(Vue {
        lacet: normaliser_angle((direction.cap - cadre.cap_mesure).to_radians()),
        tangage: direction
            .elevation
            .to_radians()
            .clamp(-FRAC_PI_2, FRAC_PI_2),
        champ_vertical: champ_de_la_loupe(echelle, f64::from(contexte.pixels_per_point()), largeur),
    })
}

/// Intervalle du paramètre `t` (0 à 1) où le segment `[a, b]` est dans le disque, s'il y entre.
fn dans_le_disque(a: Pos2, b: Pos2, centre: Pos2, rayon: f32) -> Option<(f32, f32)> {
    let d = b - a;
    let ac = a - centre;
    let (quadratique, lineaire, constante) =
        (d.length_sq(), ac.dot(d), ac.length_sq() - rayon * rayon);
    let discriminant = lineaire * lineaire - quadratique * constante;
    if quadratique <= 0.0 || discriminant <= 0.0 {
        return None;
    }
    let racine = discriminant.sqrt();
    let debut = ((-lineaire - racine) / quadratique).max(0.0);
    let fin = ((-lineaire + racine) / quadratique).min(1.0);
    (debut < fin).then_some((debut, fin))
}

/// Point du segment `[a, b]` au paramètre `t` ; les bouts exacts à 0 et 1, pour que les morceaux se raccordent.
fn point_du_segment(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        a + (b - a) * t
    }
}

/// Morceaux de la droite dans le disque de centre `centre` et de rayon `rayon`, sans le disque de rayon `vide`.
fn morceaux_du_disque(
    points: &[Option<Pos2>],
    centre: Pos2,
    rayon: f32,
    vide: f32,
) -> Vec<Vec<Pos2>> {
    let mut morceaux: Vec<Vec<Pos2>> = Vec::new();
    for paire in points.windows(2) {
        let (Some(a), Some(b)) = (paire[0], paire[1]) else {
            continue;
        };
        let Some((debut, fin)) = dans_le_disque(a, b, centre, rayon) else {
            continue;
        };
        // Le vide est dans le disque : il ne reste que ce qui le précède et ce qui le suit.
        let tranches = match dans_le_disque(a, b, centre, vide) {
            Some((v0, v1)) => [(debut, v0.min(fin)), (v1.max(debut), fin)],
            None => [(debut, fin), (0.0, 0.0)],
        };
        for (t0, t1) in tranches.into_iter().filter(|(t0, t1)| t0 < t1) {
            let (p, q) = (point_du_segment(a, b, t0), point_du_segment(a, b, t1));
            match morceaux.last_mut() {
                Some(dernier) if dernier.last() == Some(&p) => dernier.push(q),
                _ => morceaux.push(vec![p, q]),
            }
        }
    }
    morceaux
}

/// Trait rouge du curseur, vide autour de son milieu (le point visé), point blanc au centre.
fn trait_avec_vide(peintre: &Painter, [a, b]: [Pos2; 2]) {
    let milieu = a + (b - a) * 0.5;
    let sens = (b - a).normalized() * VIDE_VISEE;
    for bouts in [[a, milieu - sens], [milieu + sens, b]] {
        peintre.line_segment(
            bouts,
            Stroke::new(
                EPAISSEUR_CURSEUR_SURVOL + 2.0,
                Color32::from_black_alpha(110),
            ),
        );
        peintre.line_segment(bouts, Stroke::new(EPAISSEUR_CURSEUR_SURVOL, ROUGE));
    }
    peintre.circle_filled(milieu, RAYON_POINT, Color32::WHITE);
}

/// Anneau blanc de 2 points sur le bord du disque (il cache le crénelage du découpage), liseré sombre autour.
fn anneau(peintre: &Painter, centre: Pos2, rayon: f32) {
    peintre.circle_stroke(
        centre,
        rayon + 1.0,
        Stroke::new(2.0, Color32::from_black_alpha(150)),
    );
    peintre.circle_stroke(centre, rayon - 1.0, Stroke::new(2.0, Color32::WHITE));
}

/// Texte sous le disque : le curseur réglé et la valeur que la visionneuse affiche d'ordinaire à côté de lui. Le pied
/// donne la hauteur du sommet seulement s'il n'y en a qu'un de posé, sinon son décalage.
fn legende(hauteurs: &Hauteurs, curseur: Curseur) -> Option<String> {
    let hauteur = |i| Some(format!("{} m", nombre(hauteurs.hauteur_du_sommet(i)?, 2)));
    match curseur {
        Curseur::Sommet(i) => Some(format!("sommet {}", hauteur(i)?)),
        Curseur::Pied if hauteurs.poses == 1 => Some(format!("pied {}", hauteur(0)?)),
        Curseur::Pied => Some(format!("pied {} m", nombre_signe(hauteurs.pied, 2))),
    }
}

/// Texte sous le disque pendant le pivot : « inclinée de 3,2° à droite », « à gauche » ou « verticale ».
fn legende_inclinaison(axe: f64) -> String {
    if !est_inclinee(axe) {
        return "verticale".to_owned();
    }
    let cote = if axe > 0.0 { "droite" } else { "gauche" };
    format!("inclinée de {}° à {cote}", nombre(axe.abs(), 1))
}

fn dessiner_legende(peintre: &Painter, disque: Rect, texte: &str) {
    let police = FontId::proportional(13.0);
    let largeur = peintre
        .layout_no_wrap(texte.to_owned(), police.clone(), Color32::WHITE)
        .size()
        .x;
    let centre = Pos2::new(disque.center().x, disque.bottom() + 4.0 + 11.0);
    peintre.rect_filled(
        Rect::from_center_size(centre, vec2(largeur + 16.0, 22.0)),
        11.0,
        Color32::from_black_alpha(190),
    );
    peintre.text(centre, Align2::CENTER_CENTER, texte, police, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use eframe::egui::pos2;

    use super::*;

    const ZONE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 450.0));

    fn cadre(champ_degres: f64, lacet: f64, tangage: f64) -> Cadre {
        Cadre {
            cap_mesure: 0.0,
            vue: Vue {
                lacet: lacet.to_radians(),
                tangage: tangage.to_radians(),
                champ_vertical: champ_degres.to_radians(),
            },
            zone: ZONE,
            rapport: 800.0 / 450.0,
        }
    }

    /// Cadre de la loupe pour un point visé de la visionneuse, construit comme `Loupe::dessiner`.
    fn cadre_de_la_loupe(
        cadre: &Cadre,
        point: Pos2,
        pixels_par_point: f64,
        largeur_hd: f64,
    ) -> Cadre {
        let direction = cadre.depuis_ecran(point);
        let champ = champ_de_la_loupe(echelle_en(cadre, point), pixels_par_point, largeur_hd);
        Cadre {
            vue: Vue {
                lacet: normaliser_angle((direction.cap - cadre.cap_mesure).to_radians()),
                tangage: direction.elevation.to_radians(),
                champ_vertical: champ,
            },
            zone: Rect::from_min_size(pos2(0.0, 0.0), vec2(DIAMETRE, DIAMETRE)),
            rapport: 1.0,
            ..*cadre
        }
    }

    fn rapport_des_echelles(cadre: &Cadre, point: Pos2, largeur_hd: f64) -> f64 {
        let loupe = cadre_de_la_loupe(cadre, point, 1.0, largeur_hd);
        echelle_en(&loupe, loupe.zone.center()) / echelle_en(cadre, point)
    }

    #[test]
    fn l_echelle_au_centre_est_celle_de_la_perspective() {
        let c = cadre(70.0, 0.0, 0.0);
        let attendue = 225.0 / (35.0_f64.to_radians()).tan();
        assert!((echelle_en(&c, ZONE.center()) - attendue).abs() < 1e-3 * attendue);
    }

    #[test]
    fn la_loupe_agrandit_trois_fois_au_point_vise_centre_et_bord() {
        for champ in [70.0, 100.0] {
            let c = cadre(champ, 20.0, -5.0);
            for point in [
                ZONE.center(),
                pos2(40.0, 60.0),
                pos2(780.0, 400.0),
                pos2(700.0, 30.0),
            ] {
                let rapport = rapport_des_echelles(&c, point, 1e6);
                assert!(
                    (rapport - 3.0).abs() < 1e-3,
                    "champ {champ}, {point:?} : ×{rapport}"
                );
            }
        }
    }

    #[test]
    fn le_plafond_du_pixel_natif_borne_l_agrandissement() {
        let c = cadre(70.0, 0.0, 0.0);
        let echelle = echelle_en(&c, ZONE.center());
        // 2 × l'échelle à l'écran en texels par radian : plafond à 1,5 × 2 = ×3 exactement ; à 1,2 fois : ×1,8.
        let largeur = 1.2 * echelle * TAU / TEXEL_MAX;
        let champ = champ_de_la_loupe(echelle, 1.0, largeur);
        let agrandissement = f64::from(DIAMETRE) / 2.0 / (champ / 2.0).tan() / echelle;
        assert!((agrandissement - 1.2).abs() < 1e-9, "×{agrandissement}");
        let champ = champ_de_la_loupe(echelle, 1.0, 100.0 * echelle * TAU / TEXEL_MAX);
        let agrandissement = f64::from(DIAMETRE) / 2.0 / (champ / 2.0).tan() / echelle;
        assert!((agrandissement - 3.0).abs() < 1e-9, "×{agrandissement}");
        // Photo très pauvre en pixels : plancher ×1, la photo n'est jamais rétrécie.
        let champ = champ_de_la_loupe(echelle, 1.0, 100.0);
        let agrandissement = f64::from(DIAMETRE) / 2.0 / (champ / 2.0).tan() / echelle;
        assert!((agrandissement - 1.0).abs() < 1e-9, "×{agrandissement}");
        // Écran à 2 pixels par point : le pixel natif pèse plus, le plafond joue plus tôt.
        let largeur = 3.0 * echelle * TAU / TEXEL_MAX;
        assert!(
            champ_de_la_loupe(echelle, 2.0, largeur) > champ_de_la_loupe(echelle, 1.0, largeur)
        );
    }

    #[test]
    fn la_loupe_se_met_a_droite_du_curseur_a_30_points() {
        let (disque, cote) = placer(pos2(300.0, 200.0), ZONE, None).unwrap();
        assert_eq!(cote, Cote::Droite);
        assert_eq!(disque.left(), 330.0);
        assert_eq!(disque.center().y, 200.0);
        assert_eq!(disque.size(), vec2(DIAMETRE, DIAMETRE));
    }

    #[test]
    fn la_loupe_passe_a_gauche_si_la_place_manque_a_droite() {
        let (disque, cote) = placer(pos2(700.0, 200.0), ZONE, None).unwrap();
        assert_eq!(cote, Cote::Gauche);
        assert_eq!(disque.right(), 670.0);
    }

    #[test]
    fn le_cote_garde_tient_tant_qu_il_tient_puis_bascule() {
        // À droite il y aurait la place, mais le geste a commencé à gauche.
        let (disque, cote) = placer(pos2(300.0, 200.0), ZONE, Some(Cote::Gauche)).unwrap();
        assert_eq!((cote, disque.right()), (Cote::Gauche, 270.0));
        // Plus de place à gauche : bascule à droite.
        let (disque, cote) = placer(pos2(100.0, 200.0), ZONE, Some(Cote::Gauche)).unwrap();
        assert_eq!((cote, disque.left()), (Cote::Droite, 130.0));
        // Les deux côtés manquent : pas de loupe.
        let etroite = Rect::from_min_max(pos2(0.0, 0.0), pos2(300.0, 450.0));
        assert!(placer(pos2(150.0, 200.0), etroite, None).is_none());
    }

    #[test]
    fn la_loupe_reste_dans_la_zone_legende_comprise() {
        for y in [-50.0, 0.0, 60.0, 400.0, 450.0, 600.0] {
            let (disque, _) = placer(pos2(300.0, y), ZONE, None).unwrap();
            assert!(
                ZONE.contains_rect(encombrement(disque)),
                "y = {y} : {disque:?}"
            );
        }
        let basse = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 200.0));
        assert!(placer(pos2(300.0, 100.0), basse, None).is_none());
    }

    #[test]
    fn la_droite_est_coupee_au_disque_et_au_vide() {
        let centre = pos2(100.0, 100.0);
        let points: Vec<Option<Pos2>> = (0..=40)
            .map(|i| {
                Some(pos2(
                    100.0 + i as f32 * 0.5 - 10.0,
                    -100.0 + i as f32 * 10.0,
                ))
            })
            .collect();
        let morceaux = morceaux_du_disque(&points, centre, 90.0, 9.0);
        assert_eq!(morceaux.len(), 2, "un morceau de chaque côté du vide");
        for p in morceaux.iter().flatten() {
            let distance = p.distance(centre);
            assert!((8.999..=90.001).contains(&distance), "{p:?} à {distance}");
        }
        // Les bouts touchent le cercle et le vide.
        assert!((morceaux[0][0].distance(centre) - 90.0).abs() < 0.01);
        assert!((morceaux[0].last().unwrap().distance(centre) - 9.0).abs() < 0.01);
    }

    #[test]
    fn une_droite_hors_du_disque_ne_donne_rien() {
        let points = [Some(pos2(0.0, 0.0)), Some(pos2(0.0, 50.0))];
        assert!(morceaux_du_disque(&points, pos2(200.0, 200.0), 90.0, 9.0).is_empty());
    }

    #[test]
    fn la_legende_dit_le_curseur_regle_et_la_valeur() {
        let hauteurs = |poses| Hauteurs {
            pied: 0.12,
            sommets: vec![3.89, 2.12],
            poses,
        };
        let texte = |poses, curseur| legende(&hauteurs(poses), curseur).unwrap();
        // Un seul sommet posé : le pied montre la hauteur de ce sommet.
        assert_eq!(texte(1, Curseur::Sommet(0)), "sommet 3,77 m");
        assert_eq!(texte(1, Curseur::Pied), "pied 3,77 m");
        // Le sommet réglé sans être posé, et le curseur en attente.
        assert_eq!(texte(0, Curseur::Sommet(0)), "sommet 3,77 m");
        assert_eq!(texte(1, Curseur::Sommet(1)), "sommet 2,00 m");
        // Sans sommet posé, ou avec plusieurs : le décalage du pied.
        assert_eq!(texte(0, Curseur::Pied), "pied +0,12 m");
        assert_eq!(texte(2, Curseur::Pied), "pied +0,12 m");
        // Un indice périmé n'a pas de légende.
        assert_eq!(legende(&hauteurs(1), Curseur::Sommet(5)), None);
    }

    #[test]
    fn la_legende_du_pivot_dit_l_inclinaison_et_son_cote() {
        assert_eq!(legende_inclinaison(3.2), "inclinée de 3,2° à droite");
        assert_eq!(legende_inclinaison(-12.0), "inclinée de 12,0° à gauche");
        assert_eq!(legende_inclinaison(0.0), "verticale");
        assert_eq!(legende_inclinaison(-0.01), "verticale");
    }

    #[test]
    fn l_ecart_angulaire_est_celui_de_deux_directions() {
        let a = Direction {
            cap: 10.0,
            elevation: 0.0,
        };
        let b = Direction {
            cap: 10.0,
            elevation: 30.0,
        };
        assert!((ecart_angulaire(a, b) - 30.0_f64.to_radians()).abs() < 1e-12);
    }
}
