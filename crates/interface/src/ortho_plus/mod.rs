// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couches vectorielles du fond « Orthophoto + », posées sur l'orthophoto, au style de `web-measures` : voies sans numéro
//! (BD TOPO), routes numérotées (Plan IGN), limites des communes en tirets, numéros de route en cartouche, noms détourés de
//! noir, noms des voies sans numéro le long de leur courbe (BD TOPO) et points de repère (PR).
//!
//! Les voies et les communes sont rendues en formes, que l'appelant peut garder tant que la vue et [`CouchesOrthoPlus::version`]
//! ne changent pas. Les textes se dessinent à chaque image (la texture des polices peut changer à tout moment).

mod chargement;
mod emprise;
mod noms_voies;

use std::sync::Arc;

use eframe::egui::{
    Align2, Color32, Context, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Vec2,
};
use eframe::emath::{GuiRounding, Rot2};
use geo::geodesie::{EmpriseWgs84, LonLat};
use services::ClientWeb;
use services::admin::{InfoCommune, normaliser_nom_commune};
use services::requeteur::normaliser_route;
use walkers::{Projector, TileId, lon_lat};

use crate::masque::FiltreTerritoire;
use crate::theme::{COULEUR_ACCENT, famille_cartouche, famille_grasse, famille_italique};
use crate::tuiles::emprise_tuile;
use chargement::{Chargeur, Demande, Localite, RangLocalite, emprise_maille, maille};
pub use emprise::EmpriseLibre;
use noms_voies::{ECART_MEME_NOM, LigneEcran, Rue, TexteSurLigne, places_possibles};

/// Zooms de la carte où chaque couche apparaît.
const ZOOM_NOMS: f64 = 6.0;
const ZOOM_ROUTES_PRINCIPALES: f64 = 7.0;
const ZOOM_ROUTES_SECONDAIRES: f64 = 10.0;
const ZOOM_COMMUNES: f64 = 11.0;
const ZOOM_REPERES: f64 = 13.0;
const ZOOM_VOIES: f64 = 15.0;
const ZOOM_NOMS_VOIES: f64 = 17.0;
/// Zooms de données les plus forts ; au-delà, la même tuile est agrandie.
const DONNEES_ROUTES_MAX: u8 = 13;
const DONNEES_VOIES: u8 = 15;

const PAS_DECIMATION: f32 = 1.5;
const TAILLE_GRANDE_VILLE_MAX: f32 = 17.0;
const TAILLE_GRANDE_VILLE: f32 = 15.5;
const TAILLE_CHEF_LIEU: f32 = 15.0;
const TAILLE_LOCALITE: f32 = 14.0;
const TAILLE_LIEU_DIT: f32 = 13.0;
const TAILLE_RUE: f32 = 12.0;
const TAILLE_REPERE: f32 = 10.0;
/// Texte d'un cartouche : à cette taille, les majuscules d'Inter (0,7275 fois la taille) font 10 pixels juste sur un écran
/// à l'échelle 1 ; leurs bords haut et bas sont nets.
const TAILLE_NUMERO: f32 = 13.75;
/// Marges et arrondi d'un cartouche : ceux du site (`cartoucheImage`, `src/carte-styles.js`).
const MARGE_CARTOUCHE: Vec2 = Vec2::new(4.0, 1.0);
const ARRONDI_CARTOUCHE: f32 = 3.0;
/// Distance minimale entre deux cartouches de numéro.
const ECART_CARTOUCHES: f32 = 30.0;
/// Distance minimale entre deux cartouches de la même route : celle du site (`symbol-spacing`, `src/carte-styles.js`).
const ECART_MEME_ROUTE: f32 = 400.0;
/// Tirets des limites de communes : trait, puis vide.
const TIRET: f64 = 4.0;
const VIDE: f64 = 2.5;

/// Vue de la carte à dessiner.
#[derive(Clone, Copy)]
pub struct VueOrthoPlus<'a> {
    pub projector: &'a Projector<'a>,
    pub zone: Rect,
    pub zoom: f64,
    /// Ce que l'application dessine par-dessus et qu'il faut laisser libre.
    pub emprise: &'a EmpriseLibre,
}

impl VueOrthoPlus<'_> {
    fn projeter(&self, p: LonLat) -> Pos2 {
        self.projector.project(lon_lat(p.lon, p.lat)).to_pos2()
    }

    fn emprise_wgs84(&self) -> EmpriseWgs84 {
        let a = self.projector.unproject(self.zone.left_top().to_vec2());
        let b = self.projector.unproject(self.zone.right_bottom().to_vec2());
        EmpriseWgs84 {
            lon_min: a.x().min(b.x()),
            lat_min: a.y().min(b.y()),
            lon_max: a.x().max(b.x()),
            lat_max: a.y().max(b.y()),
        }
    }

    /// Ligne à l'écran, sans les sommets trop serrés ; `None` si elle est hors de la zone.
    fn ligne(&self, sommets: &[LonLat]) -> Option<Vec<Pos2>> {
        let points: Vec<Pos2> = sommets.iter().map(|&p| self.projeter(p)).collect();
        let boite = Rect::from_points(&points);
        (points.len() >= 2 && boite.intersects(self.zone.expand(20.0))).then(|| decimer(&points))
    }
}

/// Points espacés d'au moins [`PAS_DECIMATION`] ; le premier et le dernier sont gardés.
fn decimer(points: &[Pos2]) -> Vec<Pos2> {
    let mut gardes: Vec<Pos2> = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        let assez_loin = gardes
            .last()
            .is_none_or(|dernier| dernier.distance(p) >= PAS_DECIMATION);
        if assez_loin || i == points.len() - 1 {
            gardes.push(p);
        }
    }
    gardes
}

/// Tuiles de zoom `zoom` qui touchent à la fois `vue` et le territoire.
fn tuiles_visibles(vue: EmpriseWgs84, zoom: u8, filtre: &FiltreTerritoire) -> Vec<TileId> {
    let n = f64::from(1u32 << zoom);
    let borner = |indice: f64| indice.floor().clamp(0.0, n - 1.0) as u32;
    let colonne = |lon: f64| borner((lon + 180.0) / 360.0 * n);
    let ligne = |lat: f64| {
        let mercator = lat.clamp(-85.05, 85.05).to_radians().tan().asinh();
        borner((1.0 - mercator / std::f64::consts::PI) / 2.0 * n)
    };
    let lignes = ligne(vue.lat_max)..=ligne(vue.lat_min);
    (colonne(vue.lon_min)..=colonne(vue.lon_max))
        .flat_map(|x| lignes.clone().map(move |y| TileId { x, y, zoom }))
        .filter(|&tuile| filtre.intersecte_boite(emprise_tuile(tuile)))
        .collect()
}

/// Ce qu'il faut pour chaque couche de la vue ; vide pour une couche qui n'apparaît pas à ce zoom.
#[derive(Default)]
struct DemandesDeLaVue {
    voies: Vec<Demande>,
    routes: Vec<Demande>,
    noms: Vec<Demande>,
    communes: Vec<Demande>,
    hierarchie: Option<Demande>,
    reperes: Vec<Demande>,
}

