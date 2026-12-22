// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cadastre sur la carte : parcelles teintées (le domaine public n'en a pas), bâtiments, bornes de propriété, section et
//! numéro. Dessin et couleurs de `web-measures` (`src/carte-styles.js`).

use std::sync::Arc;

use coeur::sig::remplissage::trapezes;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    Align, Color32, Context, FontId, Galley, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2,
};
use geo::geodesie::LonLat;
use interface::theme::famille_grasse;
use services::ClientWeb;
use services::cadastre::{self, section_courte};
use services::mvt::{CoucheMvt, GeometrieMvt};
use walkers::Projector;

use crate::couches_fixes::FormesDecoupees;
use crate::remplissage::{maillage_des_trapezes, maillage_du_polygone};
use crate::tuiles_vectorielles::{Cadrage, CleTuile, ReserveTuiles, TuilePrete, en_mercator};

/// Les zooms de `web-measures` comptent des tuiles de 512 points, ceux de la carte des tuiles de 256 : à la même échelle,
/// un de plus ici.
const ECART_ZOOM_WEB: f64 = 1.0;
/// Zoom des parcelles, puis des bâtiments, des bornes et des numéros (16 et 17 dans `web-measures`).
const ZOOM_PARCELLES: f64 = 16.0 + ECART_ZOOM_WEB;
const ZOOM_DETAILS: f64 = 17.0 + ECART_ZOOM_WEB;

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x80, 0x00);
const TEINTE_PARCELLE: Color32 = Color32::from_rgba_unmultiplied_const(0xff, 0x80, 0x00, 31);
const FOND_BATIMENT: Color32 = Color32::from_rgba_unmultiplied_const(0xc1, 0x7d, 0x73, 115);
const CONTOUR_BATIMENT: Color32 = Color32::from_rgba_unmultiplied_const(0xb5, 0x80, 0xff, 115);
const CONTOUR_BORNE: Color32 = Color32::from_rgb(0xff, 0x4f, 0xd8);
const VIOLET_NUMERO: Color32 = Color32::from_rgb(0x6a, 0x00, 0xff);
/// Parcelle où se tient la caméra, et parcelle visée.
const JAUNE_CAMERA: [u8; 3] = [0xf2, 0xc2, 0x00];
const VERT_VISEE: [u8; 3] = [0x1b, 0x9e, 0x3e];
/// Opacité (sur 255) du fond d'une parcelle mise en évidence.
const OPACITE_EVIDENCE: u8 = 77;
const RAYON_BORNE: f32 = 3.0;
const TAILLE_NUMERO: f32 = 13.75;
const INTERLIGNE_NUMERO: f32 = 16.0;

/// Côté d'une tuile dans ses coordonnées propres.
const COTE_LOCAL: f32 = 4096.0;

/// Polygones d'une couche, en coordonnées de la tuile.
#[derive(Default)]
struct Polygones {
    trapezes: Vec<[[f32; 2]; 4]>,
    /// Anneaux et leur emprise, sans répéter le premier sommet.
    contours: Vec<(Rect, Vec<Pos2>)>,
}

impl Polygones {
    fn ajouter(&mut self, mut anneaux: Vec<Vec<[f32; 2]>>) {
        // Rien au-dessus ni au-dessous de la tuile : sa marge est dessinée par ses voisines.
        self.trapezes.extend(trapezes(&anneaux, 0.0, COTE_LOCAL));
        for anneau in &mut anneaux {
            if anneau.len() > 1 && anneau.first() == anneau.last() {
                anneau.pop();
            }
            let sommets: Vec<Pos2> = anneau.iter().copied().map(Pos2::from).collect();
            self.contours.push((Rect::from_points(&sommets), sommets));
        }
    }

    fn fond(&self, placement: &Placement, couleur: Color32) -> Shape {
        maillage_des_trapezes(&self.trapezes, couleur, |p| placement.point(p.into())).into()
    }

    fn traits<'a>(
        &'a self,
        placement: &'a Placement,
        zone: Rect,
        trait_: Stroke,
    ) -> impl Iterator<Item = Shape> + 'a {
        let zone = zone.expand(trait_.width);
        self.contours
            .iter()
            .filter(move |(emprise, _)| {
                Rect::from_min_max(placement.point(emprise.min), placement.point(emprise.max))
                    .intersects(zone)
            })
            .map(move |(_, sommets)| {
                let points = sommets.iter().map(|&p| placement.point(p)).collect();
                Shape::closed_line(points, trait_)
            })
    }
}

