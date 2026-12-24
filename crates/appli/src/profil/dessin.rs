// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Peinture du graphique dans l'interface, et survol : position, hauteur et résultat mis en évidence.

use coeur::profil::{Cote, Origine};
use eframe::egui::epaint::Mesh;
use eframe::egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};
use interface::theme::{self, nombre};

use super::coupe::Coupe;
use super::etat::Survol;
use super::etiquettes::Boite;
use super::poignees::Poignees;
use super::recalage::Curseur;
use super::saisie::{Geste, Saisie};
use super::scene::{self, Align, Encre, Forme, Point, Police, Resultat, Scene, Sujet, Texte};

/// Couleurs du site (`src/style.css`), communes au graphique et à la carte.
pub const SOL: Color32 = Color32::from_rgb(0x8d, 0x6e, 0x63);
pub const CHUTE: Color32 = Color32::from_rgb(0xe8, 0x71, 0x0a);
pub const TALUS: Color32 = Color32::from_rgb(0xd9, 0x30, 0x25);
const TERRE: Color32 = Color32::from_rgb(0xa1, 0x88, 0x7f);
const CAMERA: Color32 = Color32::from_rgb(0x0b, 0x6f, 0xb6);

/// Distance au pointeur sous laquelle une chute ou un talus est mis en évidence.
const PROCHE: f32 = 10.0;
/// Épaisseur ajoutée au trait mis en évidence.
const EVIDENCE: f32 = 3.0;
/// Opacité du fond des étiquettes.
const OPACITE_FOND: f32 = 0.85;

/// Texte des images exportées en thème sombre : celui d'egui (gris 140) y est peu lisible, surtout atténué.
const TEXTE_EXPORT_SOMBRE: Color32 = Color32::from_gray(225);

/// Couleurs du graphique dans le thème de l'interface.
pub(super) struct Palette {
    sombre: bool,
    pub(super) fond: Color32,
    pub(super) texte: Color32,
}

impl Palette {
    pub(super) fn clair() -> Self {
        let visuals = eframe::egui::Visuals::light();
        Self {
            sombre: false,
            fond: visuals.panel_fill,
            texte: visuals.text_color(),
        }
    }

    pub(super) fn sombre() -> Self {
        let visuals = eframe::egui::Visuals::dark();
        Self {
            sombre: true,
            fond: visuals.panel_fill,
            texte: TEXTE_EXPORT_SOMBRE,
        }
    }

    pub(super) fn du_theme(ui: &Ui) -> Self {
        Self {
            sombre: ui.visuals().dark_mode,
            fond: ui.visuals().panel_fill,
            texte: ui.visuals().text_color(),
        }
    }

    pub(super) fn couleur(&self, encre: Encre) -> Color32 {
        let selon = |sombre: Color32, clair: Color32| if self.sombre { sombre } else { clair };
        match encre {
            Encre::Texte => self.texte,
            Encre::Discret => self.texte.lerp_to_gamma(self.fond, 0.4),
            Encre::Grille => self.texte.lerp_to_gamma(self.fond, 0.82),
            Encre::Sol => selon(Color32::from_rgb(0xb0, 0x8d, 0x80), SOL),
            Encre::Terre => TERRE.gamma_multiply(0.35),
            Encre::Plateforme => selon(
                Color32::from_rgb(0x8b, 0x91, 0x96),
                Color32::from_rgb(0x5f, 0x63, 0x68),
            ),
            // Plus pâle que les curseurs de la carte ; plus soutenu sur fond clair, où le nom et la largeur se lisent
            Encre::Accotement => selon(
                Color32::from_rgb(0xff, 0xeb, 0x8a),
                Color32::from_rgb(0xd1, 0xa9, 0x3a),
            ),
            Encre::Chute => selon(CHUTE, Color32::from_rgb(0xb3, 0x54, 0x00)),
            Encre::Talus => selon(Color32::from_rgb(0xf0, 0x67, 0x5d), TALUS),
            Encre::Camera => CAMERA,
            Encre::Vigilance => theme::texte_colore_selon(self.sombre, theme::COULEUR_VIGILANCE),
            // Pente du profil en long (`--raide` du site)
            Encre::Pente => selon(
                Color32::from_rgb(0xce, 0x93, 0xd8),
                Color32::from_rgb(0x8e, 0x24, 0xaa),
            ),
            // Bande des travers du graphique du dessus : texte au dixième de son opacité
            Encre::Bande => self.texte.gamma_multiply(0.07),
            // Eau de la BD TOPO (`--eau` du site)
            Encre::Eau => Color32::from_rgb(0x1a, 0x73, 0xe8),
            Encre::EauTexte => selon(
                Color32::from_rgb(0x7c, 0xc4, 0xf5),
                Color32::from_rgb(0x1a, 0x73, 0xe8),
            ),
            // Fond brut sous un tablier (`--fond-pont.sec` et `.eau` du site : brun et bleu translucides)
            Encre::FondPont => selon(
                Color32::from_rgba_unmultiplied(0xa1, 0x88, 0x7f, 46),
                Color32::from_rgba_unmultiplied(0xa1, 0x88, 0x7f, 64),
            ),
            Encre::FondPontEau => Color32::from_rgba_unmultiplied(0x4a, 0x90, 0xd9, 71),
            // Nuage LiDAR HD, analyse fine : herbe (`--herbe` du site), et canopée en vert forêt
            Encre::Herbe => selon(
                Color32::from_rgb(0xae, 0xd5, 0x81),
                Color32::from_rgb(0x68, 0x9f, 0x38),
            ),
            Encre::Vegetation => Color32::from_rgb(0x22, 0x8b, 0x22),
            // Peinture au sol : blanc, liseré gris (`--ligne-blanche` du site)
            Encre::Peinture => Color32::WHITE,
        }
    }
}