impl DemandesDeLaVue {
    fn new(vue: EmpriseWgs84, zoom: f64, filtre: &FiltreTerritoire) -> Self {
        let plan_ign = |z: u8| -> Vec<Demande> {
            let tuiles = tuiles_visibles(vue, z, filtre);
            tuiles.into_iter().map(Demande::PlanIgn).collect()
        };
        let zoom_entier = zoom.floor().max(0.0) as u8;
        let mut demandes = Self::default();
        if zoom >= ZOOM_NOMS {
            demandes.noms = plan_ign(if zoom < ZOOM_VOIES {
                zoom_entier.min(DONNEES_ROUTES_MAX)
            } else {
                DONNEES_VOIES
            });
            demandes.hierarchie = Some(Demande::HierarchieCommunes);
        }
        if zoom >= ZOOM_ROUTES_PRINCIPALES {
            demandes.routes = plan_ign(zoom_entier.min(DONNEES_ROUTES_MAX));
        }
        if zoom >= ZOOM_COMMUNES {
            demandes.communes = vec![Demande::Communes];
        }
        if zoom >= ZOOM_REPERES {
            let coin = |lon, lat| maille(LonLat { lon, lat });
            let (lat0, lon0) = coin(vue.lon_min, vue.lat_min);
            let (lat1, lon1) = coin(vue.lon_max, vue.lat_max);
            demandes.reperes = (lat0..=lat1)
                .flat_map(|lat| (lon0..=lon1).map(move |lon| (lat, lon)))
                .filter(|&(lat, lon)| filtre.intersecte_boite(emprise_maille(lat, lon)))
                .map(|(lat, lon)| Demande::Reperes(lat, lon))
                .collect();
        }
        if zoom >= ZOOM_VOIES {
            let tuiles = tuiles_visibles(vue, DONNEES_VOIES, filtre);
            demandes.voies = tuiles.into_iter().map(Demande::BdTopo).collect();
        }
        demandes
    }

    /// Toutes les demandes, sans doublon, les plus utiles à la fin : le chargeur les sert en premier.
    fn toutes(mut self) -> Vec<Demande> {
        // Avant le zoom des voies, noms et routes viennent des mêmes tuiles.
        self.noms.retain(|demande| !self.routes.contains(demande));
        let mut toutes = self.reperes;
        for liste in [self.communes, self.noms, self.routes, self.voies] {
            toutes.extend(liste);
        }
        if let Some(hierarchie) = self.hierarchie {
            toutes.push(hierarchie);
        }
        toutes
    }
}

/// Couches vectorielles d'« Orthophoto + ».
pub struct CouchesOrthoPlus {
    chargeur: Chargeur,
}

impl CouchesOrthoPlus {
    /// `filtre` : territoire hors duquel rien n'est demandé ni dessiné.
    pub fn new(
        client: Arc<ClientWeb>,
        contexte: Context,
        filtre: Arc<FiltreTerritoire>,
        code_departement: &'static str,
    ) -> Self {
        Self {
            chargeur: Chargeur::new(client, contexte, filtre, code_departement),
        }
    }

    pub fn en_cours(&self) -> bool {
        self.chargeur.en_cours()
    }

    /// Change quand [`CouchesOrthoPlus::formes_voies_et_communes`] a de nouvelles données.
    pub fn version(&self) -> u64 {
        self.chargeur.version()
    }

    fn demandes(&self, vue: &VueOrthoPlus) -> DemandesDeLaVue {
        DemandesDeLaVue::new(vue.emprise_wgs84(), vue.zoom, self.chargeur.filtre())
    }

    /// Demande ce que montre la vue : à appeler à chaque image, même si les formes sont gardées.
    pub fn demander_visibles(&self, vue: &VueOrthoPlus) {
        self.chargeur.demander(self.demandes(vue).toutes());
    }

    /// Demande uniquement les routes numérotées de la vue (pour surligner la route active sur tout fond).
    pub fn demander_routes(&self, vue: &VueOrthoPlus) {
        self.chargeur.demander(self.demandes(vue).routes);
    }

    /// Surligne la route sélectionnée dans le style de Trajecta : halo translucide 9 px puis cœur 3,5 px.
    pub fn formes_route_surlignee(&self, vue: &VueOrthoPlus, route_active: &str) -> Vec<Shape> {
        self.formes_route_surlignee_alpha(vue, route_active, 90, 255)
    }

    /// Variante semi-transparente (effet surligneur) pour les fonds où les noms sont dans les tuiles raster (Plan IGN).
    pub fn formes_route_surlignee_translucide(
        &self,
        vue: &VueOrthoPlus,
        route_active: &str,
    ) -> Vec<Shape> {
        self.formes_route_surlignee_alpha(vue, route_active, 55, 125)
    }

    fn formes_route_surlignee_alpha(
        &self,
        vue: &VueOrthoPlus,
        route_active: &str,
        alpha_halo: u8,
        alpha_coeur: u8,
    ) -> Vec<Shape> {
        let cible = normaliser_route(route_active);
        if cible.is_empty() {
            return Vec::new();
        }
        let demandes = self.demandes(vue);
        let stroke_halo = Stroke::new(
            9.0,
            Color32::from_rgba_unmultiplied(
                COULEUR_ACCENT.r(),
                COULEUR_ACCENT.g(),
                COULEUR_ACCENT.b(),
                alpha_halo,
            ),
        );
        let stroke_coeur = Stroke::new(
            3.5,
            Color32::from_rgba_unmultiplied(
                COULEUR_ACCENT.r(),
                COULEUR_ACCENT.g(),
                COULEUR_ACCENT.b(),
                alpha_coeur,
            ),
        );
        let mut halos = Vec::new();
        let mut coeurs = Vec::new();
        for donnees in self.chargeur.pretes(&demandes.routes) {
            for route in &donnees.routes {
                if !correspond_route(&route.numero, &cible) {
                    continue;
                }
                for ligne in &route.lignes {
                    for points in morceaux(vue, ligne, COULEUR_ACCENT) {
                        halos.push(Shape::line(points.1.clone(), stroke_halo));
                        coeurs.push(Shape::line(points.1, stroke_coeur));
                    }
                }
            }
        }
        halos.extend(coeurs);
        halos
    }

    /// Voies sans numéro, routes numérotées et limites des communes, de bas en haut.
    pub fn formes_voies_et_communes(&self, vue: &VueOrthoPlus) -> Vec<Shape> {
        let demandes = self.demandes(vue);
        let mut voies = Vec::new();
        for donnees in self.chargeur.pretes(&demandes.voies) {
            for ligne in &donnees.voies {
                voies.extend(morceaux(vue, ligne, GRIS_VOIE));
            }
        }
        let mut routes_classees: Vec<(u8, Color32, Vec<Pos2>)> = Vec::new();
        for donnees in self.chargeur.pretes(&demandes.routes) {
            for route in &donnees.routes {
                if !route_visible(&route.numero, vue.zoom) {
                    continue;
                }
                let prio = priorite_route(&route.numero, None);
                let couleur = couleur_route(&route.numero);
                for ligne in &route.lignes {
                    for points in morceaux(vue, ligne, couleur) {
                        routes_classees.push((prio, points.0, points.1));
                    }
                }
            }
        }
        // Petites routes d'abord, grands axes par-dessus aux carrefours.
        routes_classees.sort_by_key(|(prio, _, _)| *prio);
        let routes: Vec<(Color32, Vec<Pos2>)> = routes_classees
            .into_iter()
            .map(|(_, couleur, points)| (couleur, points))
            .collect();
        let mut formes = formes_avec_lisere(voies, vue.zoom);
        formes.extend(formes_avec_lisere(routes, vue.zoom));
        let visible = vue.emprise_wgs84();
        for donnees in self.chargeur.pretes(&demandes.communes) {
            for commune in &donnees.communes {
                if commune.emprise.intersecte(visible) {
                    formes.extend(formes_commune(vue, &commune.sommets));
                }
            }
        }
        formes
    }