/// Passage des coordonnées d'une tuile à l'écran.
struct Placement {
    origine: Pos2,
    echelle: Vec2,
}

impl Placement {
    fn new(emprise: Rect) -> Self {
        Self {
            origine: emprise.min,
            echelle: emprise.size() / COTE_LOCAL,
        }
    }

    fn point(&self, p: Pos2) -> Pos2 {
        self.origine + p.to_vec2() * self.echelle
    }
}

/// Tuile du cadastre préparée pour le dessin, en coordonnées de la tuile.
#[derive(Default)]
struct TraceCadastre {
    parcelles: Polygones,
    batiments: Polygones,
    bornes: Vec<Pos2>,
    /// Section et numéro, l'une au-dessus de l'autre.
    numeros: Vec<(Pos2, String)>,
}

impl TraceCadastre {
    fn preparer(cle: CleTuile, couches: &[CoucheMvt]) -> Self {
        let n = f64::from(1u32 << cle.z);
        let local = |p: LonLat| {
            let m = en_mercator(p);
            [
                ((m.x * n - f64::from(cle.x)) * f64::from(COTE_LOCAL)) as f32,
                ((m.y * n - f64::from(cle.y)) * f64::from(COTE_LOCAL)) as f32,
            ]
        };
        // Un point de la marge appartient à la tuile voisine : il serait dessiné deux fois.
        let dans_la_tuile =
            |p: &Pos2| (0.0..COTE_LOCAL).contains(&p.x) && (0.0..COTE_LOCAL).contains(&p.y);
        let mut trace = Self::default();
        for (nom, entite) in couches
            .iter()
            .flat_map(|couche| couche.entites.iter().map(|e| (couche.nom.as_str(), e)))
        {
            match &entite.geometrie {
                GeometrieMvt::Anneaux(anneaux) => {
                    let anneaux = anneaux
                        .iter()
                        .map(|anneau| anneau.iter().map(|&p| local(p)).collect())
                        .collect();
                    match nom {
                        cadastre::PARCELLES => trace.parcelles.ajouter(anneaux),
                        cadastre::BATIMENTS => trace.batiments.ajouter(anneaux),
                        _ => {}
                    }
                }
                GeometrieMvt::Points(points) => {
                    let points = points.iter().map(|&p| Pos2::from(local(p)));
                    let mut points = points.filter(dans_la_tuile);
                    match nom {
                        cadastre::BORNES => trace.bornes.extend(points),
                        cadastre::POINTS_D_ETIQUETTE => {
                            let attribut =
                                |nom: &str| entite.attributs.get(nom).map_or("", String::as_str);
                            let texte = texte_du_numero(
                                section_courte(attribut("section")),
                                attribut("numero"),
                            );
                            trace.numeros.extend(points.next().map(|p| (p, texte)));
                        }
                        _ => {}
                    }
                }
                GeometrieMvt::Lignes(_) => {}
            }
        }
        trace
    }
}

/// Texte de l'étiquette d'une parcelle : la section au-dessus du numéro.
pub fn texte_du_numero(section: &str, numero: &str) -> String {
    format!("{section}\n{numero}")
}

/// Étiquette d'une parcelle centrée en `centre` : violet des numéros du Parcellaire Express, liseré blanc.
pub struct Etiquette {
    texte: Arc<Galley>,
    centre: Pos2,
}

impl Etiquette {
    pub fn nouvelle(contexte: &Context, texte: &str, centre: Pos2) -> Self {
        let mut mise_en_page = LayoutJob::single_section(
            texte.to_owned(),
            TextFormat {
                font_id: FontId::new(TAILLE_NUMERO, famille_grasse()),
                color: VIOLET_NUMERO,
                line_height: Some(INTERLIGNE_NUMERO),
                ..TextFormat::default()
            },
        );
        mise_en_page.halign = Align::Center;
        Self {
            texte: contexte.fonts_mut(|polices| polices.layout_job(mise_en_page)),
            centre,
        }
    }

    pub fn cadre(&self) -> Rect {
        Rect::from_center_size(self.centre, self.texte.size() + Vec2::splat(3.0))
    }