fn police_egui(police: Police) -> FontId {
    if police.grasse {
        FontId::new(police.taille, theme::famille_grasse())
    } else {
        FontId::proportional(police.taille)
    }
}

/// Graphique composé, gardé tant que le profil et la place ne changent pas.
#[derive(Default)]
pub struct SceneGardee {
    /// Numéro du profil, taille, et hauteur de la caméra en millimètres.
    cle: Option<(u64, [i32; 2], i64)>,
    scene: Option<Scene>,
}

impl SceneGardee {
    fn obtenir(&mut self, ui: &Ui, sujet: &Sujet, version: u64, taille: Vec2) -> Option<&Scene> {
        let cle = (
            version,
            [taille.x, taille.y].map(|cote| cote.round() as i32),
            (1000.0 * sujet.hauteur_camera).round() as i64,
        );
        if self.cle != Some(cle) {
            let mesurer = |texte: &str, police: Police| {
                ui.painter()
                    .layout_no_wrap(texte.to_owned(), police_egui(police), Color32::WHITE)
                    .size()
                    .x
            };
            self.scene = scene::composer(sujet, (taille.x, taille.y), &mesurer);
            self.cle = Some(cle);
        }
        self.scene.as_ref()
    }
}

/// Ce que le pointeur fait sur le graphique.
#[derive(Default)]
pub struct Interaction {
    pub survol: Option<Survol>,
    pub geste: Option<Geste>,
    /// Une canopée dépasse le haut du cadre : la légende le dit.
    pub canopee: bool,
}

/// Dessine le graphique dans la place de `reponse`, avec ses poignées.
pub fn afficher(
    ui: &Ui,
    reponse: &Response,
    sujet: &Sujet,
    (version, curseurs): (u64, &[Curseur]),
    (gardee, saisie): (&mut SceneGardee, &mut Saisie),
) -> Interaction {
    let rect = reponse.rect;
    let peintre = ui.painter_at(rect);
    let palette = Palette::du_theme(ui);
    let Some(scene) = gardee.obtenir(ui, sujet, version, rect.size()) else {
        let texte = "Agrandissez la fenêtre pour voir le graphique";
        let centre = rect.center();
        let couleur = palette.couleur(Encre::Discret);
        let police = police_egui(Police::LEGERE);
        peintre.text(centre, Align2::CENTER_CENTER, texte, police, couleur);
        return Interaction::default();
    };
    let toile = Toile {
        peintre: &peintre,
        origine: rect.min,
        palette: &palette,
    };
    let pointeur = reponse.hover_pos().map(|p| {
        let depuis = p - rect.min;
        (depuis.x, depuis.y)
    });
    let poignees = Poignees {
        sujet,
        curseurs,
        cadre: &scene.cadre,
        origine: rect.min,
    };
    let geste = poignees.regler(ui, pointeur, saisie);
    // Sur une poignée, le pointeur ne désigne rien d'autre
    let survol = pointeur
        .filter(|_| saisie.active().is_none())
        .and_then(|p| survoler(scene, sujet.photo()?, p));
    // Rien ne dépasse : le travers est peint coupé à son cadre, le profil en long à sa bande ; la clé
    // de lecture, sous le graphique, reste entière.
    let evidence = survol.and_then(|s| s.resultat);
    let peintre_du_long = peintre.with_clip_rect(toile.rect(&scene.boite_du_long));
    let peintre_du_cadre = peintre.with_clip_rect(toile.rect(&scene.cadre.boite));
    let toile_du_long = Toile {
        peintre: &peintre_du_long,
        origine: rect.min,
        palette: &palette,
    };
    let toile_du_cadre = Toile {
        peintre: &peintre_du_cadre,
        origine: rect.min,
        palette: &palette,
    };
    for forme in &scene.formes {
        toile_du_cadre.peindre(forme, evidence);
    }
    for forme in &scene.formes_du_long {
        toile_du_long.peindre(forme, evidence);
    }
    for forme in &scene.formes_de_la_cle {
        toile.peindre(forme, evidence);
    }
    for texte in &scene.textes {
        toile.ecrire(texte);
    }
    if let Some(abscisse) = survol.and_then(|s| s.abscisse)
        && let Some(photo) = sujet.photo()
    {
        toile.reticule(scene, sujet, photo, abscisse);
    }
    let jaune = palette.couleur(Encre::Accotement);
    let active = saisie.active();
    if let Some((point, texte)) = poignees.dessiner(&peintre, jaune, pointeur.is_some(), active) {
        toile.bulle(scene, point, texte.to_owned());
    }
    Interaction {
        survol,
        geste,
        canopee: scene.canopee,
    }
}