    /// Cartouches des numéros de route, noms et points de repère, posés par priorité globale décroissante.
    pub fn dessiner_textes(&self, peintre: &Painter, vue: &VueOrthoPlus) {
        self.dessiner_textes_avec_route(peintre, vue, None);
    }

    /// Comme [`Self::dessiner_textes`], en donnant la priorité maximale aux cartouches de `route_active`.
    pub fn dessiner_textes_avec_route(
        &self,
        peintre: &Painter,
        vue: &VueOrthoPlus,
        route_active: Option<&str>,
    ) {
        let cible_route = route_active.map(normaliser_route).filter(|r| !r.is_empty());
        let demandes = self.demandes(vue);
        let mut place = Place {
            peintre,
            vue,
            occupes: Vec::new(),
            routes_nommees: Vec::new(),
            voies_nommees: Vec::new(),
        };
        let pretes_hierarchie = demandes
            .hierarchie
            .map(|d| self.chargeur.pretes(&[d]))
            .unwrap_or_default();
        let hierarchie = pretes_hierarchie.first().map(|d| &d.infos_communes);

        let mut grandes_et_chefs: Vec<(u32, Pos2, &str, FontId)> = Vec::new();
        let mut communes: Vec<(u32, Pos2, &str, FontId)> = Vec::new();
        let mut lieux_dits: Vec<(u32, Pos2, &str, FontId)> = Vec::new();
        let pretes_noms = self.chargeur.pretes(&demandes.noms);
        for donnees in &pretes_noms {
            for loc in &donnees.localites {
                let Some(centre) = place.centre(loc.position) else {
                    continue;
                };
                let (bande, prio, police) = classer_localite(loc, hierarchie);
                match bande {
                    BandeLocalite::GrandeVille | BandeLocalite::ChefLieuCanton => {
                        grandes_et_chefs.push((prio, centre, &loc.texte, police));
                    }
                    BandeLocalite::Commune => {
                        communes.push((prio, centre, &loc.texte, police));
                    }
                    BandeLocalite::LieuDit => {
                        lieux_dits.push((prio, centre, &loc.texte, police));
                    }
                }
            }
        }
        grandes_et_chefs.sort_by_key(|a| std::cmp::Reverse(a.0));
        communes.sort_by_key(|a| std::cmp::Reverse(a.0));

        let numeros_demandes = if vue.zoom < ZOOM_VOIES {
            &demandes.routes
        } else {
            &demandes.voies
        };
        let pretes_numeros = self.chargeur.pretes(numeros_demandes);
        let mut routes_principales: Vec<(u8, bool, LonLat, &str)> = Vec::new();
        let mut routes_secondaires: Vec<(u8, LonLat, &str)> = Vec::new();
        for donnees in &pretes_numeros {
            for numero in &donnees.numeros {
                let active = cible_route
                    .as_deref()
                    .is_some_and(|cible| correspond_route(&numero.texte, cible));
                if !active && !route_visible(&numero.texte, vue.zoom) {
                    continue;
                }
                let prio = if active {
                    u8::MAX
                } else {
                    priorite_route(&numero.texte, numero.importance)
                };
                if prio >= 60 {
                    routes_principales.push((prio, active, numero.position, &numero.texte));
                } else {
                    routes_secondaires.push((prio, numero.position, &numero.texte));
                }
            }
        }
        routes_principales.sort_by_key(|a| std::cmp::Reverse((a.0, rang_fixe(a.2))));
        routes_secondaires.sort_by_key(|a| std::cmp::Reverse((a.0, rang_fixe(a.1))));

        // Les points des PR d'abord : posés après, ils cacheraient les numéros de route et les noms.
        let pretes_reperes = self.chargeur.pretes(&demandes.reperes);
        let reperes = || pretes_reperes.iter().flat_map(|donnees| &donnees.reperes);
        for repere in reperes() {
            place.point_de_repere(repere.position);
        }
        for (_, centre, texte, police) in grandes_et_chefs {
            place.nom(centre, texte, police);
        }
        // Les noms de communes passent avant les cartouches (y compris celui de la route sélectionnée).
        for (_, centre, texte, police) in communes {
            place.nom(centre, texte, police);
        }
        for (_, active, pos, texte) in routes_principales {
            place.cartouche(pos, texte, active);
        }
        for (_, pos, texte) in routes_secondaires {
            place.cartouche(pos, texte, false);
        }
        for (_, centre, texte, police) in lieux_dits {
            place.nom(centre, texte, police);
        }
        if vue.zoom >= ZOOM_NOMS_VOIES {
            for donnees in self.chargeur.pretes(&demandes.voies) {
                for rue in &donnees.rues {
                    place.nom_de_voie(rue);
                }
            }
        }
        for repere in reperes() {
            place.nom_de_repere(repere.position, &repere.numero);
        }
    }
}

const GRIS_VOIE: Color32 = Color32::from_rgba_unmultiplied_const(0xbd, 0xbd, 0xbd, 204);
const LISERE_VOIE: Color32 = Color32::from_rgba_unmultiplied_const(0x33, 0x33, 0x33, 128);

/// Morceaux visibles d'une ligne, hors de l'emprise à laisser libre, avec leur couleur.
fn morceaux(
    vue: &VueOrthoPlus,
    ligne: &[LonLat],
    couleur: Color32,
) -> impl Iterator<Item = (Color32, Vec<Pos2>)> {
    vue.ligne(ligne)
        .map(|points| vue.emprise.decouper(&points))
        .unwrap_or_default()
        .into_iter()
        .map(move |points| (couleur, points))
}

/// Tous les liserés, puis tous les traits : un carrefour n'est pas coupé par un liseré.
fn formes_avec_lisere(lignes: Vec<(Color32, Vec<Pos2>)>, zoom: f64) -> Vec<Shape> {
    let largeur = largeur_voie(zoom);
    let lisere = Stroke::new(largeur + 1.5, LISERE_VOIE);
    let mut formes: Vec<Shape> = lignes
        .iter()
        .map(|(_, points)| Shape::line(points.clone(), lisere))
        .collect();
    formes.extend(
        lignes
            .into_iter()
            .map(|(couleur, points)| Shape::line(points, Stroke::new(largeur, couleur))),
    );
    formes
}