    pub fn formes(&self, pixels_par_point: f32) -> Vec<Shape> {
        // En pixels entiers : sinon egui arrondirait chaque copie de son côté.
        let pixels = |points: f32| (points * pixels_par_point).round() / pixels_par_point;
        // Le texte est centré sur son abscisse.
        let haut = self.centre - vec2(0.0, self.texte.size().y / 2.0);
        let haut = pos2(pixels(haut.x), pixels(haut.y));
        let (droit, biais) = (pixels(1.5), pixels(1.0));
        let mut formes: Vec<Shape> = [
            (-droit, 0.0),
            (droit, 0.0),
            (0.0, -droit),
            (0.0, droit),
            (-biais, -biais),
            (biais, -biais),
            (-biais, biais),
            (biais, biais),
        ]
        .into_iter()
        .map(|(x, y)| {
            Shape::galley_with_override_text_color(
                haut + vec2(x, y),
                Arc::clone(&self.texte),
                Color32::WHITE,
            )
        })
        .collect();
        formes.push(Shape::galley(haut, Arc::clone(&self.texte), VIOLET_NUMERO));
        formes
    }
}

/// Parcelles mises en évidence, chacune par ses anneaux.
#[derive(Clone, Copy, Default)]
pub struct ParcellesEnEvidence<'a> {
    pub de_la_camera: Option<&'a [Vec<LonLat>]>,
    pub visee: Option<&'a [Vec<LonLat>]>,
    /// Change quand l'une d'elles change.
    pub version: u64,
}

/// Interpolation linéaire entre des couples (zoom de `web-measures`, largeur), bornée aux extrémités.
fn largeur(zoom: f64, paliers: [(f64, f64); 3]) -> f32 {
    let zoom = zoom - ECART_ZOOM_WEB;
    let [(z0, l0), (z1, l1), (z2, l2)] = paliers;
    let entre = |za: f64, la: f64, zb: f64, lb: f64| {
        la + ((zoom - za) / (zb - za)).clamp(0.0, 1.0) * (lb - la)
    };
    let valeur = if zoom < z1 {
        entre(z0, l0, z1, l1)
    } else {
        entre(z1, l1, z2, l2)
    };
    valeur as f32
}

fn largeur_limite(zoom: f64) -> f32 {
    largeur(zoom, [(15.0, 0.6), (18.0, 1.6), (21.0, 2.5)])
}

fn largeur_evidence(zoom: f64) -> f32 {
    largeur(zoom, [(15.0, 2.0), (18.0, 3.5), (21.0, 5.0)])
}

/// Zoom des tuiles à charger pour le zoom de la carte ; `None` si le cadastre n'est pas encore visible.
fn zoom_des_tuiles(zoom: f64) -> Option<u8> {
    (zoom >= ZOOM_PARCELLES)
        .then(|| ((zoom - ECART_ZOOM_WEB).floor() as u8).min(cadastre::ZOOM_TUILES_MAX))
}

pub struct CadastreCarte {
    tuiles: ReserveTuiles<TraceCadastre>,
}

impl CadastreCarte {
    pub fn new(client: Arc<ClientWeb>, contexte: Context) -> Self {
        let charger = move |cle: CleTuile| {
            let couches = cadastre::tuile(&client, cle.z, cle.x, cle.y)?;
            Ok(TraceCadastre::preparer(cle, &couches))
        };
        Self {
            tuiles: ReserveTuiles::new(contexte, charger),
        }
    }

    /// Vrai tant que des tuiles sont attendues.
    pub fn en_cours(&self) -> bool {
        self.tuiles.en_cours()
    }

    /// Vrai si la dernière tuile demandée n'a pas été fournie.
    pub fn en_panne(&self) -> bool {
        self.tuiles.en_panne()
    }

    /// Vide la mémoire (après le vidage du cache).
    pub fn reinitialiser(&self) {
        self.tuiles.reinitialiser();
    }

    /// Change quand une tuile arrive ou échoue.
    pub fn version(&self) -> u64 {
        self.tuiles.version()
    }

    /// Demande les tuiles visibles qui manquent : à appeler à chaque image.
    pub fn demander_visibles(&self, projector: &Projector, zone: Rect, zoom: f64) {
        if let Some(z) = zoom_des_tuiles(zoom) {
            self.tuiles.demander_visibles(projector, zone, z);
        }
    }

    fn visibles(
        &self,
        projector: &Projector,
        zone: Rect,
        zoom: f64,
    ) -> Vec<TuilePrete<TraceCadastre>> {
        let cadrage = Cadrage::new(projector, zone, zoom);
        zoom_des_tuiles(zoom)
            .map(|z| self.tuiles.visibles(projector, &cadrage, zone, z))
            .unwrap_or_default()
    }