/// Ce que le pointeur désigne ; `None` hors du cadre.
fn survoler(scene: &Scene, photo: &Coupe, pointeur: Point) -> Option<Survol> {
    let Boite {
        gauche,
        haut,
        droite,
        bas,
    } = scene.cadre.boite;
    let (x, y) = pointeur;
    if !(gauche..=droite).contains(&x) || !(haut..=bas).contains(&y) {
        return None;
    }
    let abscisse = scene.cadre.abscisse(x);
    let resultat = scene
        .formes
        .iter()
        .filter_map(|forme| match forme {
            Forme::Trait {
                points,
                resultat: Some(resultat),
                ..
            } => Some((distance_au_trait(pointeur, points), *resultat)),
            _ => None,
        })
        .filter(|(distance, _)| *distance <= PROCHE)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, resultat)| resultat);
    Some(Survol {
        abscisse: photo.altitude(abscisse).map(|_| abscisse),
        resultat,
    })
}

/// Distance d'un point au trait de `points[0]` à `points[1]`.
fn distance_au_trait((x, y): Point, points: &[Point]) -> f32 {
    let [(xa, ya), (xb, yb)] = points[..] else {
        return f32::INFINITY;
    };
    let (dx, dy) = (xb - xa, yb - ya);
    let carre = dx * dx + dy * dy;
    let t = if carre > 0.0 {
        (((x - xa) * dx + (y - ya) * dy) / carre).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - xa - t * dx).hypot(y - ya - t * dy)
}

/// Position, place par rapport aux bords et hauteur du terrain à l'abscisse survolée.
fn textes_du_survol(sujet: &Sujet, photo: &Coupe, abscisse: f64, altitude: f64) -> Vec<String> {
    let origine = match sujet.origine {
        Origine::Camera => "de la caméra",
        Origine::Axe => "de l'axe",
    };
    let mut lignes = Vec::with_capacity(3);
    lignes.push(if abscisse.abs() < 0.05 {
        format!("à la verticale {origine}")
    } else {
        let cote = if abscisse < 0.0 { "gauche" } else { "droite" };
        format!("{} m à {cote} {origine}", nombre(abscisse.abs(), 1))
    });
    let au_dela = Cote::TOUS.into_iter().find_map(|cote| {
        let reste = cote.signe() * (abscisse - photo.bord(cote)?);
        (reste > 0.0).then_some((cote, reste))
    });
    match au_dela {
        Some((cote, reste)) => {
            let nom = match cote {
                Cote::Gauche => "gauche",
                Cote::Droit => "droit",
            };
            lignes.push(format!("{} m au-delà du bord {nom}", nombre(reste, 1)));
        }
        None if photo.bords.gauche.is_some() && photo.bords.droit.is_some() => {
            lignes.push("sur la plateforme".to_owned());
        }
        None => {}
    }
    let hauteur = altitude - sujet.etendue.zero;
    lignes.push(if hauteur.abs() < 0.005 {
        "au niveau de la plateforme".to_owned()
    } else {
        let sens = if hauteur < 0.0 {
            "plus bas que"
        } else {
            "plus haut que"
        };
        format!(
            "{} m {sens} la plateforme {}",
            nombre(hauteur.abs(), 2),
            sous_l_origine(sujet)
        )
    });
    lignes
}