/// Limite d'une commune : liseré blanc, puis tirets noirs.
fn formes_commune(vue: &VueOrthoPlus, sommets: &[LonLat]) -> Vec<Shape> {
    let projetes: Vec<Pos2> = sommets.iter().map(|&p| vue.projeter(p)).collect();
    let mut contour = decimer(&projetes);
    contour.extend(contour.first().copied());
    let lisere = Stroke::new(
        epaisseur_admin(1.2, 2.0, vue.zoom),
        Color32::from_rgba_unmultiplied(255, 255, 255, 153),
    );
    let trait_ = Stroke::new(
        epaisseur_admin(1.2, 0.0, vue.zoom),
        Color32::from_rgba_unmultiplied(0, 0, 0, 217),
    );
    let mut formes: Vec<Shape> = vue
        .emprise
        .decouper(&contour)
        .into_iter()
        .map(|morceau| Shape::line(morceau, lisere))
        .collect();
    formes.extend(
        tirets(&contour, vue.zone.expand(lisere.width))
            .into_iter()
            .filter(|[a, b]| !vue.emprise.recouvre(a.lerp(*b, 0.5)))
            .map(|bouts| Shape::line_segment(bouts, trait_)),
    );
    formes
}

/// Tirets d'une ligne, dans `zone` seulement : à fort zoom, une commune en compterait des millions.
fn tirets(ligne: &[Pos2], zone: Rect) -> Vec<[Pos2; 2]> {
    const PERIODE: f64 = TIRET + VIDE;
    let mut tirets = Vec::new();
    // Distance parcourue depuis le début de la ligne
    let mut parcouru = 0.0;
    for segment in ligne.windows(2) {
        let (a, b) = (segment[0], segment[1]);
        let longueur = f64::from(a.distance(b));
        if let Some((entree, sortie)) = traversee(a, b, zone) {
            let (debut, fin) = (parcouru + entree * longueur, parcouru + sortie * longueur);
            let point = |distance: f64| a.lerp(b, ((distance - parcouru) / longueur) as f32);
            let mut rang = (debut / PERIODE).floor();
            while rang * PERIODE < fin {
                let de = (rang * PERIODE).max(debut);
                let vers = (rang * PERIODE + TIRET).min(fin);
                if vers > de {
                    tirets.push([point(de), point(vers)]);
                }
                rang += 1.0;
            }
        }
        parcouru += longueur;
    }
    tirets
}

/// Parties du segment (de 0 à 1) où il entre dans `zone` et en sort ; `None` s'il ne la traverse pas.
fn traversee(a: Pos2, b: Pos2, zone: Rect) -> Option<(f64, f64)> {
    let (mut entree, mut sortie) = (0.0_f64, 1.0_f64);
    for (de, vers, min, max) in [
        (a.x, b.x, zone.min.x, zone.max.x),
        (a.y, b.y, zone.min.y, zone.max.y),
    ] {
        let ecart = f64::from(vers) - f64::from(de);
        if ecart == 0.0 {
            if de < min || de > max {
                return None;
            }
            continue;
        }
        let t = [min, max].map(|bord| (f64::from(bord) - f64::from(de)) / ecart);
        entree = entree.max(t[0].min(t[1]));
        sortie = sortie.min(t[0].max(t[1]));
    }
    (entree < sortie).then_some((entree, sortie))
}

/// Textes de la vue, posés l'un après l'autre sans se toucher.
struct Place<'a> {
    peintre: &'a Painter,
    vue: &'a VueOrthoPlus<'a>,
    occupes: Vec<Rect>,
    /// Numéros déjà posés (normalisés) et leur place à l'écran.
    routes_nommees: Vec<(String, Pos2)>,
    /// Noms de voies déjà posés et leur place à l'écran.
    voies_nommees: Vec<(String, Pos2)>,
}