    /// Parcelles et bâtiments, puis parcelles mises en évidence : sous les voies et le filaire.
    pub fn formes_parcelles(
        &self,
        projector: &Projector,
        zone: Rect,
        decoupe: Rect,
        zoom: f64,
        en_evidence: ParcellesEnEvidence,
    ) -> Vec<FormesDecoupees> {
        let mut groupes: Vec<FormesDecoupees> = self
            .visibles(projector, zone, zoom)
            .iter()
            .map(|tuile| {
                // Toujours découpé à la tuile : les polygones débordent dans sa marge.
                let decoupe = tuile.emprise.intersect(decoupe);
                let placement = Placement::new(tuile.emprise_du_contenu);
                FormesDecoupees {
                    decoupe,
                    formes: formes_de_la_tuile(&tuile.contenu, &placement, decoupe, zoom),
                }
            })
            .collect();
        if zoom >= ZOOM_PARCELLES {
            groupes.push(FormesDecoupees {
                decoupe,
                formes: formes_en_evidence(projector, decoupe, zoom, en_evidence),
            });
        }
        groupes
    }

    /// Bornes de propriété et numéros des parcelles, au-dessus du filaire ; un numéro qui en chevaucherait un autre est
    /// omis.
    pub fn formes_bornes_et_numeros(
        &self,
        contexte: &Context,
        projector: &Projector,
        zone: Rect,
        zoom: f64,
    ) -> Vec<Shape> {
        if zoom < ZOOM_DETAILS {
            return Vec::new();
        }
        let (mut formes, mut numeros) = (Vec::new(), Vec::new());
        let mut occupes: Vec<Rect> = Vec::new();
        for tuile in self.visibles(projector, zone, zoom) {
            // Une remplaçante sert plusieurs tuiles : chacune ne montre que sa part.
            let montre = tuile.emprise.intersect(zone.expand(INTERLIGNE_NUMERO));
            let placement = Placement::new(tuile.emprise_du_contenu);
            for &borne in &tuile.contenu.bornes {
                let centre = placement.point(borne);
                if montre.contains(centre) {
                    formes.push(Shape::circle_filled(centre, RAYON_BORNE, Color32::WHITE));
                    // Contour à l'extérieur du disque, comme dans MapLibre
                    let trait_ = Stroke::new(1.5, CONTOUR_BORNE);
                    formes.push(Shape::circle_stroke(centre, RAYON_BORNE + 0.75, trait_));
                }
            }
            for (position, texte) in &tuile.contenu.numeros {
                let centre = placement.point(*position);
                if !montre.contains(centre) {
                    continue;
                }
                let etiquette = Etiquette::nouvelle(contexte, texte, centre);
                let cadre = etiquette.cadre().expand(1.0);
                if !occupes.iter().any(|occupe| occupe.intersects(cadre)) {
                    occupes.push(cadre);
                    numeros.extend(etiquette.formes(contexte.pixels_per_point()));
                }
            }
        }
        formes.extend(numeros);
        formes
    }
}

fn formes_de_la_tuile(
    trace: &TraceCadastre,
    placement: &Placement,
    decoupe: Rect,
    zoom: f64,
) -> Vec<Shape> {
    let limite = Stroke::new(largeur_limite(zoom), ORANGE);
    let mut formes = vec![trace.parcelles.fond(placement, TEINTE_PARCELLE)];
    if zoom >= ZOOM_DETAILS {
        let contour = Stroke::new(1.0, CONTOUR_BATIMENT);
        formes.push(trace.batiments.fond(placement, FOND_BATIMENT));
        formes.extend(trace.batiments.traits(placement, decoupe, contour));
    }
    formes.extend(trace.parcelles.traits(placement, decoupe, limite));
    formes
}