fn sous_l_origine(sujet: &Sujet) -> &'static str {
    match sujet.origine {
        Origine::Camera => "sous la caméra",
        Origine::Axe => "dans l'axe",
    }
}

/// Où et avec quelles couleurs peindre la scène.
struct Toile<'a> {
    peintre: &'a Painter,
    origine: Pos2,
    palette: &'a Palette,
}

impl Toile<'_> {
    fn place(&self, (x, y): Point) -> Pos2 {
        self.origine + vec2(x, y)
    }

    fn rect(&self, boite: &Boite) -> Rect {
        Rect::from_min_max(
            self.place((boite.gauche, boite.haut)),
            self.place((boite.droite, boite.bas)),
        )
    }

    fn peindre(&self, forme: &Forme, en_evidence: Option<Resultat>) {
        match forme {
            Forme::Trait {
                points,
                epaisseur,
                encre,
                tirets,
                resultat,
            } => {
                let evidence = resultat.is_some() && *resultat == en_evidence;
                let epaisseur = epaisseur + if evidence { EVIDENCE } else { 0.0 };
                let trait_ = Stroke::new(epaisseur, self.palette.couleur(*encre));
                let points: Vec<Pos2> = points.iter().map(|&p| self.place(p)).collect();
                match tirets {
                    Some((tiret, vide)) => {
                        self.peintre
                            .extend(Shape::dashed_line(&points, trait_, *tiret, *vide));
                    }
                    None => {
                        self.peintre.add(Shape::line(points, trait_));
                    }
                }
            }
            Forme::Surface { ligne, bas, encre } => self.remplir(ligne, *bas, *encre),
            Forme::Triangle(sommets, encre) => {
                let sommets = sommets.map(|p| self.place(p)).to_vec();
                let couleur = self.palette.couleur(*encre);
                self.peintre
                    .add(Shape::convex_polygon(sommets, couleur, Stroke::NONE));
            }
            Forme::Disque {
                centre,
                rayon,
                encre,
            } => {
                self.peintre.circle(
                    self.place(*centre),
                    *rayon,
                    self.palette.couleur(*encre),
                    Stroke::new(1.0, self.palette.fond),
                );
            }
            Forme::Carre {
                centre,
                cote,
                encre,
            } => {
                let rect = Rect::from_center_size(self.place(*centre), Vec2::splat(*cote));
                self.peintre.rect(
                    rect,
                    0.0,
                    self.palette.couleur(*encre),
                    Stroke::new(1.0, Color32::from_rgb(0x5f, 0x63, 0x68)),
                    StrokeKind::Inside,
                );
            }
            Forme::Encadre(boite, encre) => {
                let contour = Stroke::new(1.5, self.palette.couleur(*encre));
                let fond = self.palette.fond;
                self.peintre
                    .rect(self.rect(boite), 3.0, fond, contour, StrokeKind::Inside);
            }
        }
    }

    /// Bande de triangles entre la ligne et le bas : le terrain n'est pas un polygone convexe.
    fn remplir(&self, ligne: &[Point], bas: f32, encre: Encre) {
        let couleur = self.palette.couleur(encre);
        let mut maillage = Mesh::default();
        for (k, &(x, y)) in ligne.iter().enumerate() {
            maillage.colored_vertex(self.place((x, y)), couleur);
            maillage.colored_vertex(self.place((x, bas)), couleur);
            if k > 0 {
                let i = 2 * k as u32;
                maillage.add_triangle(i - 2, i - 1, i);
                maillage.add_triangle(i - 1, i, i + 1);
            }
        }
        self.peintre.add(Shape::mesh(maillage));
    }

    fn ecrire(&self, texte: &Texte) {
        let couleur = self.palette.couleur(texte.ligne.encre);
        let police = police_egui(texte.ligne.police);
        let galerie = self
            .peintre
            .layout_no_wrap(texte.ligne.texte.clone(), police, couleur);
        let ancrage = match texte.align {
            Align::Debut => Align2::LEFT_CENTER,
            Align::Milieu => Align2::CENTER_CENTER,
            Align::Fin => Align2::RIGHT_CENTER,
        };
        let rect = ancrage.anchor_size(self.place(texte.place), galerie.size());
        if texte.sur_fond {
            let fond = self.palette.fond.gamma_multiply(OPACITE_FOND);
            self.peintre
                .rect_filled(rect.expand2(vec2(2.0, 0.0)), 3.0, fond);
        }
        self.peintre.galley(rect.min, galerie, couleur);
    }

    /// Trait vertical, point sur le terrain de la photo et bulle à côté.
    fn reticule(&self, scene: &Scene, sujet: &Sujet, photo: &Coupe, abscisse: f64) {
        let Some(altitude) = photo.altitude(abscisse) else {
            return;
        };
        let cadre = self.rect(&scene.cadre.boite);
        let point = self.place((scene.cadre.x(abscisse), scene.cadre.y(altitude)));
        let discret = self.palette.couleur(Encre::Discret);
        self.peintre
            .vline(point.x, cadre.y_range(), Stroke::new(1.0, discret));
        let contour = Stroke::new(2.0, self.palette.texte);
        self.peintre.circle(point, 4.0, self.palette.fond, contour);
        let texte = textes_du_survol(sujet, photo, abscisse, altitude).join("\n");
        self.bulle(scene, point, texte);
    }

    /// Texte à côté d'un point, gardé dans le cadre.
    fn bulle(&self, scene: &Scene, point: Pos2, texte: String) {
        let cadre = self.rect(&scene.cadre.boite);
        let police = police_egui(Police::LEGERE);
        let galerie = self
            .peintre
            .layout_no_wrap(texte, police, self.palette.texte);
        let taille = galerie.size() + vec2(12.0, 8.0);
        let gauche = if point.x + 10.0 + taille.x <= cadre.right() {
            point.x + 10.0
        } else {
            point.x - 10.0 - taille.x
        };
        let haut = if point.y - 10.0 - taille.y >= cadre.top() {
            point.y - 10.0 - taille.y
        } else {
            (point.y + 10.0).min(cadre.bottom() - taille.y)
        };
        let bulle = Rect::from_min_size(pos2(gauche, haut), taille);
        let lisere = Stroke::new(1.0, self.palette.couleur(Encre::Grille));
        self.peintre
            .rect(bulle, 3.0, self.palette.fond, lisere, StrokeKind::Inside);
        self.peintre
            .galley(bulle.min + vec2(6.0, 4.0), galerie, self.palette.texte);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::{Cas, largeur_approchee};
    use crate::profil::preferences::Element;

    #[test]
    fn le_texte_attenue_d_une_image_exportee_sombre_reste_lisible() {
        let palette = Palette::sombre();
        let [texte, fond] =
            [palette.couleur(Encre::Discret), palette.fond].map(interface::theme::luminance);
        // Contraste minimal d'un texte courant (WCAG 2.x, niveau AA).
        assert!((texte + 0.05) / (fond + 0.05) >= 4.5);
    }

    #[test]
    fn le_survol_dit_la_position_et_met_la_chute_en_evidence() {
        let cas = Cas::en_remblai();
        let sujet = cas.sujet();
        let scene =
            scene::composer(&sujet, (1100.0, 360.0), &largeur_approchee).expect("assez de place");
        let photo = sujet.photo().expect("travers de la photo");
        let fleche = scene
            .formes
            .iter()
            .find_map(|forme| match forme {
                Forme::Trait {
                    points,
                    resultat: Some(r),
                    ..
                } if r.element == Element::Chute => Some(points[0]),
                _ => None,
            })
            .expect("flèche de la chute");
        let survol = survoler(&scene, photo, (fleche.0 + 3.0, fleche.1 + 6.0)).expect("survol");
        assert_eq!(
            survol.resultat,
            Some(Resultat {
                element: Element::Chute,
                cote: Cote::Droit
            })
        );
        assert!(survol.abscisse.is_some_and(|x| x > 3.5));
        assert_eq!(survoler(&scene, photo, (0.0, 0.0)), None);
    }

    #[test]
    fn la_bulle_situe_le_point_par_rapport_aux_bords() {
        let cas = Cas::en_remblai();
        let sujet = cas.sujet();
        let photo = sujet.photo().expect("travers de la photo");
        let textes = |x: f64| textes_du_survol(&sujet, photo, x, photo.altitude(x).unwrap());
        assert_eq!(
            textes(0.0),
            [
                "à la verticale de la caméra",
                "sur la plateforme",
                "au niveau de la plateforme"
            ]
        );
        let dehors = textes(7.0);
        assert_eq!(dehors[0], "7,0 m à droite de la caméra");
        assert!(dehors[1].ends_with("au-delà du bord droit"));
        assert!(dehors[2].contains("plus bas que la plateforme"));
    }
}
