// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cadastre sur la carte : parcelles teintées (le domaine public n'en a pas), bâtiments, bornes de propriété, section et
//! numéro ; en dézoomant, seulement les contours et les noms des sections. Dessin et couleurs de `web-measures`
//! (`src/carte-styles.js`).

use std::sync::Arc;

use coeur::sig::remplissage::trapezes;
use eframe::egui::epaint::text::FontsView;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    Align, Color32, Context, FontFamily, FontId, Galley, Pos2, Rect, Shape, Stroke, Vec2, pos2,
    vec2,
};
use geo::geodesie::LonLat;
use interface::masque::FiltreTerritoire;
use interface::tuiles::emprise_tuile;
use services::ClientWeb;
use services::cadastre::{self, Section, section_courte};
use services::mvt::{CoucheMvt, GeometrieMvt};
use walkers::{Projector, TileId};

use crate::carte::couches_fixes::{FormesDecoupees, contour_ferme};
use crate::carte::remplissage::{maillage_des_trapezes_dans, maillage_du_polygone};
use crate::carte::tuiles_vectorielles::{
    Cadrage, CleTuile, ReserveTuiles, TuilePrete, en_mercator,
};

/// Les zooms de `web-measures` comptent des tuiles de 512 points, ceux de la carte des tuiles de 256 : à la même échelle,
/// un de plus ici.
const ECART_ZOOM_WEB: f64 = 1.0;
/// Zoom des parcelles, puis des bâtiments, des bornes et des numéros (16 et 17 dans `web-measures`).
const ZOOM_PARCELLES: f64 = 16.0 + ECART_ZOOM_WEB;
const ZOOM_DETAILS: f64 = 17.0 + ECART_ZOOM_WEB;
/// Zoom des sections, à la place des parcelles : une section fait 600 à 800 m de côté, soit 45 à 60 points d'écran au
/// zoom 13, au plus juste pour y lire son nom.
const ZOOM_SECTIONS: f64 = 13.0;
/// Zoom des mailles de lecture des sections.
const ZOOM_MAILLES_SECTIONS: u8 = 12;

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x80, 0x00);
const TEINTE_PARCELLE: Color32 = Color32::from_rgba_unmultiplied_const(0xff, 0x80, 0x00, 31);
const FOND_BATIMENT: Color32 = Color32::from_rgba_unmultiplied_const(0xc1, 0x7d, 0x73, 115);
const CONTOUR_BATIMENT: Color32 = Color32::from_rgba_unmultiplied_const(0xb5, 0x80, 0xff, 115);
const CONTOUR_BORNE: Color32 = Color32::from_rgb(0xff, 0x4f, 0xd8);
const VIOLET_NUMERO: Color32 = Color32::from_rgb(0x6a, 0x00, 0xff);
/// Parcelle où se tient la caméra.
const JAUNE_CAMERA: [u8; 3] = [0xf2, 0xc2, 0x00];
/// Parcelle visée ; aussi le cône de vue et la ligne de cap, qui mènent à elle.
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
    fn ajouter(&mut self, anneaux: Vec<Vec<[f32; 2]>>) {
        // Rien au-dessus ni au-dessous de la tuile : sa marge est dessinée par ses voisines.
        self.trapezes.extend(trapezes(&anneaux, 0.0, COTE_LOCAL));
        self.ajouter_contours(anneaux);
    }

    fn ajouter_contours(&mut self, mut anneaux: Vec<Vec<[f32; 2]>>) {
        for anneau in &mut anneaux {
            if anneau.len() > 1 && anneau.first() == anneau.last() {
                anneau.pop();
            }
            let sommets: Vec<Pos2> = anneau.iter().copied().map(Pos2::from).collect();
            self.contours.push((Rect::from_points(&sommets), sommets));
        }
    }

    fn fond(&self, placement: &Placement, decoupe: Rect, couleur: Color32) -> Shape {
        maillage_des_trapezes_dans(
            &self.trapezes,
            placement.vers_local(decoupe),
            couleur,
            |p| placement.point(p.into()),
        )
        .into()
    }

    fn traits<'a>(
        &'a self,
        placement: &'a Placement,
        zone: Rect,
        trait_: Stroke,
    ) -> impl Iterator<Item = Shape> + 'a {
        let zone_locale = placement.vers_local(zone.expand(trait_.width));
        let seuil_x = 1.0 / placement.echelle.x;
        let seuil_y = 1.0 / placement.echelle.y;
        self.contours
            .iter()
            .filter(move |(emprise, _)| {
                emprise.intersects(zone_locale)
                    && (emprise.width() >= seuil_x || emprise.height() >= seuil_y)
            })
            .map(move |(_, sommets)| {
                let points = sommets
                    .iter()
                    .chain(sommets.first())
                    .map(|&p| placement.point(p))
                    .collect();
                Shape::line(points, trait_)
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

    fn vers_local(&self, rect: Rect) -> Rect {
        let min = ((rect.min - self.origine) / self.echelle).to_pos2();
        let max = ((rect.max - self.origine) / self.echelle).to_pos2();
        Rect::from_min_max(min, max)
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
        let local = |p: LonLat| en_local(cle, p);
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
                    let mut points = points.filter(|&p| dans_la_tuile(p));
                    match nom {
                        cadastre::BORNES => trace.bornes.extend(points),
                        cadastre::POINTS_D_ETIQUETTE => {
                            if let Some(p) = points.next() {
                                let attribut = |nom: &str| {
                                    entite.attributs.get(nom).map_or("", String::as_str)
                                };
                                let texte = texte_du_numero(
                                    section_courte(attribut("section")),
                                    attribut("numero"),
                                );
                                trace.numeros.push((p, texte));
                            }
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

/// Coordonnées d'une position dans la tuile `cle`.
fn en_local(cle: CleTuile, p: LonLat) -> [f32; 2] {
    let n = f64::from(1u32 << cle.z);
    let m = en_mercator(p);
    [
        ((m.x * n - f64::from(cle.x)) * f64::from(COTE_LOCAL)) as f32,
        ((m.y * n - f64::from(cle.y)) * f64::from(COTE_LOCAL)) as f32,
    ]
}

/// Un point de la marge appartient à la tuile voisine : il serait dessiné deux fois.
fn dans_la_tuile(p: Pos2) -> bool {
    (0.0..COTE_LOCAL).contains(&p.x) && (0.0..COTE_LOCAL).contains(&p.y)
}

/// Nom d'une section, à sa place dans la tuile.
struct NomDeSection {
    position: Pos2,
    nom: String,
    /// Largeur de la section, dans les unités de la tuile.
    largeur: f32,
}

/// Sections d'une maille préparées pour le dessin, en coordonnées de la tuile.
#[derive(Default)]
struct TraceSections {
    contours: Polygones,
    noms: Vec<NomDeSection>,
}

impl TraceSections {
    fn preparer(cle: CleTuile, sections: &[Section]) -> Self {
        let mut trace = Self::default();
        for section in sections {
            let anneaux: Vec<Vec<[f32; 2]>> = section
                .anneaux
                .iter()
                .map(|anneau| anneau.iter().map(|&p| en_local(cle, p)).collect())
                .collect();
            // Placé sur la géométrie entière : une seule maille le contient.
            if let Some((position, largeur)) = place_du_nom(&anneaux)
                && dans_la_tuile(position)
            {
                trace.noms.push(NomDeSection {
                    position,
                    nom: section.nom.clone(),
                    largeur,
                });
            }
            trace.contours.ajouter_contours(anneaux);
        }
        trace
    }
}

/// Point sûrement dans le polygone (milieu de sa plus longue corde à mi-hauteur de son plus grand anneau), et largeur
/// de cet anneau.
fn place_du_nom(anneaux: &[Vec<[f32; 2]>]) -> Option<(Pos2, f32)> {
    let emprise = anneaux
        .iter()
        .map(|anneau| {
            anneau.iter().fold(Rect::NOTHING, |mut emprise, &p| {
                emprise.extend_with(p.into());
                emprise
            })
        })
        .max_by(|a, b| a.area().total_cmp(&b.area()))?;
    let milieu = emprise.center().y;
    // Une bande d'une unité de la tuile tient lieu de corde.
    let largeur = |t: &[[f32; 2]; 4]| t[1][0] - t[0][0] + t[2][0] - t[3][0];
    let corde = trapezes(anneaux, milieu - 0.5, milieu + 0.5)
        .into_iter()
        .max_by(|a, b| largeur(a).total_cmp(&largeur(b)))?;
    let somme = corde
        .iter()
        .fold(Vec2::ZERO, |somme, &p| somme + Pos2::from(p).to_vec2());
    Some(((somme / 4.0).to_pos2(), emprise.width()))
}

/// Texte de l'étiquette d'une parcelle : la section au-dessus du numéro.
pub fn texte_du_numero(section: &str, numero: &str) -> String {
    format!("{section}\n{numero}")
}

/// Épaisseur (points) du liseré des étiquettes : un pixel physique, deux sur un écran dense.
fn epaisseur_du_lisere(pixels_par_point: f32) -> f32 {
    let pixels = if pixels_par_point >= 2.0 { 2.0 } else { 1.0 };
    pixels / pixels_par_point
}

/// Étiquette d'une parcelle ou d'une section centrée en `centre` : violet des numéros du Parcellaire Express, liseré blanc.
pub struct Etiquette {
    texte: Arc<Galley>,
    centre: Pos2,
}

impl Etiquette {
    pub fn nouvelle(contexte: &Context, texte: &str, centre: Pos2) -> Self {
        contexte.fonts_mut(|polices| Self::avec_polices(polices, texte, centre))
    }

    fn avec_polices(polices: &mut FontsView<'_>, texte: &str, centre: Pos2) -> Self {
        let mut mise_en_page = LayoutJob::single_section(
            texte.to_owned(),
            TextFormat {
                font_id: FontId::new(TAILLE_NUMERO, FontFamily::Proportional),
                color: VIOLET_NUMERO,
                line_height: Some(INTERLIGNE_NUMERO),
                ..TextFormat::default()
            },
        );
        mise_en_page.halign = Align::Center;
        Self {
            texte: polices.layout_job(mise_en_page),
            centre,
        }
    }

    pub fn cadre(&self) -> Rect {
        let lisere = epaisseur_du_lisere(self.texte.pixels_per_point);
        Rect::from_center_size(self.centre, self.texte.size() + Vec2::splat(2.0 * lisere))
    }

    pub fn formes(&self, pixels_par_point: f32) -> Vec<Shape> {
        // En pixels entiers : sinon egui arrondirait chaque copie de son côté. Les lignes centrées le sont déjà par
        // rapport à leur abscisse.
        let pixels = |points: f32| (points * pixels_par_point).round() / pixels_par_point;
        // Le texte est centré sur son abscisse.
        let haut = self.centre - vec2(0.0, self.texte.size().y / 2.0);
        let haut = pos2(pixels(haut.x), pixels(haut.y));
        let d = epaisseur_du_lisere(pixels_par_point);
        let mut formes: Vec<Shape> = [(-d, -d), (d, -d), (-d, d), (d, d)]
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

fn largeur_section(zoom: f64) -> f32 {
    1.5 + ((zoom - ZOOM_SECTIONS) / 3.0).clamp(0.0, 1.0) as f32
}

/// Zoom des mailles de sections à charger ; `None` quand les sections ne sont pas affichées.
fn zoom_des_sections(zoom: f64) -> Option<u8> {
    (ZOOM_SECTIONS..ZOOM_PARCELLES)
        .contains(&zoom)
        .then_some(ZOOM_MAILLES_SECTIONS)
}

/// Zoom des tuiles à charger pour le zoom de la carte ; `None` si les parcelles ne sont pas encore visibles.
fn zoom_des_tuiles(zoom: f64) -> Option<u8> {
    (zoom >= ZOOM_PARCELLES)
        .then(|| ((zoom - ECART_ZOOM_WEB).floor() as u8).min(cadastre::ZOOM_TUILES_MAX))
}

pub struct CadastreCarte {
    tuiles: ReserveTuiles<TraceCadastre>,
    sections: ReserveTuiles<TraceSections>,
}

impl CadastreCarte {
    pub fn new(client: Arc<ClientWeb>, contexte: Context) -> Self {
        let client_sections = Arc::clone(&client);
        let charger_sections = move |cle: CleTuile| {
            let emprise = emprise_tuile(TileId {
                zoom: cle.z,
                x: cle.x,
                y: cle.y,
            });
            let sections = cadastre::sections(&client_sections, emprise)?;
            Ok(TraceSections::preparer(cle, &sections))
        };
        let charger = move |cle: CleTuile| {
            let couches = cadastre::tuile(&client, cle.z, cle.x, cle.y)?;
            Ok(TraceCadastre::preparer(cle, &couches))
        };
        Self {
            tuiles: ReserveTuiles::new(contexte.clone(), charger),
            sections: ReserveTuiles::avec_fils(contexte, 2, charger_sections),
        }
    }

    /// Vrai tant que des tuiles sont attendues.
    pub fn en_cours(&self) -> bool {
        self.tuiles.en_cours() || self.sections.en_cours()
    }

    /// Vrai si la dernière tuile demandée de ce qu'on affiche à ce zoom n'a pas été fournie.
    pub fn en_panne(&self, zoom: f64) -> bool {
        (zoom_des_tuiles(zoom).is_some() && self.tuiles.en_panne())
            || (zoom_des_sections(zoom).is_some() && self.sections.en_panne())
    }

    /// Vide la mémoire (après le vidage du cache).
    pub fn reinitialiser(&self) {
        self.tuiles.reinitialiser();
        self.sections.reinitialiser();
    }

    /// Ne demande plus que les tuiles qui touchent le territoire.
    pub fn limiter_a(&self, territoire: Arc<FiltreTerritoire>) {
        self.tuiles.limiter_a(Arc::clone(&territoire));
        self.sections.limiter_a(territoire);
    }

    /// Change quand une tuile arrive ou échoue.
    pub fn version(&self) -> u64 {
        // Les deux ne font qu'augmenter : leur somme change avec l'une comme avec l'autre.
        self.tuiles.version() + self.sections.version()
    }

    /// Demande les tuiles visibles qui manquent : à appeler à chaque image.
    pub fn demander_visibles(&self, projector: &Projector, zone: Rect, zoom: f64) {
        self.tuiles
            .demander_visibles(projector, zone, zoom_des_tuiles(zoom));
        self.sections
            .demander_visibles(projector, zone, zoom_des_sections(zoom));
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

    fn sections_visibles(
        &self,
        projector: &Projector,
        zone: Rect,
        zoom: f64,
    ) -> Vec<TuilePrete<TraceSections>> {
        let cadrage = Cadrage::new(projector, zone, zoom);
        zoom_des_sections(zoom)
            .map(|z| self.sections.visibles(projector, &cadrage, zone, z))
            .unwrap_or_default()
    }

    /// Récupère une seule fois les tuiles de parcelles et de sections visibles pour ce cadrage.
    pub fn tuiles_visibles(
        &self,
        projector: &Projector,
        zone: Rect,
        zoom: f64,
    ) -> TuilesCadastreVisibles {
        TuilesCadastreVisibles {
            tuiles: self.visibles(projector, zone, zoom),
            sections: self.sections_visibles(projector, zone, zoom),
        }
    }
}

/// Tuiles cadastrales (parcelles et sections) visibles pour un cadrage donné, réutilisées entre le dessin des
/// parcelles et celui des bornes et numéros.
pub struct TuilesCadastreVisibles {
    tuiles: Vec<TuilePrete<TraceCadastre>>,
    sections: Vec<TuilePrete<TraceSections>>,
}

impl TuilesCadastreVisibles {
    /// Parcelles et bâtiments, puis parcelles mises en évidence, ou contours des sections : sous les voies et le
    /// filaire.
    pub fn formes_parcelles(
        &self,
        projector: &Projector,
        decoupe: Rect,
        zoom: f64,
        en_evidence: ParcellesEnEvidence,
    ) -> Vec<FormesDecoupees> {
        let mut groupes: Vec<FormesDecoupees> = self
            .tuiles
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
        let trait_ = Stroke::new(largeur_section(zoom), ORANGE);
        for tuile in &self.sections {
            // Une section à cheval sur deux mailles est rendue par les deux.
            let decoupe = tuile.emprise.intersect(decoupe);
            let placement = Placement::new(tuile.emprise_du_contenu);
            let traits = tuile.contenu.contours.traits(&placement, decoupe, trait_);
            groupes.push(FormesDecoupees {
                decoupe,
                formes: traits.collect(),
            });
        }
        if zoom >= ZOOM_PARCELLES {
            groupes.push(FormesDecoupees {
                decoupe,
                formes: formes_en_evidence(projector, decoupe, zoom, en_evidence),
            });
        }
        groupes
    }

    /// Bornes de propriété et numéros des parcelles, ou noms des sections, au-dessus du filaire ; une étiquette qui en
    /// chevaucherait une autre est omise, comme un nom plus large que sa section.
    pub fn formes_bornes_et_numeros(
        &self,
        contexte: &Context,
        zone: Rect,
        zoom: f64,
    ) -> Vec<Shape> {
        if zoom_des_sections(zoom).is_some() {
            return self.formes_noms_des_sections(contexte, zone);
        }
        if zoom < ZOOM_DETAILS {
            return Vec::new();
        }
        let (mut formes, mut numeros) = (Vec::new(), Vec::new());
        let mut occupes: Vec<Rect> = Vec::new();
        let ppp = contexte.pixels_per_point();
        contexte.fonts_mut(|polices| {
            for tuile in &self.tuiles {
                // Une remplaçante sert plusieurs tuiles : chacune ne montre que sa part.
                let montre = tuile.emprise.intersect(zone.expand(INTERLIGNE_NUMERO));
                let placement = Placement::new(tuile.emprise_du_contenu);
                for &borne in &tuile.contenu.bornes {
                    let centre = placement.point(borne);
                    if montre.contains(centre) {
                        // Deux disques pleins : même contour extérieur sans l'anneau d'un trait circulaire.
                        formes.push(Shape::circle_filled(
                            centre,
                            RAYON_BORNE + 1.5,
                            CONTOUR_BORNE,
                        ));
                        formes.push(Shape::circle_filled(centre, RAYON_BORNE, Color32::WHITE));
                    }
                }
                for (position, texte) in &tuile.contenu.numeros {
                    let centre = placement.point(*position);
                    if !montre.contains(centre)
                        || occupes.iter().any(|occupe| occupe.contains(centre))
                    {
                        continue;
                    }
                    let etiquette = Etiquette::avec_polices(polices, texte, centre);
                    if reserver(&mut occupes, etiquette.cadre()) {
                        numeros.extend(etiquette.formes(ppp));
                    }
                }
            }
        });
        formes.extend(numeros);
        formes
    }

    fn formes_noms_des_sections(&self, contexte: &Context, zone: Rect) -> Vec<Shape> {
        let mut formes = Vec::new();
        let mut occupes: Vec<Rect> = Vec::new();
        let ppp = contexte.pixels_per_point();
        contexte.fonts_mut(|polices| {
            for tuile in &self.sections {
                let placement = Placement::new(tuile.emprise_du_contenu);
                for nom in &tuile.contenu.noms {
                    let centre = placement.point(nom.position);
                    if !zone.expand(INTERLIGNE_NUMERO).contains(centre)
                        || occupes.iter().any(|occupe| occupe.contains(centre))
                    {
                        continue;
                    }
                    let etiquette = Etiquette::avec_polices(polices, &nom.nom, centre);
                    let cadre = etiquette.cadre();
                    if cadre.width() <= nom.largeur * placement.echelle.x
                        && reserver(&mut occupes, cadre)
                    {
                        formes.extend(etiquette.formes(ppp));
                    }
                }
            }
        });
        formes
    }
}

/// Retient la place d'une étiquette si aucune autre ne l'occupe.
fn reserver(occupes: &mut Vec<Rect>, cadre: Rect) -> bool {
    let cadre = cadre.expand(1.0);
    let libre = !occupes.iter().any(|occupe| occupe.intersects(cadre));
    if libre {
        occupes.push(cadre);
    }
    libre
}

fn formes_de_la_tuile(
    trace: &TraceCadastre,
    placement: &Placement,
    decoupe: Rect,
    zoom: f64,
) -> Vec<Shape> {
    let limite = Stroke::new(largeur_limite(zoom), ORANGE);
    let mut formes = vec![trace.parcelles.fond(placement, decoupe, TEINTE_PARCELLE)];
    if zoom >= ZOOM_DETAILS {
        let contour = Stroke::new(1.0, CONTOUR_BATIMENT);
        formes.push(trace.batiments.fond(placement, decoupe, FOND_BATIMENT));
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
            contour_ferme(points, trait_)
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

    fn section(sommets: &[(f64, f64)]) -> Section {
        Section {
            nom: "AB".to_owned(),
            anneaux: vec![sommets.iter().map(|&(x, y)| dans_la_tuile(x, y)).collect()],
        }
    }

    #[test]
    fn le_nom_d_une_section_en_u_est_place_dedans() {
        // Le centre de l'emprise est dans le creux du U.
        let u = section(&[
            (0.1, 0.1),
            (0.3, 0.1),
            (0.3, 0.7),
            (0.6, 0.7),
            (0.6, 0.1),
            (0.9, 0.1),
            (0.9, 0.9),
            (0.1, 0.9),
        ]);
        let trace = TraceSections::preparer(CLE, &[u]);
        // La plus longue des deux branches à mi-hauteur est celle de droite.
        let position = trace.noms[0].position;
        assert!(
            (position - pos2(3072.0, 2048.0)).length() < 2.0,
            "{position}"
        );
        assert!((trace.noms[0].largeur - 0.8 * COTE_LOCAL).abs() < 0.1);
        assert_eq!(trace.contours.contours.len(), 1);
        assert!(trace.contours.trapezes.is_empty());
    }

    #[test]
    fn le_nom_d_une_section_n_est_qu_a_la_maille_qui_le_contient() {
        // À cheval sur la tuile d'essai et sa voisine de droite, son milieu chez la voisine.
        let carre = section(&[(0.8, 0.2), (1.6, 0.2), (1.6, 0.8), (0.8, 0.8)]);
        let voisine = CleTuile {
            x: CLE.x + 1,
            ..CLE
        };
        let sections = [carre];
        assert!(TraceSections::preparer(CLE, &sections).noms.is_empty());
        assert_eq!(TraceSections::preparer(voisine, &sections).noms.len(), 1);
        assert_eq!(
            TraceSections::preparer(CLE, &sections)
                .contours
                .contours
                .len(),
            1
        );
    }

    #[test]
    fn le_lisere_des_etiquettes_fait_un_ou_deux_pixels() {
        for (densite, pixels) in [(1.0, 1.0), (1.5, 1.0), (2.0, 2.0), (3.0, 2.0)] {
            assert!((epaisseur_du_lisere(densite) * densite - pixels).abs() < 1e-5);
        }
    }

    #[test]
    fn les_sections_remplacent_les_parcelles_en_dezoomant() {
        for (zoom, sections, parcelles) in [
            (12.99, None, None),
            (13.0, Some(12), None),
            (16.99, Some(12), None),
            (17.0, None, Some(16)),
        ] {
            assert_eq!(zoom_des_sections(zoom), sections, "{zoom}");
            assert_eq!(zoom_des_tuiles(zoom), parcelles, "{zoom}");
        }
    }

    #[test]
    fn rien_n_est_demande_ni_dessine_sous_le_zoom_des_sections() {
        let application = services::Application {
            dossier_cache: "visura-essais",
            agent: "visura-essais",
        };
        let contexte = Context::default();
        let cadastre = CadastreCarte::new(
            Arc::new(ClientWeb::new(application, None)),
            contexte.clone(),
        );
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut memoire = walkers::MapMemory::default();
        memoire.set_zoom(12.99).expect("zoom valide");
        let projector = Projector::new(
            zone,
            &walkers::MercatorProjection,
            &memoire,
            walkers::lon_lat(5.04, 47.32),
        );
        cadastre.demander_visibles(&projector, zone, 12.99);
        let parcelles = ParcellesEnEvidence::default();
        let tuiles = cadastre.tuiles_visibles(&projector, zone, 12.99);
        let formes = tuiles.formes_parcelles(&projector, zone, 12.99, parcelles);
        assert!(formes.is_empty());
        let etiquettes = tuiles.formes_bornes_et_numeros(&contexte, zone, 12.99);
        assert!(etiquettes.is_empty());
        assert!(!cadastre.en_cours());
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

    #[test]
    fn polygones_ignorent_les_parcelles_hors_decoupe() {
        let mut polygones = Polygones::default();
        let carre = vec![
            [100.0, 100.0],
            [500.0, 100.0],
            [500.0, 500.0],
            [100.0, 500.0],
            [100.0, 100.0],
        ];
        polygones.ajouter(vec![carre]);
        let placement = Placement::new(Rect::from_min_size(Pos2::ZERO, vec2(512.0, 512.0)));
        let trait_ = Stroke::new(1.0, ORANGE);

        let dehors = Rect::from_min_size(pos2(300.0, 300.0), vec2(100.0, 100.0));
        assert!(matches!(
            polygones.fond(&placement, dehors, TEINTE_PARCELLE),
            Shape::Mesh(m) if m.vertices.is_empty()
        ));
        assert_eq!(polygones.traits(&placement, dehors, trait_).count(), 0);

        let dedans = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0));
        assert!(matches!(
            polygones.fond(&placement, dedans, TEINTE_PARCELLE),
            Shape::Mesh(m) if !m.vertices.is_empty()
        ));
        assert_eq!(polygones.traits(&placement, dedans, trait_).count(), 1);
    }

    #[test]
    fn etiquette_dessine_quatre_liseres_et_le_texte() {
        let contexte = Context::default();
        let etiquette = Etiquette::nouvelle(&contexte, "AB\n0042", pos2(100.0, 100.0));
        assert_eq!(etiquette.formes(contexte.pixels_per_point()).len(), 5);
    }
}