/// Parcelle de la caméra en jaune, puis parcelle visée en vert.
fn formes_en_evidence(
    projector: &Projector,
    zone: Rect,
    zoom: f64,
    en_evidence: ParcellesEnEvidence,
) -> Vec<Shape> {
    let cadrage = Cadrage::new(projector, zone, zoom);
    let mut formes = Vec::new();
    for (anneaux, [r, g, b]) in [
        (en_evidence.de_la_camera, JAUNE_CAMERA),
        (en_evidence.visee, VERT_VISEE),
    ] {
        let anneaux: Vec<Vec<[f32; 2]>> = anneaux
            .unwrap_or_default()
            .iter()
            .map(|anneau| {
                let sommets = anneau.iter().skip(1);
                sommets
                    .map(|&p| cadrage.placer(en_mercator(p)).into())
                    .collect()
            })
            .collect();
        let fond = Color32::from_rgba_unmultiplied(r, g, b, OPACITE_EVIDENCE);
        formes.push(maillage_du_polygone(&anneaux, zone, fond).into());
        let trait_ = Stroke::new(largeur_evidence(zoom), Color32::from_rgb(r, g, b));
        formes.extend(anneaux.into_iter().map(|anneau| {
            let points = anneau.into_iter().map(Pos2::from).collect();
            Shape::closed_line(points, trait_)
        }));
    }
    formes
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use services::mvt::EntiteMvt;

    use super::*;

    const CLE: CleTuile = CleTuile {
        z: 17,
        x: 67371,
        y: 45929,
    };

    /// Position d'un point donné en parts de la tuile d'essai.
    fn dans_la_tuile(x: f64, y: f64) -> LonLat {
        let n = f64::from(1u32 << CLE.z);
        let (x, y) = ((f64::from(CLE.x) + x) / n, (f64::from(CLE.y) + y) / n);
        LonLat {
            lon: (x - 0.5) * 360.0,
            lat: ((0.5 - y) * std::f64::consts::TAU)
                .sinh()
                .atan()
                .to_degrees(),
        }
    }

    fn couche(nom: &str, geometrie: GeometrieMvt, attributs: &[(&str, &str)]) -> CoucheMvt {
        let attributs: HashMap<String, String> = attributs
            .iter()
            .map(|&(nom, valeur)| (nom.to_owned(), valeur.to_owned()))
            .collect();
        CoucheMvt {
            nom: nom.to_owned(),
            entites: vec![EntiteMvt {
                geometrie,
                attributs,
            }],
        }
    }

    fn proche(a: Pos2, b: (f32, f32)) -> bool {
        a.distance(pos2(b.0, b.1)) < 0.01
    }

    #[test]
    fn une_parcelle_est_preparee_dans_les_coordonnees_de_la_tuile() {
        // Carré qui déborde à gauche de la tuile, dans sa marge
        let sommets = [
            (-0.1, 0.25),
            (0.5, 0.25),
            (0.5, 0.75),
            (-0.1, 0.75),
            (-0.1, 0.25),
        ];
        let anneau = sommets.map(|(x, y)| dans_la_tuile(x, y)).to_vec();
        let couches = [couche(
            cadastre::PARCELLES,
            GeometrieMvt::Anneaux(vec![anneau]),
            &[],
        )];
        let trace = TraceCadastre::preparer(CLE, &couches);
        assert_eq!(trace.parcelles.trapezes.len(), 1);
        let (_, contour) = &trace.parcelles.contours[0];
        assert_eq!(contour.len(), 4, "premier sommet non répété");
        assert!(proche(contour[1], (2048.0, 1024.0)), "{contour:?}");
        assert!(trace.batiments.contours.is_empty());

        let placement = Placement::new(Rect::from_min_size(pos2(100.0, 50.0), vec2(512.0, 512.0)));
        assert!(proche(placement.point(contour[1]), (356.0, 178.0)));
    }

    #[test]
    fn un_numero_dans_la_marge_est_laisse_a_la_tuile_voisine() {
        let attributs = [("section", "0C"), ("numero", "0024")];
        let numero = |x| {
            let points = GeometrieMvt::Points(vec![dans_la_tuile(x, 0.5)]);
            let couches = [couche(cadastre::POINTS_D_ETIQUETTE, points, &attributs)];
            TraceCadastre::preparer(CLE, &couches).numeros
        };
        assert_eq!(numero(0.5)[0].1, "C\n0024");
        assert!(numero(1.01).is_empty());
        assert!(numero(-0.01).is_empty());
    }

    #[test]
    fn les_zooms_sont_a_l_echelle_de_web_measures() {
        assert_eq!(zoom_des_tuiles(16.9), None);
        assert_eq!(zoom_des_tuiles(17.0), Some(16));
        assert_eq!(zoom_des_tuiles(18.4), Some(17));
        assert_eq!(zoom_des_tuiles(24.0), Some(19));
        for (zoom, attendue) in [(16.0, 0.6), (19.0, 1.6), (20.5, 2.05), (26.0, 2.5)] {
            assert!((largeur_limite(zoom) - attendue).abs() < 1e-5, "{zoom}");
        }
    }
}