impl Place<'_> {
    /// Place à l'écran de `position`, si elle est dans la carte.
    fn centre(&self, position: LonLat) -> Option<Pos2> {
        Some(self.vue.projeter(position)).filter(|&p| self.vue.zone.contains(p))
    }

    /// Réserve `cadre` s'il est libre, à `ecart` points des autres textes.
    fn reserver(&mut self, cadre: Rect, ecart: f32) -> bool {
        let garde = cadre.expand(ecart);
        let libre = !self.vue.emprise.touche(cadre)
            && !self.occupes.iter().any(|occupe| occupe.intersects(garde));
        if libre {
            self.occupes.push(cadre);
        }
        libre
    }

    fn cartouche(&mut self, position: LonLat, numero: &str, active: bool) {
        let Some(centre) = self.centre(position) else {
            return;
        };
        let route = normaliser_route(numero);
        if self
            .routes_nommees
            .iter()
            .any(|(nommee, place)| *nommee == route && place.distance(centre) < ECART_MEME_ROUTE)
        {
            return;
        }
        let (fond, couleur, listel) = couleurs_cartouche(numero);
        let police = FontId::new(TAILLE_NUMERO, famille_cartouche());
        let texte = self
            .peintre
            .layout_no_wrap(numero.to_owned(), police, couleur);
        // Sur des pixels entiers : sinon egui arrondit le cadre et le texte chacun de son côté.
        let cadre = Rect::from_center_size(centre, texte.size() + 2.0 * MARGE_CARTOUCHE)
            .round_to_pixels(self.peintre.pixels_per_point());
        if !self.reserver(cadre, ECART_CARTOUCHES) {
            return;
        }
        self.routes_nommees.push((route, centre));
        if active {
            for (ecart, alpha) in [(7.5_f32, 35_u8), (5.5, 80), (3.8, 145), (2.2, 240)] {
                let halo = Color32::from_rgba_unmultiplied(
                    COULEUR_ACCENT.r(),
                    COULEUR_ACCENT.g(),
                    COULEUR_ACCENT.b(),
                    alpha,
                );
                self.peintre
                    .rect_filled(cadre.expand(ecart), ARRONDI_CARTOUCHE + ecart, halo);
            }
        }
        // Sans listel, un fin contour sombre détache le cartouche de l'orthophoto.
        let contour = if listel {
            Color32::BLACK
        } else {
            Color32::from_black_alpha(89)
        };
        self.peintre.rect(
            cadre,
            ARRONDI_CARTOUCHE,
            fond,
            Stroke::new(1.0, contour),
            StrokeKind::Outside,
        );
        self.peintre
            .galley(cadre.min + MARGE_CARTOUCHE, texte, couleur);
    }

    /// Texte blanc détouré de noir.
    fn nom(&mut self, centre: Pos2, texte: &str, police: FontId) {
        let contour = self
            .peintre
            .layout_no_wrap(texte.to_owned(), police.clone(), Color32::BLACK);
        let cadre = Rect::from_center_size(centre, contour.size() + Vec2::splat(4.0));
        if !self.reserver(cadre, 0.0) {
            return;
        }
        let coin = centre - 0.5 * contour.size();
        for (dx, dy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            self.peintre
                .galley(coin + Vec2::new(dx, dy), contour.clone(), Color32::BLACK);
        }
        self.peintre
            .text(centre, Align2::CENTER_CENTER, texte, police, Color32::WHITE);
    }

    /// Nom d'une voie, lettre par lettre le long de sa ligne, une fois par section assez longue.
    fn nom_de_voie(&mut self, rue: &Rue) {
        let Some(points) = self.vue.ligne(&rue.ligne) else {
            return;
        };
        let police = FontId::proportional(TAILLE_RUE);
        let mise_en_page = self
            .peintre
            .layout_no_wrap(rue.nom.clone(), police, Color32::WHITE);
        let avances: Vec<f32> = mise_en_page
            .rows
            .iter()
            .flat_map(|rangee| &rangee.glyphs)
            .map(|glyphe| glyphe.advance_width)
            .collect();
        let ligne = LigneEcran::new(points);
        for mut places in places_possibles(&ligne, &avances) {
            // La zone visible ne choisit pas la place, sinon le nom glisserait avec la carte : elle la montre ou non.
            let libre = places.find(|texte| self.est_libre(&rue.nom, texte));
            let Some(texte) = libre.filter(|texte| self.vue.zone.contains(texte.centre)) else {
                continue;
            };
            self.occupes.extend(
                texte
                    .lettres
                    .iter()
                    .map(|&(centre, _)| cadre_de_lettre(centre)),
            );
            self.voies_nommees.push((rue.nom.clone(), texte.centre));
            self.ecrire_sur_ligne(&mise_en_page, &texte);
        }
    }

    /// Vrai si aucune lettre ne touche un autre texte, et si le même nom n'est pas trop près.
    fn est_libre(&self, nom: &str, texte: &TexteSurLigne) -> bool {
        let repete = self
            .voies_nommees
            .iter()
            .any(|(nomme, place)| nomme == nom && place.distance(texte.centre) <= ECART_MEME_NOM);
        if repete {
            return false;
        }
        // Les textes voisins d'abord : comparer chaque lettre à tous ceux de la carte prend l'essentiel du temps.
        let boite = texte
            .lettres
            .iter()
            .fold(Rect::NOTHING, |boite, &(centre, _)| {
                boite.union(cadre_de_lettre(centre))
            });
        let voisins: Vec<Rect> = self
            .occupes
            .iter()
            .filter(|occupe| occupe.intersects(boite))
            .copied()
            .collect();
        texte.lettres.iter().all(|&(centre, _)| {
            let cadre = cadre_de_lettre(centre);
            !self.vue.emprise.touche(cadre)
                && !voisins.iter().any(|voisin| voisin.intersects(cadre))
        })
    }

    /// Nom blanc détouré de noir, comme [`Self::nom`].
    fn ecrire_sur_ligne(&self, mise_en_page: &Galley, texte: &TexteSurLigne) {
        let Some(courbe) = courber(mise_en_page, texte).map(Arc::new) else {
            return;
        };
        for (dx, dy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            self.peintre.galley_with_override_text_color(
                texte.centre + Vec2::new(dx, dy),
                Arc::clone(&courbe),
                Color32::BLACK,
            );
        }
        self.peintre.galley(texte.centre, courbe, Color32::WHITE);
    }

    /// Place à l'écran d'un point de repère, hors de l'emprise à laisser libre.
    fn centre_de_repere(&self, position: LonLat) -> Option<Pos2> {
        self.centre(position)
            .filter(|&p| !self.vue.emprise.recouvre(p))
    }

    fn rayon_de_repere(&self) -> f32 {
        2.5 + 2.0 * ((self.vue.zoom - ZOOM_REPERES) / 4.0).clamp(0.0, 1.0) as f32
    }

    fn point_de_repere(&self, position: LonLat) {
        let Some(centre) = self.centre_de_repere(position) else {
            return;
        };
        let rayon = self.rayon_de_repere();
        let vert = Color32::from_rgb(0x2e, 0x7d, 0x32);
        self.peintre.circle_filled(centre, rayon, vert);
        self.peintre
            .circle_stroke(centre, rayon, Stroke::new(1.0, Color32::WHITE));
    }

    fn nom_de_repere(&mut self, position: LonLat, numero: &str) {
        let Some(centre) = self.centre_de_repere(position) else {
            return;
        };
        let au_dessus = centre - Vec2::new(0.0, self.rayon_de_repere() + 8.0);
        self.nom(
            au_dessus,
            &format!("PR {numero}"),
            FontId::proportional(TAILLE_REPERE),
        );
    }
}

/// Texte d'une seule rangée dont chaque lettre est tournée à sa place, autour de `texte.centre` pris pour origine.
///
/// Un seul texte plutôt qu'un par lettre : egui cale chaque texte sur un pixel entier, et les lettres trembleraient les
/// unes par rapport aux autres quand la carte bouge. Retourne `None` si la représentation interne d'egui ne correspond
/// plus (multi-rangées ou nombre de sommets inattendu).
fn courber(mise_en_page: &Galley, texte: &TexteSurLigne) -> Option<Galley> {
    if mise_en_page.rows.len() != 1 {
        return None;
    }
    let mut courbe = mise_en_page.clone();
    let rangee = &mut courbe.rows[0];
    rangee.pos = Pos2::ZERO;
    let rangee = Arc::make_mut(&mut rangee.row);
    let sommets_attendus = rangee
        .glyphs
        .iter()
        .filter(|glyphe| !glyphe.uv_rect.is_nothing())
        .count()
        .saturating_mul(4);
    let coherent = rangee.glyphs.len() == texte.lettres.len()
        && sommets_attendus == rangee.visuals.mesh.vertices.len();
    debug_assert!(coherent, "maillage de texte egui inattendu dans courber");
    if !coherent {
        return None;
    }
    let milieu = rangee.size.y / 2.0;
    let mut sommets = rangee.visuals.mesh.vertices.iter_mut();
    for (glyphe, &(centre, angle)) in rangee.glyphs.iter().zip(&texte.lettres) {
        // Une espace n'a pas de dessin ; toute autre lettre est un rectangle de quatre sommets.
        if glyphe.uv_rect.is_nothing() {
            continue;
        }
        let pivot = Pos2::new(glyphe.pos.x + glyphe.advance_width / 2.0, milieu);
        let rotation = Rot2::from_angle(angle);
        for sommet in sommets.by_ref().take(4) {
            sommet.pos = (centre - texte.centre).to_pos2() + rotation * (sommet.pos - pivot);
        }
    }
    rangee.visuals.mesh_bounds = rangee.visuals.mesh.calc_bounds();
    courbe.rect = rangee.visuals.mesh_bounds;
    courbe.mesh_bounds = courbe.rect;
    Some(courbe)
}

/// Petit carré qu'occupe une lettre d'un nom de voie : un grand cadre autour d'un nom en biais bloquerait trop.
fn cadre_de_lettre(centre: Pos2) -> Rect {
    Rect::from_center_size(centre, Vec2::splat(TAILLE_RUE))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BandeLocalite {
    GrandeVille,
    ChefLieuCanton,
    Commune,
    LieuDit,
}

fn classer_localite(
    loc: &Localite,
    hierarchie: Option<&std::collections::HashMap<String, InfoCommune>>,
) -> (BandeLocalite, u32, FontId) {
    if loc.rang_ign == RangLocalite::LieuDit {
        return (
            BandeLocalite::LieuDit,
            0,
            FontId::new(TAILLE_LIEU_DIT, famille_italique()),
        );
    }
    let info = hierarchie.and_then(|h| h.get(&normaliser_nom_commune(&loc.texte)));
    let pop = info.map_or(0, |i| i.population);
    let est_pref = info.is_some_and(|i| i.prefecture || i.sous_prefecture);
    let est_chef_lieu = info.is_some_and(|i| i.chef_lieu_canton);

    if est_pref || pop >= 10_000 || loc.rang_ign == RangLocalite::GrandeVille {
        let taille = if info.is_some_and(|i| i.prefecture) || pop >= 20_000 {
            TAILLE_GRANDE_VILLE_MAX
        } else {
            TAILLE_GRANDE_VILLE
        };
        let bonus = if info.is_some_and(|i| i.prefecture) {
            50_000
        } else if info.is_some_and(|i| i.sous_prefecture) {
            20_000
        } else {
            0
        };
        return (
            BandeLocalite::GrandeVille,
            400_000 + pop + bonus,
            FontId::new(taille, famille_grasse()),
        );
    }
    if est_chef_lieu {
        return (
            BandeLocalite::ChefLieuCanton,
            300_000 + pop,
            FontId::new(TAILLE_CHEF_LIEU, famille_grasse()),
        );
    }
    let bonus_ign = if loc.rang_ign == RangLocalite::Ville {
        5_000
    } else {
        0
    };
    (
        BandeLocalite::Commune,
        100_000 + pop + bonus_ign,
        FontId::new(TAILLE_LOCALITE, FontFamily::Proportional),
    )
}

/// Vrai si le libellé d'une tuile (« D 974 », « E17 A31 ») correspond à `route_active_norm` (« D974 », « A31 »).
fn correspond_route(numero_tuile: &str, route_active_norm: &str) -> bool {
    let norm = normaliser_route(numero_tuile);
    if norm == route_active_norm {
        return true;
    }
    numero_tuile
        .split_whitespace()
        .any(|morceau| normaliser_route(morceau) == route_active_norm)
}

/// Départage les cartouches de même priorité par un rang propre à leur position : dans l'ordre des tuiles, un cartouche
/// qui sort de la carte ferait sauter tous les suivants de la même route.
fn rang_fixe(position: LonLat) -> u64 {
    let melange = position.lon.to_bits() ^ position.lat.to_bits().rotate_left(32);
    // Multiplication par le nombre d'or (hachage de Fibonacci), puis bits forts dans les faibles.
    let hache = melange.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    hache ^ (hache >> 32)
}

/// Priorité d'une route pour le dessin des traits et le placement des cartouches.
fn priorite_route(numero: &str, importance: Option<u8>) -> u8 {
    match categorie(numero) {
        Some('A') => 100,
        Some('E') => 95,
        Some('N') => 90,
        Some('M') => importance.map_or(72, |i| 76 - i.clamp(1, 5)),
        Some('D') => importance.map_or(60, |i| 75 - i.clamp(1, 5) * 5),
        _ => 30,
    }
}

/// Catégorie d'une route : première lettre de son numéro (« D974 » : D).
fn categorie(numero: &str) -> Option<char> {
    numero
        .trim()
        .chars()
        .next()
        .map(|lettre| lettre.to_ascii_uppercase())
}

/// Aux petits zooms, seules les autoroutes et les nationales sont montrées.
fn route_visible(numero: &str, zoom: f64) -> bool {
    zoom >= ZOOM_ROUTES_SECONDAIRES || matches!(categorie(numero), Some('A' | 'N'))
}

/// Largeur d'une voie : 1,5 jusqu'au zoom 8, 2,5 au zoom 12, 4,5 dès le zoom 19.
fn largeur_voie(zoom: f64) -> f32 {
    let monter = |de: f64, vers: f64| ((zoom - de) / (vers - de)).clamp(0.0, 1.0) as f32;
    1.5 + monter(8.0, 12.0) + 2.0 * monter(12.0, 19.0)
}

/// Épaisseur d'un contour administratif (`adminWidth` de `web-measures`) : 40 % au zoom 5, entière dès 10.
fn epaisseur_admin(base: f32, extra: f32, zoom: f64) -> f32 {
    let t = ((zoom - 5.0) / 5.0).clamp(0.0, 1.0) as f32;
    let minimum = base * 0.4 + extra * 0.6;
    minimum + t * (base + extra - minimum)
}

fn couleur_route(numero: &str) -> Color32 {
    let (r, g, b) = match categorie(numero) {
        Some('A' | 'N') => (0xe2, 0x00, 0x1a),
        Some('D') => (0xff, 0xd4, 0x00),
        Some('M') => (0x00, 0xa3, 0xe0),
        Some('C' | 'R') => (0xff, 0xff, 0xff),
        _ => return GRIS_VOIE,
    };
    Color32::from_rgba_unmultiplied(r, g, b, 204)
}

/// Teintes du cartouche d'un numéro de route : fond, texte, et vrai s'il a un listel noir.
pub fn couleurs_cartouche(numero: &str) -> (Color32, Color32, bool) {
    match categorie(numero) {
        Some('A' | 'N') => (Color32::from_rgb(0xe2, 0x00, 0x1a), Color32::WHITE, false),
        Some('D') => (Color32::from_rgb(0xff, 0xd4, 0x00), Color32::BLACK, false),
        Some('M') => (Color32::from_rgb(0x00, 0xa3, 0xe0), Color32::WHITE, false),
        Some('C' | 'R') => (Color32::WHITE, Color32::BLACK, true),
        Some('E' | 'F') => (Color32::from_rgb(0x2e, 0x9f, 0x45), Color32::WHITE, false),
        _ => (Color32::from_rgb(0x66, 0x66, 0x66), Color32::WHITE, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;
    use services::admin::PointRepere;

    use super::chargement::{Donnees, NumeroRoute};

    const ZONE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));

    fn filtre() -> FiltreTerritoire {
        let carre = [(5.0, 47.0), (6.0, 47.0), (6.0, 48.0), (5.0, 48.0)]
            .map(|(lon, lat)| LonLat { lon, lat });
        FiltreTerritoire::depuis_anneaux(&[carre.to_vec()], &[])
    }

    /// Vue de 0,02° autour d'un point du territoire.
    fn vue() -> EmpriseWgs84 {
        EmpriseWgs84 {
            lon_min: 5.49,
            lat_min: 47.49,
            lon_max: 5.51,
            lat_max: 47.51,
        }
    }

    #[test]
    fn chaque_couche_est_demandee_a_partir_de_son_zoom() {
        let nombres = |zoom: f64| {
            let d = DemandesDeLaVue::new(vue(), zoom, &filtre());
            [&d.noms, &d.routes, &d.communes, &d.reperes, &d.voies].map(|l| !l.is_empty())
        };
        assert_eq!(nombres(5.9), [false; 5]);
        assert_eq!(nombres(6.0), [true, false, false, false, false]);
        assert_eq!(nombres(7.0), [true, true, false, false, false]);
        assert_eq!(nombres(11.0), [true, true, true, false, false]);
        assert_eq!(nombres(13.0), [true, true, true, true, false]);
        assert_eq!(nombres(26.0), [true; 5]);
    }

    #[test]
    fn une_tuile_n_est_demandee_qu_une_fois() {
        for zoom in [6.0, 7.0, 10.0, 14.0, 15.0, 18.0] {
            let toutes = DemandesDeLaVue::new(vue(), zoom, &filtre()).toutes();
            let uniques: std::collections::HashSet<_> = toutes.iter().collect();
            assert_eq!(uniques.len(), toutes.len(), "zoom {zoom}");
        }
    }

    #[test]
    fn les_tuiles_couvrent_la_vue_et_le_territoire_seulement() {
        let tuiles = tuiles_visibles(vue(), 15, &filtre());
        assert!(!tuiles.is_empty());
        for (lon, lat) in [(5.49, 47.49), (5.51, 47.51), (5.5, 47.5)] {
            let p = LonLat { lon, lat };
            assert!(tuiles.iter().any(|&t| emprise_tuile(t).contient(p)));
        }
        let ailleurs = EmpriseWgs84 {
            lon_min: 2.3,
            lon_max: 2.4,
            ..vue()
        };
        assert!(tuiles_visibles(ailleurs, 15, &filtre()).is_empty());
    }

    #[test]
    fn les_tirets_alternent_et_continuent_dans_les_angles() {
        let ligne = [pos2(10.0, 10.0), pos2(15.0, 10.0), pos2(15.0, 30.0)];
        let tirets = tirets(&ligne, ZONE);
        assert_eq!(tirets[0], [pos2(10.0, 10.0), pos2(14.0, 10.0)]);
        // Deuxième tiret : à 6,5 points du début, soit 1,5 après l'angle.
        assert!(tirets[1][0].distance(pos2(15.0, 11.5)) < 1e-4);
        assert!(tirets[1][1].distance(pos2(15.0, 15.5)) < 1e-4);
    }

    #[test]
    fn les_tirets_hors_de_la_carte_ne_sont_pas_calcules() {
        let loin = 4e6;
        let ligne = [pos2(-loin, 50.0), pos2(loin, 50.0), pos2(loin, loin)];
        let tirets = tirets(&ligne, ZONE);
        assert!((14..=17).contains(&tirets.len()), "{}", tirets.len());
        assert!(
            tirets
                .iter()
                .flatten()
                .all(|p| ZONE.expand(1.0).contains(*p))
        );
    }

    #[test]
    fn la_decimation_garde_les_deux_bouts() {
        let points: Vec<Pos2> = (0..=10).map(|i| pos2(i as f32 * 0.4, 0.0)).collect();
        let gardes = decimer(&points);
        assert_eq!(gardes.first(), points.first());
        assert_eq!(gardes.last(), points.last());
        assert!(gardes.len() < points.len());
    }

    #[test]
    fn la_largeur_des_voies_suit_le_zoom() {
        for (zoom, largeur) in [
            (6.0, 1.5),
            (8.0, 1.5),
            (10.0, 2.0),
            (12.0, 2.5),
            (19.0, 4.5),
            (26.0, 4.5),
        ] {
            assert!((largeur_voie(zoom) - largeur).abs() < 1e-6, "zoom {zoom}");
        }
    }

    #[test]
    fn les_departementales_apparaissent_au_zoom_10() {
        assert!(route_visible("A31", 7.0) && !route_visible("D974", 9.9));
        assert!(route_visible("D974", 10.0));
    }

    #[test]
    fn priorite_des_routes_et_localites() {
        assert!(priorite_route("A31", Some(1)) > priorite_route("N74", Some(2)));
        assert!(priorite_route("N74", None) > priorite_route("D974", Some(2)));
        assert!(priorite_route("D974", Some(2)) > priorite_route("D104a", Some(5)));
        assert!(priorite_route("D104a", Some(5)) > priorite_route("C12", None));

        let mut hierarchie = std::collections::HashMap::new();
        hierarchie.insert(
            normaliser_nom_commune("Dijon"),
            InfoCommune {
                population: 161_830,
                prefecture: true,
                sous_prefecture: false,
                chef_lieu_canton: true,
            },
        );
        hierarchie.insert(
            normaliser_nom_commune("Is-sur-Tille"),
            InfoCommune {
                population: 4_350,
                prefecture: false,
                sous_prefecture: false,
                chef_lieu_canton: true,
            },
        );
        hierarchie.insert(
            normaliser_nom_commune("Pont"),
            InfoCommune {
                population: 157,
                prefecture: false,
                sous_prefecture: false,
                chef_lieu_canton: false,
            },
        );
        let loc = |texte: &str, rang_ign| Localite {
            position: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            texte: texte.to_owned(),
            rang_ign,
        };

        let (b_dijon, p_dijon, f_dijon) =
            classer_localite(&loc("DIJON", RangLocalite::GrandeVille), Some(&hierarchie));
        let (b_is, p_is, f_is) =
            classer_localite(&loc("Is-sur-Tille", RangLocalite::Ville), Some(&hierarchie));
        let (b_pont, p_pont, f_pont) =
            classer_localite(&loc("Pont", RangLocalite::Commune), Some(&hierarchie));
        let (b_ld, p_ld, f_ld) = classer_localite(
            &loc("Les Granges", RangLocalite::LieuDit),
            Some(&hierarchie),
        );

        assert_eq!(b_dijon, BandeLocalite::GrandeVille);
        assert_eq!(b_is, BandeLocalite::ChefLieuCanton);
        assert_eq!(b_pont, BandeLocalite::Commune);
        assert_eq!(b_ld, BandeLocalite::LieuDit);
        assert!(p_dijon > p_is && p_is > p_pont && p_pont > p_ld);
        assert_eq!(f_dijon.family, famille_grasse());
        assert_eq!(f_is.family, famille_grasse());
        assert_eq!(f_pont.family, FontFamily::Proportional);
        assert_eq!(f_ld.family, famille_italique());
        assert!(f_ld.size < f_pont.size && f_pont.size < f_is.size);
    }

    /// Appelle `dessin` avec une vue de 1 000 × 1 000 points centrée en (5,5° ; 47,5°), et rend les formes dessinées.
    fn dans_une_vue(zoom: f64, dessin: impl Fn(&Painter, &VueOrthoPlus)) -> Vec<Shape> {
        let zone = Rect::from_min_size(Pos2::ZERO, Vec2::splat(1000.0));
        let contexte = Context::default();
        crate::theme::appliquer(&contexte);
        let mut memoire = walkers::MapMemory::default();
        memoire.set_zoom(zoom).expect("zoom valide");
        let image = |dessine: bool| {
            let entree = eframe::egui::RawInput {
                screen_rect: Some(zone),
                ..Default::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                let centre = lon_lat(5.5, 47.5);
                let projector =
                    Projector::new(zone, &walkers::MercatorProjection, &memoire, centre);
                let vue = VueOrthoPlus {
                    projector: &projector,
                    zone,
                    zoom,
                    emprise: &EmpriseLibre::pour_zone(zone),
                };
                if dessine {
                    dessin(ui.painter(), &vue);
                }
            });
            sortie.textures_delta.clear();
            sortie.shapes
        };
        // Les polices demandées à la première image servent à la suivante.
        image(false);
        image(true).into_iter().map(|forme| forme.shape).collect()
    }

    #[test]
    fn une_meme_route_n_a_pas_deux_cartouches_proches() {
        dans_une_vue(12.0, |peintre, vue| {
            let mut place = Place {
                peintre,
                vue,
                occupes: Vec::new(),
                routes_nommees: Vec::new(),
                voies_nommees: Vec::new(),
            };
            let a_l_ecran = |x: f32| {
                let p = vue.projector.unproject(Vec2::new(x, 500.0));
                LonLat {
                    lon: p.x(),
                    lat: p.y(),
                }
            };
            place.cartouche(a_l_ecran(100.0), "D954", false);
            place.cartouche(a_l_ecran(200.0), "D 954", false);
            assert_eq!(place.occupes.len(), 1, "même route, trop près");
            place.cartouche(a_l_ecran(300.0), "D11", false);
            assert_eq!(place.occupes.len(), 2, "autre route");
            place.cartouche(a_l_ecran(600.0), "D954", false);
            assert_eq!(place.occupes.len(), 3, "même route, assez loin");
        });
    }

    fn couches_d_essai() -> CouchesOrthoPlus {
        let application = services::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        let client = Arc::new(ClientWeb::new(application, None));
        CouchesOrthoPlus::new(client, Context::default(), Arc::new(filtre()), "21")
    }

    /// Voie d'ouest en est ou du sud au nord, passant au centre de la vue.
    fn rue(nom: &str, d_ouest_en_est: bool) -> Rue {
        let (dlon, dlat) = if d_ouest_en_est {
            (0.001, 0.0)
        } else {
            (0.0, 0.001)
        };
        let bout = |signe: f64| LonLat {
            lon: 5.5 + signe * dlon,
            lat: 47.5 + signe * dlat,
        };
        Rue {
            nom: nom.to_owned(),
            ligne: vec![bout(-1.0), bout(1.0)],
        }
    }

    #[test]
    fn les_noms_de_voies_apparaissent_au_zoom_17() {
        let couches = couches_d_essai();
        for (zoom, attendu) in [(16.9, false), (17.0, true)] {
            let formes = dans_une_vue(zoom, |peintre, vue| {
                let donnees = Donnees {
                    rues: vec![rue("Rue Haute", true)],
                    ..Donnees::default()
                };
                couches
                    .chargeur
                    .poser(couches.demandes(vue).voies[0], donnees);
                couches.dessiner_textes(peintre, vue);
            });
            let ecrit = formes.iter().any(|f| matches!(f, Shape::Text(_)));
            assert_eq!(ecrit, attendu, "zoom {zoom}");
        }
    }

    #[test]
    fn un_nom_courbe_tourne_ses_lettres_en_un_seul_texte() {
        dans_une_vue(17.0, |peintre, _| {
            let police = FontId::proportional(TAILLE_RUE);
            let droit = peintre.layout_no_wrap("l l".to_owned(), police, Color32::WHITE);
            let centre = Pos2::new(500.0, 500.0);
            let texte = TexteSurLigne {
                centre,
                lettres: [-10.0, 0.0, 10.0]
                    .map(|dy| (centre + Vec2::new(0.0, dy), std::f32::consts::FRAC_PI_2))
                    .to_vec(),
            };
            let courbe = courber(&droit, &texte).expect("texte courbé");
            let sommets = &courbe.rows[0].visuals.mesh.vertices;
            assert_eq!(sommets.len(), 8, "deux lettres, et rien pour l'espace");
            let boite =
                |rang: usize| Rect::from_points(&[sommets[rang].pos, sommets[rang + 3].pos]);
            for (rang, hauteur) in [(0, -10.0), (4, 10.0)] {
                let boite = boite(rang);
                assert!(boite.width() > boite.height(), "« l » couché");
                assert!((boite.center().y - hauteur).abs() < 1.5);
            }
        });
    }

    #[test]
    fn de_deux_noms_qui_se_croisent_un_seul_est_pose() {
        dans_une_vue(17.0, |peintre, vue| {
            let mut place = Place {
                peintre,
                vue,
                occupes: Vec::new(),
                routes_nommees: Vec::new(),
                voies_nommees: Vec::new(),
            };
            // Voies courtes : aucune autre place n'évite le croisement.
            place.nom_de_voie(&rue("Rue des Hautes Vignes", true));
            place.nom_de_voie(&rue("Rue des Basses Vignes", false));
            assert_eq!(place.voies_nommees.len(), 1);
        });
    }

    #[test]
    fn un_point_de_repere_ne_cache_pas_un_numero_de_route() {
        let position = LonLat {
            lon: 5.5,
            lat: 47.5,
        };
        let couches = couches_d_essai();
        let formes = dans_une_vue(13.5, |peintre, vue| {
            let demandes = couches.demandes(vue);
            let numeros = Donnees {
                numeros: vec![NumeroRoute {
                    position,
                    texte: "D9".to_owned(),
                    importance: None,
                }],
                ..Donnees::default()
            };
            let reperes = Donnees {
                reperes: vec![PointRepere {
                    position,
                    numero: "8".to_owned(),
                    route: "D9".to_owned(),
                }],
                ..Donnees::default()
            };
            couches.chargeur.poser(demandes.routes[0], numeros);
            couches.chargeur.poser(demandes.reperes[0], reperes);
            couches.dessiner_textes(peintre, vue);
        });
        let point = formes.iter().rposition(|f| matches!(f, Shape::Circle(_)));
        let cartouche = formes.iter().position(|f| matches!(f, Shape::Rect(_)));
        assert!(point.is_some() && cartouche.is_some());
        assert!(point < cartouche, "le point est dessous");
    }

    #[test]
    fn correspondance_route_selectionnee() {
        assert!(correspond_route("D 974", "D974"));
        assert!(correspond_route("E17 A31", "A31"));
        assert!(!correspond_route("D974A", "D974"));
        assert!(!correspond_route("D 74", "D974"));
    }

    #[test]
    fn le_nom_de_commune_prime_sur_la_route_selectionnee() {
        let position = LonLat {
            lon: 5.5,
            lat: 47.5,
        };
        let couches = couches_d_essai();
        let formes = dans_une_vue(13.5, |peintre, vue| {
            let demandes = couches.demandes(vue);
            for d in &demandes.noms {
                couches.chargeur.poser(
                    *d,
                    Donnees {
                        localites: vec![Localite {
                            position,
                            texte: "Auxant".to_owned(),
                            rang_ign: RangLocalite::Commune,
                        }],
                        ..Donnees::default()
                    },
                );
            }
            couches.chargeur.poser(
                demandes.routes[0],
                Donnees {
                    numeros: vec![NumeroRoute {
                        position,
                        texte: "D970".to_owned(),
                        importance: Some(2),
                    }],
                    ..Donnees::default()
                },
            );
            couches.dessiner_textes_avec_route(peintre, vue, Some("D970"));
        });
        fn contient_texte(forme: &Shape, cible: &str) -> bool {
            match forme {
                Shape::Text(t) => t.galley.text() == cible,
                Shape::Vec(v) => v.iter().any(|f| contient_texte(f, cible)),
                _ => false,
            }
        }
        let a_auxant = formes.iter().any(|f| contient_texte(f, "Auxant"));
        let a_cartouche = formes.iter().any(|f| matches!(f, Shape::Rect(_)));
        assert!(a_auxant, "le nom de commune doit rester affiché");
        assert!(
            !a_cartouche,
            "le cartouche de la route sélectionnée ne doit pas masquer la commune"
        );
    }
}
