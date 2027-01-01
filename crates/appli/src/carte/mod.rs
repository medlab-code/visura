// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Carte à tuiles de la Géoplateforme de l'IGN (Plan IGN, orthophoto, seule ou avec les couches d'« Orthophoto + »), masque hors du département choisi, filaire Panoramax,
//! repère de recherche et marqueur de la photo affichée avec le cône de sa vue.

pub mod barre_outils_carte;
pub mod cadastre_carte;
pub mod couches_fixes;
pub mod echelle;
pub mod espace_carte;
pub mod fenetre_carte;
pub mod filaire;
pub mod menu_carte;
pub mod menu_contextuel;
pub mod parcelle_visee;
pub mod remplissage;
pub mod selecteur_fond;
pub mod territoire;
pub mod trace_filaire;
pub mod tuiles_vectorielles;

use std::path::PathBuf;
use std::sync::Arc;

use coeur::vue::normaliser_angle;
use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{
    Align2, Color32, Context, CursorIcon, DragPanButtons, FontId, Order, Painter, PointerButton,
    Pos2, Rect, Response, Shape, Stroke, TextStyle, Ui, Vec2,
};
use geo::departements::Departement;
use geo::geodesie::{EmpriseWgs84, LonLat};
use interface::masque::{FiltreTerritoire, MasqueMaillage};
use interface::ortho_plus::{CouchesOrthoPlus, EmpriseLibre, VueOrthoPlus};
use interface::theme::COULEUR_ACCENT;
use interface::tuiles::{CoteTuiles, Couche, SourceIgn};
use services::ClientWeb;
use services::cache::dossier_cache;
use services::panoramax::ApiPanoramax;
use walkers::{
    Canvas, Layer, Map, MapMemory, MercatorProjection, Position, Projector, Style, StyledSources,
    lon_lat,
};

use crate::APPLICATION;
use crate::barre_sombre;
use crate::carte::cadastre_carte::{CadastreCarte, ParcellesEnEvidence};
use crate::carte::couches_fixes::{
    CacheCouches, CleCouches, Donnees, Ecran, FormesDecoupees, VueCarte, contour_ferme, peindre,
    trianguler,
};
use crate::carte::filaire::{Filaire, ZOOM_MIN_POINTS};
use crate::carte::menu_contextuel::{PointMenu, ReponseMenu};
use crate::carte::territoire::{Contour, Territoire};
use crate::dessus::vue_dessus::VueSurCarte;
use crate::fenetre::appui_de_fermeture::{self, Surface};
use crate::filtres::FiltrePhotos;
use crate::mesures::dessin_mesures_carte::{self, Mesurage, RAYON_FERMETURE_PX};
use crate::mesures::mesure_carte::{Clic, Outil};
use crate::profil::{Geste, Saisie, SurLaCarte};
use crate::sig::SessionSig;

/// Marge des fonds de carte autour du département, en kilomètres.
const MARGE_FONDS_KM: f64 = 50.0;
/// Marge autour du département à l'ouverture, en points d'écran.
const MARGE_OUVERTURE: f32 = 16.0;
/// Côté d'une tuile : largeur du monde au zoom 0, en points d'écran.
const COTE_TUILE: f64 = 256.0;
const CIRCONFERENCE_TERRE_M: f64 = 40_075_016.686;
/// Un clic cherche une photo à ce nombre de points d'écran au plus (rayon tiré, converti en mètres)...
const RAYON_CLIC_PX: f64 = 15.0;
/// ... et à ces distances au plus, en mètres, quel que soit le zoom.
const RAYON_CLIC_MIN_M: f64 = 3.0;
const RAYON_CLIC_MAX_M: f64 = 150.0;
/// Rayon du cône de vue sur la carte, en points d'écran.
const RAYON_CONE: f32 = 58.0;
const SEGMENTS_CONE: usize = 16;
/// Voile blanc du cône de vue.
const VOILE_CONE: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 70);
/// Cerne des traits de la visée et de l'appareil photo : blancs et cernés de sombre, ils se détachent de tous les fonds.
const CERNE: Color32 = Color32::from_rgba_unmultiplied_const(0x10, 0x10, 0x10, 215);
/// Débord du cerne de chaque côté d'un trait de la visée, en points d'écran.
const DEBORD_CERNE: f32 = 1.5;
/// Débord du cerne autour de l'appareil photo, en points d'écran.
const DEBORD_CERNE_APPAREIL: f32 = 2.2;
/// Boîtier de l'appareil photo et son viseur, en points d'écran.
const BOITIER: Vec2 = Vec2::new(22.0, 15.0);
const VISEUR: Vec2 = Vec2::new(10.0, 5.0);
/// Constante de temps du glissement doux de la carte au zoom courant (<= 17), en secondes.
const CONSTANTE_SUIVI_BASE_S: f64 = 0.18;
/// Constante de temps aux zooms très avancés (>= 21), en secondes, pour adoucir les grands déplacements en points.
const CONSTANTE_SUIVI_ZOOM_FORT_S: f64 = 0.32;
const ZOOM_SUIVI_BASE: f64 = 17.0;
const ZOOM_SUIVI_FORT: f64 = 21.0;
/// Pas de temps maximal pris en compte sur une image du glissement (évite un saut après une pause).
const DT_MAX_SUIVI_S: f64 = 0.05;
/// Écart à l'écran (points) en deçà duquel le glissement se pose sur la cible.
const SEUIL_ARRIVEE_SUIVI_PX: f32 = 0.5;
/// Vitesse à l'écran (points/s) en deçà de laquelle le glissement arrivé sur la cible s'arrête.
const SEUIL_VITESSE_SUIVI_PX: f64 = 2.0;
/// Distance au sol minimale (mètres) pour qu'un déplacement hors écran recentre directement sans glisser.
const SEUIL_SAUT_M: f64 = 200.0;
const PAS_DECIMATION_PX: f32 = 1.5;
const MARGE_TEXTE_INCRUSTATION: Vec2 = Vec2::new(6.0, 3.0);

/// Interaction détectée sur la carte.
#[derive(Clone, Copy, Debug)]
pub enum ActionCarte {
    /// Clic : cherche la photo la plus proche, à `rayon_m` mètres au plus.
    Cliquer { position: LonLat, rayon_m: f64 },
    /// Clic avec un outil de mesure actif : pose un point.
    Poser(Clic),
    /// Clic droit avec un outil de mesure actif : abandonne le tracé, ou éteint l'outil.
    Abandonner,
    /// Curseur du profil en travers déplacé.
    ReglerLeProfil(Geste),
    /// Clic pour ajouter un point à la couche SIG.
    AjouterObjetSig(LonLat),
    /// Clic sur un objet de la couche SIG qui n'est pas encore sélectionné.
    SelectionnerObjetSig(usize),
}

/// Ce que la carte dessine par-dessus le fond, de bas en haut : la vue du dessus, le profil en travers, le repère de recherche, les dessins de
/// la mesure de hauteur, les mesures de la carte et le marqueur de la photo (le filaire et le masque sont dessous).
#[derive(Clone, Copy)]
pub struct Surimpressions<'a> {
    pub marqueur: Option<Marqueur>,
    pub dessins: &'a [DessinCarte],
    pub vue_du_dessus: Option<VueSurCarte>,
    pub profil: Option<SurLaCarte<'a>>,
    pub mesurage: Mesurage<'a>,
    pub route_active: Option<&'a str>,
    pub sig: Option<&'a SessionSig>,
    /// Parcelles du cadastre mises en évidence, sous le filaire.
    pub parcelles: ParcellesEnEvidence<'a>,
    /// Voile et contour sur les métropoles du département.
    pub masquer_metropoles: bool,
    /// Position de la photo ouverte, pour recentrer depuis le menu contextuel.
    pub photo_ouverte: Option<LonLat>,
}

/// Fond de carte au choix de l'utilisateur.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fond {
    /// Orthophoto avec les voies, les numéros de route, les noms, les communes et les points de repère.
    #[default]
    OrthophotoPlus,
    Orthophotos,
    PlanIgn,
}

impl Fond {
    /// Dans l'ordre du sélecteur.
    pub const TOUS: [Self; 3] = [Self::OrthophotoPlus, Self::Orthophotos, Self::PlanIgn];

    pub fn nom(self) -> &'static str {
        match self {
            Fond::PlanIgn => "Plan IGN",
            Fond::Orthophotos => "Orthophoto",
            Fond::OrthophotoPlus => "Orthophoto +",
        }
    }

    pub fn nom_officiel(self) -> &'static str {
        match self {
            Fond::PlanIgn => "Plan IGN (IGN)",
            Fond::Orthophotos => "Photographies aériennes (IGN)",
            Fond::OrthophotoPlus => "Orthophoto + (IGN)",
        }
    }

    /// Teinte moyenne du fond, posée dessous : elle se fond avec lui au bord de son emprise et pendant le chargement.
    fn teinte(self) -> Color32 {
        match self {
            Fond::PlanIgn => Color32::from_rgb(232, 232, 224),
            Fond::Orthophotos | Fond::OrthophotoPlus => Color32::from_rgb(77, 91, 63),
        }
    }
}

/// Photo affichée, telle que la carte la montre.
#[derive(Clone, Copy)]
pub struct Marqueur {
    pub position: LonLat,
    /// Cap du centre de la vue, en radians depuis le nord vers l'est.
    pub cap: f64,
    /// Champ horizontal de la vue, en radians.
    pub champ_horizontal: f64,
}

/// Dessin supplémentaire de la carte, fourni par l'appelant (la carte ne connaît rien des mesures).
#[derive(Clone, Debug, PartialEq)]
pub enum DessinCarte {
    /// Trait bleu fin entre deux positions.
    Trait { de: LonLat, vers: LonLat },
    /// Point rouge avec son texte.
    Point { position: LonLat, texte: String },
}

/// Rouge des points de mesure.
const ROUGE_MESURE: Color32 = Color32::from_rgb(0xff, 0x1f, 0x3d);

fn dessiner_supplement(peintre: &Painter, projector: &Projector, dessin: &DessinCarte) {
    match dessin {
        DessinCarte::Trait { de, vers } => {
            let points = [projeter(projector, *de), projeter(projector, *vers)];
            peintre.line_segment(points, Stroke::new(1.0, COULEUR_ACCENT));
        }
        DessinCarte::Point { position, texte } => {
            let centre = projeter(projector, *position);
            peintre.circle_filled(centre, 5.0, ROUGE_MESURE);
            peintre.circle_stroke(centre, 5.0, Stroke::new(1.5, Color32::WHITE));
            if !texte.is_empty() {
                let police = FontId::proportional(13.0);
                let rembourrage = Vec2::new(8.0, 3.0);
                let galerie = peintre.layout_no_wrap(texte.clone(), police, Color32::WHITE);
                let place = centre + Vec2::new(15.0, 0.0);
                let fond =
                    Align2::LEFT_CENTER.anchor_size(place, galerie.size() + 2.0 * rembourrage);
                barre_sombre::fond(peintre, fond);
                peintre.galley(fond.min + rembourrage, galerie, Color32::WHITE);
            }
        }
    }
}

/// État du glissement doux de la carte : cible visée et vitesse courante (degrés/s) conservée d'une photo à l'autre.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SuiviCarte {
    cible: LonLat,
    vitesse: (f64, f64),
}

/// Marqueur tel qu'il est dessiné : il glisse vers la photo affichée du même pas que la carte, au lieu d'y sauter.
#[derive(Clone, Copy)]
struct GlissementMarqueur {
    position: LonLat,
    suivi: SuiviCarte,
    /// Cap dessiné à la dernière image, en radians.
    cap: f64,
    /// Ce qui reste à tourner depuis le changement de photo, en radians. La vue tournée à la main est suivie sans retard.
    ecart_cap: f64,
}

/// Écart entre le centre courant et la cible, à l'écran et au sol.
#[derive(Clone, Copy)]
struct EcartSuivi {
    px: f32,
    metres: f64,
    seuil_saut_px: f32,
}

pub struct Carte {
    departement: &'static Departement,
    plan_ign: StyledSources,
    orthophotos: StyledSources,
    /// Côté des tuiles des deux fonds, réglé à chaque image pour qu'elles restent nettes.
    cote_tuiles: CoteTuiles,
    /// Couches d'« Orthophoto + », créées au premier affichage de ce fond, le contour du territoire étant connu.
    ortho_plus: Option<CouchesOrthoPlus>,
    client: Arc<ClientWeb>,
    cache: Option<PathBuf>,
    memoire: MapMemory,
    filaire: Filaire,
    /// Indique si le filaire Panoramax est dessiné sur la carte.
    pub afficher_filaire: bool,
    cadastre: CadastreCarte,
    /// Indique si le cadastre est dessiné sur la carte.
    pub afficher_cadastre: bool,
    /// Dernier zoom calculé pour l'ouverture.
    zoom_ouverture: Option<f64>,
    /// Vrai tant que la vue d'ouverture s'adapte à la taille de la carte.
    vue_ouverture: bool,
    repere_recherche: Option<LonLat>,
    contour_recherche: Option<Vec<Vec<LonLat>>>,
    /// Change à chaque remplacement du contour de recherche : sert de clé au cache des couches fixes.
    version_contour_recherche: u64,
    /// Filaire, masque et contours, déjà triangulés.
    couches_fixes: CacheCouches,
    /// Anneaux du territoire projetés à l'écran pour couper la ligne de cap.
    limites_territoire: CacheLimitesTerritoire,
    /// Place de la carte la dernière fois qu'elle a été dessinée, gardée quand elle est cachée : les cadrages s'en servent.
    derniere_zone: Option<Rect>,
    /// La carte est cachée (photo en plein écran).
    cachee: bool,
    /// État du glissement doux de la carte vers la photo affichée.
    suivi: Option<SuiviCarte>,
    glissement_marqueur: Option<GlissementMarqueur>,
    /// Réglage en cours d'un curseur du profil en travers.
    pub saisie_du_profil: Saisie,
    /// Raison pour laquelle le cache disque n'est pas utilisé, s'il y en a une.
    pub avertissement_cache: Option<String>,
    /// Dernier point cliqué au clic droit, pour le menu contextuel.
    menu_point: Option<PointMenu>,
    /// Hauteur occupée en bas à gauche par la barre d'échelle (0 si déplacée ou masquée).
    hauteur_echelle_gauche: f32,
}

fn tuiles(
    couche: Couche,
    cache: Option<PathBuf>,
    contexte: &Context,
    cote: &CoteTuiles,
) -> StyledSources {
    StyledSources::new(Style, contexte.clone()).with_tiled_source(
        "",
        SourceIgn::new(couche, cache, APPLICATION.agent, contexte.clone()).avec_cote(cote.clone()),
    )
}

/// Fond de carte dont le côté des tuiles est réglé au moment du dessin : la molette a pu changer le zoom depuis le début
/// de l'image.
struct FondNet<'a> {
    sources: &'a mut StyledSources,
    cote: &'a CoteTuiles,
    pixels_par_point: f32,
}

impl Layer for FondNet<'_> {
    fn draw(&mut self, toile: &mut Canvas, projector: &Projector) {
        let taille = projector.map_rect().size();
        self.cote
            .regler(projector.zoom(), self.pixels_par_point, taille);
        self.sources.draw(toile, projector);
    }
}

fn sources_plan_ign(
    departement: &Departement,
    cache: Option<PathBuf>,
    contexte: &Context,
    cote: &CoteTuiles,
) -> StyledSources {
    tuiles(
        Couche {
            nom: "GEOGRAPHICALGRIDSYSTEMS.PLANIGNV2",
            mime: "image/png",
            extension: "png",
            zoom_min: 0,
            // Au-delà du zoom 17, le Plan IGN masque les voies : on agrandit z17.
            zoom_max: 17,
            surimpression: false,
            emprise: Some(departement.emprise.elargie(MARGE_FONDS_KM)),
        },
        cache,
        contexte,
        cote,
    )
}

fn sources_orthophotos(
    departement: &Departement,
    cache: Option<PathBuf>,
    contexte: &Context,
    cote: &CoteTuiles,
) -> StyledSources {
    tuiles(
        Couche {
            nom: "ORTHOIMAGERY.ORTHOPHOTOS",
            mime: "image/jpeg",
            extension: "jpg",
            zoom_min: 0,
            zoom_max: 19,
            surimpression: false,
            emprise: Some(departement.emprise.elargie(MARGE_FONDS_KM)),
        },
        cache,
        contexte,
        cote,
    )
}

/// Largeur et hauteur d'une emprise au zoom 0 (projection Web Mercator), en points d'écran.
fn taille_au_zoom_0(emprise: EmpriseWgs84) -> (f64, f64) {
    let y = |lat: f64| lat.to_radians().tan().asinh() / std::f64::consts::TAU;
    (
        COTE_TUILE * (emprise.lon_max - emprise.lon_min) / 360.0,
        COTE_TUILE * (y(emprise.lat_max) - y(emprise.lat_min)),
    )
}

/// Zoom d'ouverture pour une carte de `taille` : le département entier, aussi grand que possible.
fn zoom_ouverture(taille: Vec2, emprise: EmpriseWgs84) -> f64 {
    let (largeur, hauteur) = taille_au_zoom_0(emprise);
    let utile = (taille - Vec2::splat(2.0 * MARGE_OUVERTURE)).max(Vec2::splat(1.0));
    (f64::from(utile.x) / largeur)
        .min(f64::from(utile.y) / hauteur)
        .log2()
}

/// Zoom le plus fort de la carte (limite de `walkers`) : à 47° de latitude, environ 0,3 cm par point d'écran.
const ZOOM_MAX_CARTE: f64 = 26.0;

/// Zoom où `metres` mètres occupent `points` points d'écran, à la latitude donnée.
fn zoom_pour_metres(latitude: f64, metres: f64, points: f64) -> f64 {
    let metres_par_point_au_zoom_0 = metres_par_point(latitude, 0.0);
    (metres_par_point_au_zoom_0 * points / metres)
        .log2()
        .min(ZOOM_MAX_CARTE)
}

/// Mètres représentés par un point d'écran, à la latitude donnée, au zoom donné.
fn metres_par_point(latitude: f64, zoom: f64) -> f64 {
    CIRCONFERENCE_TERRE_M * latitude.to_radians().cos() / (COTE_TUILE * 2.0_f64.powf(zoom))
}

/// Rayon de recherche d'un clic, en mètres : environ [`RAYON_CLIC_PX`] points d'écran, borné.
fn rayon_de_clic(latitude: f64, zoom: f64) -> f64 {
    (RAYON_CLIC_PX * metres_par_point(latitude, zoom)).clamp(RAYON_CLIC_MIN_M, RAYON_CLIC_MAX_M)
}

pub fn projeter(projector: &Projector, p: LonLat) -> Pos2 {
    projector.project(lon_lat(p.lon, p.lat)).to_pos2()
}

fn terre(projector: &Projector, p: Pos2) -> LonLat {
    let position = projector.unproject(p.to_vec2());
    LonLat {
        lon: position.x(),
        lat: position.y(),
    }
}

/// Le pointeur est sur autre chose que la carte : la barre flottante, un menu, le requêteur. Un clic ne vise pas la carte.
fn pointeur_hors_de_la_carte(contexte: &Context) -> bool {
    contexte
        .pointer_interact_pos()
        .and_then(|position| contexte.layer_id_at(position))
        .is_some_and(|couche| couche.order != Order::Background)
}

/// Action du clic sur la carte : chercher une photo, ou, avec un outil de mesure, poser un point ou abandonner le tracé.
fn action_du_clic(
    reponse: &Response,
    projector: &Projector,
    zoom: f64,
    mesurage: &Mesurage,
    sig: Option<&SessionSig>,
) -> Option<ActionCarte> {
    if appui_de_fermeture::en_cours(&reponse.ctx, Surface::Carte) {
        return None;
    }
    if mesurage.outil.is_some() && reponse.clicked_by(PointerButton::Secondary) {
        return Some(ActionCarte::Abandonner);
    }
    if !reponse.clicked_by(PointerButton::Primary) {
        return None;
    }
    let pointeur = reponse.interact_pointer_pos()?;
    let position = terre(projector, pointeur);
    if sig.is_some_and(SessionSig::ajout_sur_carte_actif) {
        return Some(ActionCarte::AjouterObjetSig(position));
    }
    if mesurage.outil.is_none() {
        if let Some(index) = sig.and_then(|sig| sig.objet_a_selectionner(projector, pointeur)) {
            return Some(ActionCarte::SelectionnerObjetSig(index));
        }
        return Some(ActionCarte::Cliquer {
            position,
            rayon_m: rayon_de_clic(position.lat, zoom),
        });
    }
    let sur_premier_sommet = mesurage.outil == Some(Outil::Surface)
        && mesurage.trace.len() >= 3
        && mesurage.trace.first().is_some_and(|&premier| {
            projeter(projector, premier).distance(pointeur) <= RAYON_FERMETURE_PX
        });
    Some(ActionCarte::Poser(Clic {
        position,
        double: reponse.double_clicked_by(PointerButton::Primary),
        sur_premier_sommet,
    }))
}

/// Vue du dessus : l'image texturée, posée sur ses quatre coins (quadrilatère : sur 30 m, l'écart à la projection Web
/// Mercator exacte est bien inférieur au millimètre).
fn dessiner_vue_du_dessus(peintre: &Painter, projector: &Projector, vue: VueSurCarte) {
    let mut maillage = Mesh::with_texture(vue.texture);
    // Coins dans l'ordre : haut-gauche, haut-droite, bas-droite, bas-gauche de l'image
    let coins_de_l_image = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for (coin, (u, v)) in vue.coins.into_iter().zip(coins_de_l_image) {
        maillage.vertices.push(Vertex {
            pos: projeter(projector, coin),
            uv: Pos2::new(u, v),
            color: Color32::WHITE,
        });
    }
    maillage.indices = vec![0, 1, 2, 0, 2, 3];
    peintre.add(Shape::mesh(maillage));
}

/// Contour du cône de vue : le centre, puis l'arc de cercle de cap − demi-champ à cap + demi-champ (`cap` depuis le
/// nord vers l'est, le nord étant en haut de l'écran).
fn contour_du_cone(centre: Pos2, cap: f64, champ_horizontal: f64) -> Vec<Pos2> {
    let mut points = vec![centre];
    for i in 0..=SEGMENTS_CONE {
        let angle =
            cap - champ_horizontal / 2.0 + champ_horizontal * i as f64 / SEGMENTS_CONE as f64;
        points.push(centre + RAYON_CONE * Vec2::new(angle.sin() as f32, -angle.cos() as f32));
    }
    points
}

/// Bout de la ligne de cap, qui suit le centre de la vue jusqu'au-delà du bord de la carte, comme dans `web-measures`.
fn bout_de_la_ligne_de_cap(centre: Pos2, cap: f64, zone: Rect) -> Pos2 {
    centre + zone.size().length() * Vec2::new(cap.sin() as f32, -cap.cos() as f32)
}

/// Part de `depuis`-`vers` parcourue avant de couper `a`-`b` ; `None` s'ils ne se coupent pas.
fn part_avant_de_couper(depuis: Pos2, vers: Pos2, a: Pos2, b: Pos2) -> Option<f32> {
    let (ligne, cote, ecart) = (vers - depuis, b - a, a - depuis);
    let produit =
        |u: Vec2, v: Vec2| f64::from(u.x) * f64::from(v.y) - f64::from(u.y) * f64::from(v.x);
    let denominateur = produit(ligne, cote);
    let part = produit(ecart, cote) / denominateur;
    let sur_le_cote = produit(ecart, ligne) / denominateur;
    // Parallèles : les parts ne sont pas des nombres finis, donc dans aucun intervalle.
    ((0.0..=1.0).contains(&part) && (0.0..=1.0).contains(&sur_le_cote)).then_some(part as f32)
}

/// Début de la ligne de cap, sur l'arc du cône ; `None` si la ligne s'arrête avant.
fn depart_de_la_ligne_de_cap(centre: Pos2, bout: Pos2) -> Option<Pos2> {
    let ligne = bout - centre;
    (ligne.length() > RAYON_CONE).then(|| centre + RAYON_CONE * ligne.normalized())
}

/// `bout` ramené à la première limite que la ligne de cap rencontre ; `anneaux` : limites à l'écran.
fn arreter_aux_limites(centre: Pos2, bout: Pos2, anneaux: &[Vec<Pos2>]) -> Pos2 {
    let part = anneaux
        .iter()
        .flat_map(|anneau| anneau.iter().zip(anneau.iter().cycle().skip(1)))
        .filter_map(|(&a, &b)| part_avant_de_couper(centre, bout, a, b))
        .fold(1.0, f32::min);
    centre + part * (bout - centre)
}

/// Trait blanc cerné de sombre.
fn dessiner_trait_cerne(peintre: &Painter, points: Vec<Pos2>, epaisseur: f32) {
    let cerne = Stroke::new(epaisseur + 2.0 * DEBORD_CERNE, CERNE);
    peintre.add(Shape::line(points.clone(), cerne));
    peintre.add(Shape::line(points, Stroke::new(epaisseur, Color32::WHITE)));
}

/// Anneaux du territoire projetés et décimés à l'écran, gardés tant que le contour et la vue ne bougent pas.
#[derive(Default)]
struct CacheLimitesTerritoire {
    cle: Option<(u64, VueCarte)>,
    limites: Vec<Vec<Pos2>>,
}

impl CacheLimitesTerritoire {
    fn obtenir(
        &mut self,
        territoire: &Territoire,
        vue: &VueCarte,
        projector: &Projector,
    ) -> &[Vec<Pos2>] {
        let version = territoire.version();
        let meme_cle = self
            .cle
            .as_ref()
            .is_some_and(|(v, ancienne)| *v == version && ancienne == vue);
        if !meme_cle {
            self.limites = territoire
                .contour()
                .iter()
                .flat_map(|contour| contour.anneaux.iter().chain(&contour.enclaves))
                .map(|anneau| anneau_a_l_ecran(projector, anneau))
                .collect();
            self.cle = Some((version, vue.clone()));
        }
        &self.limites
    }
}

/// Cône de vue de la photo, et ligne de cap depuis l'arc du cône. La ligne ne sort pas du département.
fn dessiner_visee(
    peintre: &Painter,
    projector: &Projector,
    marqueur: Marqueur,
    territoire: &Territoire,
    vue: &VueCarte,
    cache_limites: &mut CacheLimitesTerritoire,
) {
    let centre = projeter(projector, marqueur.position);
    if territoire.contient(marqueur.position) {
        let limites = cache_limites.obtenir(territoire, vue, projector);
        let bord = bout_de_la_ligne_de_cap(centre, marqueur.cap, peintre.clip_rect());
        let bout = arreter_aux_limites(centre, bord, limites);
        if let Some(depart) = depart_de_la_ligne_de_cap(centre, bout) {
            dessiner_trait_cerne(peintre, vec![depart, bout], 1.8);
        }
    }
    let mut contour = contour_du_cone(centre, marqueur.cap, marqueur.champ_horizontal);
    peintre.add(Shape::convex_polygon(
        contour.clone(),
        VOILE_CONE,
        Stroke::NONE,
    ));
    contour.push(centre);
    dessiner_trait_cerne(peintre, contour, 2.0);
}

/// Appareil photo à la place de la photo affichée : sa forme ne se confond pas avec les points ronds de la couche SIG.
fn dessiner_appareil_photo(peintre: &Painter, projector: &Projector, position: LonLat) {
    let centre = projeter(projector, position);
    let boitier = Rect::from_center_size(centre, BOITIER);
    let viseur = Rect::from_center_size(boitier.center_top(), VISEUR);
    for (debord, couleur) in [(DEBORD_CERNE_APPAREIL, CERNE), (0.0, Color32::WHITE)] {
        peintre.rect_filled(boitier.expand(debord), 3.0 + debord, couleur);
        peintre.rect_filled(viseur.expand(debord), 1.0 + debord, couleur);
    }
    peintre.circle_filled(centre, 5.4, CERNE.to_opaque());
    peintre.circle_filled(centre, 2.7, Color32::WHITE);
}

/// Zoom à partir duquel le contour des métropoles est dessiné (comme dans Trajecta).
const ZOOM_CONTOUR_METROPOLE: f64 = 7.0;

/// Anneau à l'écran, sans les sommets à moins de [`PAS_DECIMATION_PX`] du précédent.
fn anneau_a_l_ecran(projector: &Projector, anneau: &[LonLat]) -> Vec<Pos2> {
    let mut points: Vec<Pos2> = Vec::with_capacity(anneau.len());
    for &sommet in anneau {
        let position = projeter(projector, sommet);
        if points
            .last()
            .is_none_or(|precedent| precedent.distance(position) >= PAS_DECIMATION_PX)
        {
            points.push(position);
        }
    }
    points
}

/// Formes de chaque anneau avec les deux traits donnés (le premier dessous : liseré).
fn formes_anneaux(
    projector: &Projector,
    anneaux: &[Vec<LonLat>],
    traits: [Stroke; 2],
) -> Vec<Shape> {
    let mut formes = Vec::new();
    for anneau in anneaux {
        let points = anneau_a_l_ecran(projector, anneau);
        for trait_ in traits {
            formes.push(contour_ferme(points.clone(), trait_));
        }
    }
    formes
}

/// Maillage du masque, projeté à l'écran et teinté de `voile`.
fn maillage_voile(projector: &Projector, masque: &MasqueMaillage, voile: Color32) -> Shape {
    Shape::mesh(Mesh {
        vertices: masque
            .sommets
            .iter()
            .map(|&sommet| Vertex {
                pos: projeter(projector, sommet),
                uv: Pos2::ZERO,
                color: voile,
            })
            .collect(),
        indices: masque.indices.clone(),
        ..Mesh::default()
    })
}

/// Voiles sur les métropoles (léger, si demandé) puis hors du département et sur ses enclaves (fort), avec leurs
/// contours : celui des métropoles (dès le zoom [`ZOOM_CONTOUR_METROPOLE`]) est assombri là où elles débordent du
/// département. Couleurs et épaisseurs de Trajecta, un peu plus fines pour les métropoles.
fn formes_masque(
    projector: &Projector,
    contour: &Contour,
    zoom: f64,
    masquer_metropoles: bool,
) -> Vec<Shape> {
    let voile_fort = Color32::from_rgba_unmultiplied(0x1f, 0x1f, 0x1f, 200);
    let mut formes = Vec::new();
    if masquer_metropoles {
        formes.push(maillage_voile(
            projector,
            &contour.masque_metropoles,
            Color32::from_rgba_unmultiplied(0x1f, 0x1f, 0x1f, 100),
        ));
        if zoom >= ZOOM_CONTOUR_METROPOLE {
            formes.extend(formes_anneaux(
                projector,
                &contour.metropoles,
                [
                    Stroke::new(4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 153)),
                    Stroke::new(2.0, Color32::from_rgba_unmultiplied(0x00, 0x82, 0xc5, 217)),
                ],
            ));
        }
    }
    formes.push(maillage_voile(projector, &contour.masque, voile_fort));
    formes.push(maillage_voile(
        projector,
        &contour.masque_enclaves,
        voile_fort,
    ));
    for anneaux in [&contour.anneaux, &contour.enclaves] {
        formes.extend(formes_anneaux(
            projector,
            anneaux,
            [
                Stroke::new(5.0, Color32::from_rgba_unmultiplied(255, 255, 255, 153)),
                Stroke::new(3.0, Color32::from_rgba_unmultiplied(0x00, 0x82, 0xc5, 217)),
            ],
        ));
    }
    formes
}

/// Couches fixes au-dessus des voies d'« Orthophoto + », dans l'ordre de superposition : filaire, masque et contour du territoire, contour de recherche.
fn formes_couches_fixes(
    filaire: Option<&Filaire>,
    masque: Option<Vec<Shape>>,
    contour_recherche: Option<&Vec<Vec<LonLat>>>,
    projector: &Projector,
    zone: Rect,
    decoupe: Rect,
    zoom: f64,
) -> Vec<FormesDecoupees> {
    let mut groupes = filaire
        .map(|f| f.formes(projector, zone, decoupe, zoom))
        .unwrap_or_default();
    if let Some(formes) = masque {
        groupes.push(FormesDecoupees { decoupe, formes });
    }
    if let Some(anneaux) = contour_recherche {
        groupes.push(FormesDecoupees {
            decoupe,
            formes: formes_anneaux(
                projector,
                anneaux,
                [
                    Stroke::new(4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 204)),
                    Stroke::new(2.0, Color32::from_rgb(0x39, 0x49, 0xab)),
                ],
            ),
        });
    }
    groupes
}

fn afficher_attribution(ui: &Ui, zone: Rect, texte: &str) -> Rect {
    let peintre = ui.painter();
    let encre = barre_sombre::encre(true);
    let police = TextStyle::Small.resolve(ui.style());
    let texte = peintre.layout_no_wrap(texte.to_owned(), police, encre);
    let rectangle = Align2::RIGHT_BOTTOM.anchor_size(
        zone.right_bottom() - Vec2::splat(barre_sombre::MARGE),
        texte.size() + 2.0 * MARGE_TEXTE_INCRUSTATION,
    );
    barre_sombre::fond(peintre, rectangle);
    peintre.galley(rectangle.min + MARGE_TEXTE_INCRUSTATION, texte, encre);
    rectangle
}

impl Carte {
    pub fn new(
        contexte: &Context,
        client: Arc<ClientWeb>,
        api: ApiPanoramax,
        filtre: FiltrePhotos,
        departement: &'static Departement,
    ) -> Self {
        let (cache, avertissement_cache) = match dossier_cache(APPLICATION, "tuiles") {
            Ok(dossier) => (Some(dossier), None),
            Err(raison) => (None, Some(format!("Cache disque désactivé : {raison}."))),
        };
        let cote = CoteTuiles::default();
        Self {
            departement,
            plan_ign: sources_plan_ign(departement, cache.clone(), contexte, &cote),
            orthophotos: sources_orthophotos(departement, cache.clone(), contexte, &cote),
            cote_tuiles: cote,
            ortho_plus: None,
            client: Arc::clone(&client),
            cache,
            memoire: MapMemory::default(),
            filaire: Filaire::new(Arc::clone(&client), contexte.clone(), api, filtre),
            afficher_filaire: true,
            cadastre: CadastreCarte::new(client, contexte.clone()),
            afficher_cadastre: false,
            zoom_ouverture: None,
            vue_ouverture: true,
            repere_recherche: None,
            contour_recherche: None,
            version_contour_recherche: 0,
            couches_fixes: CacheCouches::default(),
            limites_territoire: CacheLimitesTerritoire::default(),
            derniere_zone: None,
            cachee: false,
            suivi: None,
            glissement_marqueur: None,
            saisie_du_profil: Saisie::default(),
            avertissement_cache,
            menu_point: None,
            hauteur_echelle_gauche: 0.0,
        }
    }

    /// Repart sur un autre département : ses fonds, sa vue d'ouverture, et rien de ce qui a été cherché dans l'ancien.
    pub fn changer_departement(&mut self, contexte: &Context, departement: &'static Departement) {
        self.departement = departement;
        self.recreer_les_fonds(contexte);
        self.definir_repere_recherche(None, None);
        self.limites_territoire = CacheLimitesTerritoire::default();
        self.memoire = MapMemory::default();
        self.vue_ouverture = true;
        self.zoom_ouverture = None;
        self.suivi = None;
    }

    /// Le filaire et le cadastre ne demandent plus rien hors de `territoire`.
    pub fn limiter_au_territoire(&self, territoire: Arc<FiltreTerritoire>) {
        self.filaire.limiter_a(Arc::clone(&territoire));
        self.cadastre.limiter_a(territoire);
    }

    fn recreer_les_fonds(&mut self, contexte: &Context) {
        let (departement, cote) = (self.departement, &self.cote_tuiles);
        self.plan_ign = sources_plan_ign(departement, self.cache.clone(), contexte, cote);
        self.orthophotos = sources_orthophotos(departement, self.cache.clone(), contexte, cote);
        self.ortho_plus = None;
    }

    /// Centre du département : là où la carte s'ouvre.
    fn depart(&self) -> Position {
        let centre = self.departement.emprise.centre();
        lon_lat(centre.lon, centre.lat)
    }

    /// Cadre le département tant que l'utilisateur n'a ni déplacé la carte ni zoomé (la fenêtre prend sa taille
    /// définitive après les premières images).
    fn ajuster_vue_ouverture(&mut self, taille: Vec2) {
        let intacte = self.memoire.detached().is_none()
            && self
                .zoom_ouverture
                .is_none_or(|zoom| zoom == self.memoire.zoom());
        self.vue_ouverture &= intacte;
        let zoom = zoom_ouverture(taille, self.departement.emprise);
        if self.vue_ouverture && self.memoire.set_zoom(zoom).is_ok() {
            self.zoom_ouverture = Some(self.memoire.zoom());
        }
    }

    /// Position et zoom actuels de la carte.
    pub fn vue_actuelle(&self) -> (LonLat, f64) {
        let pos = self.memoire.detached().unwrap_or_else(|| self.depart());
        (
            LonLat {
                lon: pos.x(),
                lat: pos.y(),
            },
            self.memoire.zoom(),
        )
    }

    /// Vrai tant que des tuiles du fond affiché, du filaire, du cadastre ou d'« Orthophoto + » sont en cours de chargement.
    pub fn en_cours(&mut self, fond: Fond) -> bool {
        // Sur tous les fonds : la route surlignée vient aussi d'« Orthophoto + ».
        let ortho_plus = self
            .ortho_plus
            .as_ref()
            .is_some_and(CouchesOrthoPlus::en_cours);
        self.en_cours_avec(fond, ortho_plus)
    }

    /// `ortho_plus` : des données d'« Orthophoto + » sont en cours de chargement.
    fn en_cours_avec(&mut self, fond: Fond, ortho_plus: bool) -> bool {
        let fond_en_cours = match fond {
            Fond::PlanIgn => self.plan_ign.stats().in_progress > 0,
            Fond::Orthophotos | Fond::OrthophotoPlus => self.orthophotos.stats().in_progress > 0,
        };
        fond_en_cours
            || (self.afficher_filaire && self.filaire.en_cours())
            || (self.afficher_cadastre && self.cadastre.en_cours())
            || ortho_plus
    }

    /// Projette une position WGS 84 à l'écran dans la dernière zone connue de la carte.
    pub fn projet_ecran(&self, position: LonLat) -> Option<Pos2> {
        let zone = self.derniere_zone?;
        let projector = Projector::new(zone, &MercatorProjection, &self.memoire, self.depart());
        Some(projeter(&projector, position))
    }

    /// Centre la carte à `zoom` de façon à placer `position` à `decalage_px` du centre de la carte.
    pub fn centrer_avec_decalage(&mut self, position: LonLat, zoom: f64, decalage_px: (f32, f32)) {
        self.centrer_sur(position, zoom);
        let Some(zone) = self.derniere_zone else {
            return;
        };
        let projector = Projector::new(zone, &MercatorProjection, &self.memoire, self.depart());
        let centre_voulu = zone.center() - Vec2::new(decalage_px.0, decalage_px.1);
        let geo = terre(&projector, centre_voulu);
        self.centrer_sur(geo, zoom);
    }

    pub fn centrer_sur(&mut self, position: LonLat, zoom: f64) {
        self.suivi = None;
        self.memoire.center_at(lon_lat(position.lon, position.lat));
        let _ = self.memoire.set_zoom(zoom);
    }

    /// Centre la carte sur `position`, au zoom où `metres` mètres tiennent dans le plus petit côté de la carte.
    pub fn centrer_sur_largeur(&mut self, position: LonLat, metres: f64) {
        let Some(zone) = self.derniere_zone else {
            return;
        };
        let points = f64::from(zone.width().min(zone.height()));
        self.centrer_sur(position, zoom_pour_metres(position.lat, metres, points));
    }

    /// Met à jour l'instance Panoramax et le filtre appliqués au filaire.
    pub fn reconfigurer_filaire(&mut self, api: ApiPanoramax, filtre: FiltrePhotos) {
        self.filaire.reconfigurer(api, filtre);
    }

    /// Cadre la carte sur une emprise WGS 84 (avec marge), en plafonnant au zoom 19.
    pub fn cadrer_emprise(&mut self, emprise: EmpriseWgs84) {
        let centre = LonLat {
            lon: (emprise.lon_min + emprise.lon_max) * 0.5,
            lat: (emprise.lat_min + emprise.lat_max) * 0.5,
        };
        let Some(zone) = self.derniere_zone else {
            self.centrer_sur(centre, 15.0);
            return;
        };
        let metres_par_degre = 111_320.0;
        let largeur_m = ((emprise.lon_max - emprise.lon_min).abs()
            * centre.lat.to_radians().cos()
            * metres_par_degre)
            .max(20.0);
        let hauteur_m = ((emprise.lat_max - emprise.lat_min).abs() * metres_par_degre).max(20.0);
        let points_x = f64::from((zone.width() - 80.0).max(60.0));
        let points_y = f64::from((zone.height() - 80.0).max(60.0));
        let zoom = zoom_pour_metres(centre.lat, largeur_m, points_x)
            .min(zoom_pour_metres(centre.lat, hauteur_m, points_y))
            .min(19.0);
        self.centrer_sur(centre, zoom);
    }

    /// Suit la photo affichée dès que ses voisines se voient sur la carte. De plus loin, la carte reste en place et
    /// seul le repère avance, sauf s'il sort de la partie visible.
    pub fn suivre_la_photo(&mut self, position: LonLat) {
        let cadrage_a_venir = self.vue_ouverture
            && self.zoom_ouverture.is_none()
            && self.memoire.detached().is_none();
        if cadrage_a_venir {
            return;
        }
        let visible = self
            .derniere_zone
            .zip(self.projet_ecran(position))
            .is_some_and(|(zone, point)| zone.contains(point));
        if !visible || self.memoire.zoom() >= ZOOM_MIN_POINTS {
            self.suivre(position);
        }
    }

    /// Fait glisser doucement la carte pour centrer `position` au milieu (recentrage direct seulement sur un grand saut).
    pub fn suivre(&mut self, position: LonLat) {
        let vitesse = self.suivi.map_or((0.0, 0.0), |s| s.vitesse);
        self.suivi = Some(SuiviCarte {
            cible: position,
            vitesse,
        });
    }

    /// Recentre sur `position` ; si le zoom actuel est en dessous du filaire détaillé, rapproche à zoom 17.
    pub fn recentrer_sur(&mut self, position: LonLat) {
        if self.memoire.zoom() < ZOOM_MIN_POINTS {
            self.centrer_sur(position, 17.0);
        } else {
            self.suivre(position);
        }
    }

    /// Hauteur réservée en bas à gauche par la barre d'échelle, pour y poser `etat_carte` au-dessus.
    pub fn hauteur_echelle_gauche(&self) -> f32 {
        self.hauteur_echelle_gauche
    }

    /// Fait avancer d'une image le glissement doux vers `suivi.cible`, ou se pose sur la cible si l'écart est
    /// négligeable ou sur un grand saut hors écran au-delà de 200 m.
    fn avancer_suivi(&mut self, ui: &Ui, depart: Position) {
        let Some(suivi) = self.suivi else {
            return;
        };
        let Some(zone) = self.derniere_zone else {
            self.memoire
                .center_at(lon_lat(suivi.cible.lon, suivi.cible.lat));
            self.suivi = None;
            return;
        };
        let position_courante = self.memoire.detached().unwrap_or(depart);
        let courant = LonLat {
            lon: position_courante.x(),
            lat: position_courante.y(),
        };
        let dt = f64::from(ui.input(|i| i.stable_dt));
        let (prochain, vitesse, termine) = self.glisser(courant, suivi, zone, depart, dt);
        self.memoire.center_at(lon_lat(prochain.lon, prochain.lat));
        if termine {
            self.suivi = None;
        } else {
            self.suivi = Some(SuiviCarte {
                cible: suivi.cible,
                vitesse,
            });
            ui.ctx().request_repaint();
        }
    }

    /// Une image du glissement doux de `courant` vers `suivi.cible`, dans `zone` ; même retour qu'[`etape_suivi`].
    fn glisser(
        &self,
        courant: LonLat,
        suivi: SuiviCarte,
        zone: Rect,
        depart: Position,
        dt: f64,
    ) -> (LonLat, (f64, f64), bool) {
        let zoom = self.memoire.zoom();
        let projector = Projector::new(zone, &MercatorProjection, &self.memoire, depart);
        let ecart_px = projeter(&projector, suivi.cible).distance(projeter(&projector, courant));
        let ecart = EcartSuivi {
            px: ecart_px,
            metres: f64::from(ecart_px) * metres_par_point(suivi.cible.lat, zoom),
            seuil_saut_px: zone.width().max(zone.height()),
        };
        let echelle = COTE_TUILE * 2.0_f64.powf(zoom);
        let vx_px = suivi.vitesse.0 / 360.0 * echelle;
        let vy_px =
            suivi.vitesse.1 / (360.0 * suivi.cible.lat.to_radians().cos().max(1e-6)) * echelle;
        etape_suivi(courant, suivi, ecart, vx_px.hypot(vy_px), zoom, dt)
    }

    /// Marqueur à dessiner à cette image : au changement de photo, il rejoint `voulu` du même pas que la carte. Placé
    /// d'un coup, il bondirait en avant puis reviendrait au centre avec elle.
    fn avancer_marqueur(
        &mut self,
        ui: &Ui,
        depart: Position,
        voulu: Option<Marqueur>,
    ) -> Option<Marqueur> {
        let (Some(voulu), Some(zone)) = (voulu, self.derniere_zone) else {
            self.glissement_marqueur = None;
            return voulu;
        };
        let mut glissement = self.glissement_marqueur.unwrap_or(GlissementMarqueur {
            position: voulu.position,
            suivi: SuiviCarte {
                cible: voulu.position,
                vitesse: (0.0, 0.0),
            },
            cap: voulu.cap,
            ecart_cap: 0.0,
        });
        if glissement.suivi.cible != voulu.position {
            glissement.suivi.cible = voulu.position;
            glissement.ecart_cap = normaliser_angle(glissement.cap - voulu.cap);
        }
        let dt = f64::from(ui.input(|i| i.stable_dt));
        let (position, vitesse, termine) =
            self.glisser(glissement.position, glissement.suivi, zone, depart, dt);
        glissement.position = position;
        glissement.suivi.vitesse = vitesse;
        if termine {
            glissement.ecart_cap = 0.0;
        } else {
            let omega = 2.0 / constante_suivi(self.memoire.zoom());
            glissement.ecart_cap *= (-omega * dt.clamp(0.0, DT_MAX_SUIVI_S)).exp();
            ui.ctx().request_repaint();
        }
        glissement.cap = voulu.cap + glissement.ecart_cap;
        self.glissement_marqueur = Some(glissement);
        Some(Marqueur {
            position,
            cap: glissement.cap,
            ..voulu
        })
    }

    pub fn definir_repere_recherche(
        &mut self,
        point: Option<LonLat>,
        contour: Option<Vec<Vec<LonLat>>>,
    ) {
        self.repere_recherche = point;
        self.contour_recherche = contour;
        self.version_contour_recherche += 1;
    }

    pub fn definir_point_recherche(&mut self, point: Option<LonLat>) {
        self.repere_recherche = point;
    }

    pub fn derniere_zone(&self) -> Option<Rect> {
        self.derniere_zone
    }

    /// Place de la carte à l'écran ; `None` si elle est cachée.
    pub fn zone_visible(&self) -> Option<Rect> {
        self.derniere_zone.filter(|_| !self.cachee)
    }

    /// À appeler à chaque image où la carte n'est pas dessinée.
    pub fn noter_cachee(&mut self) {
        self.cachee = true;
    }

    /// Vrai si la dernière image a réutilisé les couches fixes en cache (pour le chronomètre).
    pub fn couches_fixes_reutilisees(&self) -> bool {
        self.couches_fixes.reutilises()
    }

    /// Vrai si le serveur Panoramax ne fournit plus le filaire (quand il est affiché).
    pub fn filaire_en_panne(&self) -> bool {
        self.afficher_filaire && self.filaire.en_panne()
    }

    /// Vrai si l'IGN ne fournit plus le cadastre (quand il est affiché).
    pub fn cadastre_en_panne(&self) -> bool {
        self.afficher_cadastre && self.cadastre.en_panne(self.memoire.zoom())
    }

    /// Recrée les sources de tuiles et vide le filaire et le cadastre, après le vidage du cache disque.
    pub fn reinitialiser_tuiles(&mut self, contexte: &Context) {
        self.recreer_les_fonds(contexte);
        self.filaire.reinitialiser();
        self.cadastre.reinitialiser();
    }

    /// Affiche la carte sur le fond choisi ; retourne le clic éventuel.
    pub fn afficher(
        &mut self,
        ui: &mut Ui,
        fond: Fond,
        territoire: &Territoire,
        surimpressions: Surimpressions,
    ) -> Option<ActionCarte> {
        let Surimpressions {
            marqueur,
            dessins,
            vue_du_dessus,
            profil,
            mesurage,
            route_active,
            sig,
            parcelles,
            masquer_metropoles,
            photo_ouverte,
        } = surimpressions;
        appui_de_fermeture::suivre(ui.ctx(), Surface::Carte, false);
        let route_active = route_active.map(str::trim).filter(|r| !r.is_empty());
        self.ajuster_vue_ouverture(ui.available_size());
        let depart = self.depart();
        self.avancer_suivi(ui, depart);
        let marqueur = self.avancer_marqueur(ui, depart, marqueur);
        let reglage = self.regler_le_profil(ui, depart, profil, &mesurage);
        // Un curseur du profil sous le pointeur : la carte ne glisse ni ne zoome
        let curseur_actif = self.saisie_du_profil.active();
        let besoin_ortho_plus = fond == Fond::OrthophotoPlus || route_active.is_some();
        if besoin_ortho_plus && self.ortho_plus.is_none() && territoire.contour().is_some() {
            self.ortho_plus = Some(CouchesOrthoPlus::new(
                Arc::clone(&self.client),
                ui.ctx().clone(),
                territoire.filtre(),
                self.departement.code,
            ));
        }
        let ortho_plus = self.ortho_plus.as_ref().filter(|_| besoin_ortho_plus);
        let zoom_avant = self.memoire.zoom();
        let sources = match fond {
            Fond::PlanIgn => &mut self.plan_ign,
            Fond::Orthophotos | Fond::OrthophotoPlus => &mut self.orthophotos,
        };
        let attribution = sources
            .attributions()
            .first()
            .map_or("", |a| a.text)
            .to_owned();
        let carte = Map::new(None, &mut self.memoire, depart);
        let fond_net = FondNet {
            sources,
            cote: &self.cote_tuiles,
            pixels_par_point: ui.pixels_per_point(),
        };
        let carte = avec_gestes(carte, curseur_actif.is_none()).with_layer(fond_net, 1.0);
        let cadastre = self.afficher_cadastre.then_some(&self.cadastre);
        let (
            filaire,
            afficher_filaire,
            repere,
            contour_recherche,
            couches_fixes,
            limites_territoire,
            version_contour,
        ) = (
            &self.filaire,
            self.afficher_filaire,
            self.repere_recherche,
            &self.contour_recherche,
            &mut self.couches_fixes,
            &mut self.limites_territoire,
            self.version_contour_recherche,
        );
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0.0, fond.teinte());
        let reponse = carte.show(ui, |ui, reponse, projector, _| {
            // Map::show a déjà appliqué la molette et construit projector avec le nouveau zoom.
            let zoom = projector.zoom();
            // Découpé à la carte : la découpe du panneau couvre aussi la boîte d'informations, en dessous.
            let peintre = &ui.painter().with_clip_rect(reponse.rect);
            let (zone, decoupe) = (reponse.rect, peintre.clip_rect());
            if afficher_filaire {
                filaire.demander_visibles(projector, zone, zoom);
            }
            if let Some(cadastre) = cadastre {
                cadastre.demander_visibles(projector, zone, zoom);
            }
            let vue_ortho_plus = VueOrthoPlus {
                projector,
                zone,
                zoom,
                emprise: &EmpriseLibre::default(),
            };
            if let Some(couches) = ortho_plus {
                if fond == Fond::OrthophotoPlus {
                    couches.demander_visibles(&vue_ortho_plus);
                } else {
                    couches.demander_routes(&vue_ortho_plus);
                }
            }
            let vue = VueCarte::new(projector, zone, decoupe, zoom);
            let cle = CleCouches {
                vue: vue.clone(),
                ecran: Ecran::du_contexte(ui.ctx()),
                donnees: Donnees {
                    version_filaire: afficher_filaire.then(|| filaire.version()),
                    version_cadastre: cadastre.map(CadastreCarte::version),
                    version_parcelles: parcelles.version,
                    version_territoire: territoire.version(),
                    metropoles_masquees: masquer_metropoles,
                    fond_ortho_plus: fond == Fond::OrthophotoPlus,
                    version_ortho_plus: ortho_plus.map(CouchesOrthoPlus::version),
                    version_contour_recherche: version_contour,
                    route_active,
                },
            };
            let maillages = couches_fixes.obtenir(cle, || {
                let voies = ortho_plus
                    .filter(|_| fond == Fond::OrthophotoPlus)
                    .map(|couches| FormesDecoupees {
                        decoupe,
                        formes: couches.formes_voies_et_communes(&vue_ortho_plus),
                    });
                let tuiles_cadastre = cadastre.map(|c| c.tuiles_visibles(projector, zone, zoom));
                let mut groupes = tuiles_cadastre
                    .as_ref()
                    .map(|t| t.formes_parcelles(projector, decoupe, zoom, parcelles))
                    .unwrap_or_default();
                groupes.extend(voies);
                // Sous le filaire, le cadastre et toutes les étiquettes (et en surligneur translucide sur Plan IGN).
                if let (Some(couches), Some(route)) = (ortho_plus, route_active) {
                    let formes = if fond == Fond::PlanIgn {
                        couches.formes_route_surlignee_translucide(&vue_ortho_plus, route)
                    } else {
                        couches.formes_route_surlignee(&vue_ortho_plus, route)
                    };
                    if !formes.is_empty() {
                        groupes.push(FormesDecoupees { decoupe, formes });
                    }
                }
                groupes.extend(formes_couches_fixes(
                    afficher_filaire.then_some(filaire),
                    territoire
                        .contour()
                        .map(|c| formes_masque(projector, c, zoom, masquer_metropoles)),
                    contour_recherche.as_ref(),
                    projector,
                    zone,
                    decoupe,
                    zoom,
                ));
                if let Some(tuiles) = &tuiles_cadastre {
                    let formes = tuiles.formes_bornes_et_numeros(ui.ctx(), zone, zoom);
                    groupes.push(FormesDecoupees { decoupe, formes });
                }
                trianguler(ui.ctx(), groupes)
            });
            peindre(peintre, maillages);
            if !couches_fixes.reutilises() {
                couches_fixes.memoriser_ecran(Ecran::du_contexte(ui.ctx()));
            }
            if fond == Fond::OrthophotoPlus
                && let Some(couches) = ortho_plus
            {
                couches.dessiner_textes_avec_route(peintre, &vue_ortho_plus, route_active);
            }
            if let Some(vue) = vue_du_dessus {
                dessiner_vue_du_dessus(peintre, projector, vue);
            }
            if let Some(profil) = profil {
                profil.dessiner(peintre, projector);
            }
            if let Some(repere) = repere {
                let centre = projeter(projector, repere);
                peintre.circle_filled(centre, 6.0, Color32::from_rgb(0x39, 0x49, 0xab));
                peintre.circle_stroke(centre, 6.0, Stroke::new(2.0, Color32::WHITE));
            }
            for dessin in dessins {
                dessiner_supplement(peintre, projector, dessin);
            }
            let sur_la_carte = !pointeur_hors_de_la_carte(ui.ctx());
            let pointeur = reponse
                .hover_pos()
                .filter(|_| sur_la_carte && mesurage.outil.is_some())
                .map(|ecran| (ecran, terre(projector, ecran)));
            if pointeur.is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            dessin_mesures_carte::dessiner(peintre, projector, reponse.rect, &mesurage, pointeur);
            if let Some(sig) = sig {
                sig.dessiner_sur_carte(projector, peintre, reponse.rect, zoom);
            }
            if let Some(profil) = profil {
                profil.dessiner_les_curseurs(peintre, projector, curseur_actif);
            }
            // Au-dessus de toutes les couches (choix de l'auteur).
            if let Some(marqueur) = marqueur {
                dessiner_visee(
                    peintre,
                    projector,
                    marqueur,
                    territoire,
                    &vue,
                    limites_territoire,
                );
                dessiner_appareil_photo(peintre, projector, marqueur.position);
            }
            let ajout_sig = sig.is_some_and(SessionSig::ajout_sur_carte_actif);
            if ajout_sig && sur_la_carte && reponse.hover_pos().is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            let clic_rate = curseur_actif.is_some()
                || mesurage.outil.is_none()
                    && profil
                        .zip(reponse.interact_pointer_pos())
                        .is_some_and(|(profil, pointeur)| profil.clic_rate(projector, pointeur));
            let mut point_menu = None;
            let mut fermer_menu = mesurage.outil.is_some();
            if sur_la_carte && !clic_rate {
                if mesurage.outil.is_none()
                    && reponse.secondary_clicked()
                    && let Some(pointeur) = reponse.interact_pointer_pos()
                {
                    let position = terre(projector, pointeur);
                    point_menu = Some(PointMenu {
                        position,
                        rayon_m: rayon_de_clic(position.lat, zoom),
                        zoom,
                    });
                }
                let action = action_du_clic(reponse, projector, zoom, &mesurage, sig);
                (action, point_menu, fermer_menu)
            } else {
                if reponse.secondary_clicked() {
                    fermer_menu = true;
                }
                (None, None, fermer_menu)
            }
        });
        let (action_clic, nouveau_point_menu, fermer_menu) = reponse.inner;
        if reponse.response.dragged() || self.memoire.zoom() != zoom_avant {
            self.suivi = None;
        }
        let attribution_rect = afficher_attribution(
            ui,
            reponse.response.rect,
            &format!("{attribution} · Panoramax"),
        );
        let (centre, zoom_courant) = self.vue_actuelle();
        self.hauteur_echelle_gauche = echelle::afficher(
            ui,
            reponse.response.rect,
            attribution_rect,
            centre.lat,
            zoom_courant,
        );
        if fermer_menu {
            self.menu_point = None;
        } else if let Some(point) = nouveau_point_menu {
            self.menu_point = Some(point);
        }
        let mut action_menu = None;
        if mesurage.outil.is_none()
            && let Some(point) = self.menu_point
            && let Some(choix) = menu_contextuel::afficher(&reponse.response, point, photo_ouverte)
        {
            match choix {
                ReponseMenu::Action(action) => action_menu = Some(action),
                ReponseMenu::CentrerIci(pos) => self.suivre(pos),
                ReponseMenu::CentrerSurPhoto(pos) => self.recentrer_sur(pos),
            }
        }
        if self.en_cours(fond) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.derniere_zone = Some(reponse.response.rect);
        self.cachee = false;
        reglage
            .map(ActionCarte::ReglerLeProfil)
            .or(action_clic)
            .or(action_menu)
    }

    /// Geste sur les curseurs du profil, lu avant ceux de la carte, sur la zone qu'elle occupait à l'image précédente. Un
    /// outil de mesure les laisse immobiles : ses clics posent des points.
    fn regler_le_profil(
        &mut self,
        ui: &Ui,
        depart: Position,
        profil: Option<SurLaCarte>,
        mesurage: &Mesurage,
    ) -> Option<Geste> {
        let visible = profil
            .filter(|_| mesurage.outil.is_none())
            .zip(self.derniere_zone);
        let Some((profil, zone)) = visible else {
            self.saisie_du_profil = Saisie::default();
            return None;
        };
        self.saisie_du_profil.prendre_les_fleches(ui.ctx());
        let projector = Projector::new(zone, &MercatorProjection, &self.memoire, depart);
        let pointeur = ui
            .input(|i| i.pointer.latest_pos())
            .filter(|&p| zone.contains(p) && !pointeur_hors_de_la_carte(ui.ctx()));
        profil.regler(ui, &projector, pointeur, &mut self.saisie_du_profil)
    }
}

/// Gestes de la carte : molette seule pour zoomer ; le double clic ne zoome pas, il chercherait deux fois la photo.
/// `libre` faux : le pointeur et la molette sont à un curseur, la carte ne bouge pas. Couper le zoom ne suffit pas : la
/// molette ferait glisser la carte (`panning`).
fn avec_gestes<'a, 'b, 'c>(carte: Map<'a, 'b, 'c>, libre: bool) -> Map<'a, 'b, 'c> {
    let boutons = if libre {
        DragPanButtons::PRIMARY
    } else {
        DragPanButtons::empty()
    };
    carte
        .zoom_with_ctrl(false)
        .zoom_gesture(libre)
        .panning(libre)
        .drag_pan_buttons(boutons)
        .double_click_to_zoom(false)
        .double_click_to_zoom_out(false)
}

/// Constante de temps du glissement doux selon le zoom : plus souple aux zooms très avancés.
fn constante_suivi(zoom: f64) -> f64 {
    let t = ((zoom - ZOOM_SUIVI_BASE) / (ZOOM_SUIVI_FORT - ZOOM_SUIVI_BASE)).clamp(0.0, 1.0);
    CONSTANTE_SUIVI_BASE_S + (CONSTANTE_SUIVI_ZOOM_FORT_S - CONSTANTE_SUIVI_BASE_S) * t
}

/// Une étape du glissement doux par ressort à amortissement critique : aucun à-coup au départ, aucun dépassement,
/// et conservation de l'élan entre deux photos. Retourne le prochain centre, la nouvelle vitesse et `true` si la
/// cible est atteinte.
fn etape_suivi(
    courant: LonLat,
    suivi: SuiviCarte,
    ecart: EcartSuivi,
    vitesse_px: f64,
    zoom: f64,
    dt: f64,
) -> (LonLat, (f64, f64), bool) {
    if (ecart.px <= SEUIL_ARRIVEE_SUIVI_PX && vitesse_px <= SEUIL_VITESSE_SUIVI_PX)
        || (ecart.px > ecart.seuil_saut_px && ecart.metres > SEUIL_SAUT_M)
    {
        return (suivi.cible, (0.0, 0.0), true);
    }
    let dt = if dt.is_finite() {
        dt.clamp(0.0, DT_MAX_SUIVI_S)
    } else {
        0.0
    };
    let omega = 2.0 / constante_suivi(zoom);
    let facteur = (-omega * dt).exp();
    let pas = |p: f64, cible: f64, v: f64| -> (f64, f64) {
        let d = p - cible;
        let temp = (v + omega * d) * dt;
        (cible + (d + temp) * facteur, (v - omega * temp) * facteur)
    };
    let (lon, v_lon) = pas(courant.lon, suivi.cible.lon, suivi.vitesse.0);
    let (lat, v_lat) = pas(courant.lat, suivi.cible.lat, suivi.vitesse.1);
    (LonLat { lon, lat }, (v_lon, v_lat), false)
}

#[cfg(test)]
mod tests {
    use eframe::egui::epaint::Tessellator;
    use eframe::egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, TouchPhase};

    use super::*;

    fn proches(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() < tolerance
    }

    /// Centre et zoom de la carte après un cran de molette en son milieu et le temps que le défilement s'amortisse.
    fn apres_un_cran_de_molette(libre: bool) -> (Position, f64) {
        let contexte = Context::default();
        let mut memoire = MapMemory::default();
        let depart = lon_lat(4.8, 47.0);
        memoire.center_at(depart);
        memoire.set_zoom(18.0).expect("zoom");
        let milieu = Pos2::new(200.0, 150.0);
        for image in 0..40 {
            let events = match image {
                0 => vec![Event::PointerMoved(milieu)],
                2 => vec![Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, 1.0),
                    phase: TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                    source: MouseWheelSource::Wheel,
                }],
                _ => Vec::new(),
            };
            let entree = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
                time: Some(f64::from(image) / 60.0),
                events,
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                ui.add(avec_gestes(Map::new(None, &mut memoire, depart), libre));
            });
            sortie.textures_delta.clear();
        }
        (memoire.detached().expect("centre"), memoire.zoom())
    }

    #[test]
    fn le_clic_qui_referme_un_menu_ne_vise_pas_la_carte() {
        use crate::boite::boite_infos::essais::clic;
        use eframe::egui::{Id, Popup, PopupCloseBehavior, Sense};

        let contexte = Context::default();
        let memoire = MapMemory::default();
        let depart = lon_lat(DIJON.lon, DIJON.lat);
        let zone = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
        let (bouton, sur_la_carte) = (Pos2::new(20.0, 20.0), Pos2::new(300.0, 200.0));
        let action_du_clic_en = |p: Pos2| {
            let mut action = None;
            for evenements in [
                vec![Event::PointerMoved(p)],
                vec![clic(p, true)],
                vec![clic(p, false)],
            ] {
                let entree = RawInput {
                    screen_rect: Some(zone),
                    events: evenements,
                    ..RawInput::default()
                };
                let mut sortie = contexte.run_ui(entree, |ui| {
                    appui_de_fermeture::suivre(ui.ctx(), Surface::Carte, false);
                    let reponse = ui.interact(zone, Id::unique("carte"), Sense::click());
                    let projector = Projector::new(zone, &MercatorProjection, &memoire, depart);
                    let mesurage = Mesurage {
                        outil: None,
                        trace: &[],
                        mesures: &[],
                        en_evidence: None,
                        largeurs: &[],
                        droite: None,
                    };
                    action = action_du_clic(&reponse, &projector, 18.0, &mesurage, None);
                    let menu = ui.put(
                        Rect::from_center_size(bouton, Vec2::splat(20.0)),
                        eframe::egui::Button::new("M"),
                    );
                    Popup::menu(&menu)
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| ui.label("Filaire"));
                });
                sortie.textures_delta.clear();
            }
            (action.is_some(), Popup::is_any_open(&contexte))
        };
        assert_eq!(action_du_clic_en(bouton), (false, true), "le menu s'ouvre");
        assert_eq!(
            action_du_clic_en(sur_la_carte),
            (false, false),
            "il se ferme, sans rien d'autre"
        );
        assert_eq!(action_du_clic_en(sur_la_carte), (true, false));
    }

    #[test]
    fn la_molette_sur_un_curseur_ne_deplace_ni_ne_zoome_la_carte() {
        let (centre, zoom) = apres_un_cran_de_molette(false);
        assert!(proches(zoom, 18.0, 1e-9));
        assert!(proches(centre.x(), 4.8, 1e-9) && proches(centre.y(), 47.0, 1e-9));
        let (_, zoom) = apres_un_cran_de_molette(true);
        assert!(zoom > 18.0, "loin des curseurs, la molette zoome");
    }

    #[test]
    fn les_tuiles_sont_reglees_au_zoom_dessine_pas_a_celui_d_avant_la_molette() {
        let contexte = Context::default();
        let mut memoire = MapMemory::default();
        memoire.set_zoom(15.4).expect("zoom");
        let mut sources = StyledSources::new(Style, contexte.clone());
        let cote = CoteTuiles::default();
        let taille = Vec2::new(800.0, 600.0);
        let mut cotes_vus = Vec::new();
        for image in 0..40 {
            let events = match image {
                0 => vec![Event::PointerMoved(Pos2::new(200.0, 150.0))],
                2 => vec![Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, 1.0),
                    phase: TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                    source: MouseWheelSource::Wheel,
                }],
                _ => Vec::new(),
            };
            let entree = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, taille)),
                time: Some(f64::from(image) / 60.0),
                events,
                ..Default::default()
            };
            let mut dessine = taille;
            let mut sortie = contexte.run_ui(entree, |ui| {
                let fond = FondNet {
                    sources: &mut sources,
                    cote: &cote,
                    pixels_par_point: 1.0,
                };
                let carte = Map::new(None, &mut memoire, lon_lat(4.8, 47.0));
                let carte = avec_gestes(carte, true).with_layer(fond, 1.0);
                dessine = ui.add(carte).rect.size();
            });
            sortie.textures_delta.clear();
            let attendu = CoteTuiles::default();
            attendu.regler(memoire.zoom(), 1.0, dessine);
            assert_eq!(cote.cote(), attendu.cote(), "zoom {}", memoire.zoom());
            cotes_vus.push(cote.cote());
        }
        cotes_vus.dedup();
        assert!(cotes_vus.len() > 1, "la molette a changé de niveau");
    }

    #[test]
    fn orthophoto_plus_est_le_fond_par_defaut_et_le_premier_du_selecteur() {
        assert_eq!(Fond::default(), Fond::OrthophotoPlus);
        assert_eq!(Fond::TOUS[0], Fond::default());
    }

    #[test]
    fn metres_par_point_a_l_equateur_au_zoom_0() {
        assert!(proches(metres_par_point(0.0, 0.0), 156_543.03, 0.01));
        assert!(proches(metres_par_point(0.0, 1.0), 78_271.52, 0.01));
        // À 47° de latitude, les mètres rétrécissent comme le cosinus.
        assert!(proches(
            metres_par_point(47.0, 10.0),
            metres_par_point(0.0, 10.0) * 47.0_f64.to_radians().cos(),
            1e-9
        ));
    }

    #[test]
    fn trente_metres_tiennent_dans_la_carte_au_zoom_calcule() {
        let zoom = zoom_pour_metres(47.0, 30.0, 400.0);
        assert!(proches(400.0 * metres_par_point(47.0, zoom), 30.0, 1e-9));
        // Une carte plus grande permet un zoom plus fort
        assert!(zoom_pour_metres(47.0, 30.0, 800.0) > zoom);
    }

    #[test]
    fn la_carte_zoome_au_dela_du_centimetre_par_point() {
        assert!(metres_par_point(47.0, ZOOM_MAX_CARTE) < 0.01);
        // Zoom 23,5 : un centimètre environ
        assert!(metres_par_point(47.0, 23.5) < 0.011);
        assert_eq!(zoom_pour_metres(47.0, 0.001, 400.0), ZOOM_MAX_CARTE);
    }

    #[test]
    fn rayon_de_clic_borne_au_zoom_extreme() {
        // Zoom 22 : 15 points valent moins de 0,5 m, relevés au minimum.
        assert_eq!(rayon_de_clic(47.0, 22.0), RAYON_CLIC_MIN_M);
        // Zoom 6 : des kilomètres, ramenés au maximum.
        assert_eq!(rayon_de_clic(47.0, 6.0), RAYON_CLIC_MAX_M);
        // Zoom 15 : environ 15 × 3,7 m = 56 m.
        assert!(proches(
            rayon_de_clic(47.0, 15.0),
            15.0 * metres_par_point(47.0, 15.0),
            1e-9
        ));
    }

    #[test]
    fn cone_vers_le_nord_puis_vers_l_est() {
        let centre = Pos2::new(100.0, 100.0);
        let nord = contour_du_cone(centre, 0.0, 1.0);
        assert_eq!(nord[0], centre);
        let milieu = nord[1 + SEGMENTS_CONE / 2];
        assert!(proches(f64::from(milieu.x), 100.0, 1e-3));
        assert!(proches(
            f64::from(milieu.y),
            f64::from(100.0 - RAYON_CONE),
            1e-3
        ));
        let est = contour_du_cone(centre, std::f64::consts::FRAC_PI_2, 1.0);
        let milieu = est[1 + SEGMENTS_CONE / 2];
        assert!(proches(
            f64::from(milieu.x),
            f64::from(100.0 + RAYON_CONE),
            1e-3
        ));
        assert!(proches(f64::from(milieu.y), 100.0, 1e-3));
        // Ouverture : les deux bords sont à ± le demi-champ du milieu.
        let bord = nord[1] - centre;
        assert!(proches(f64::from(bord.x.atan2(-bord.y)), -0.5, 1e-5));
    }

    #[test]
    fn ouverture_montre_le_departement_entier() {
        for departement in &geo::departements::DEPARTEMENTS {
            let (largeur, hauteur) = taille_au_zoom_0(departement.emprise);
            for (l, h) in [(800.0, 900.0), (480.0, 680.0), (1400.0, 500.0)] {
                let echelle = zoom_ouverture(Vec2::new(l, h), departement.emprise).exp2();
                let entier = largeur * echelle <= f64::from(l) && hauteur * echelle <= f64::from(h);
                assert!(entier, "{} dans {l} × {h}", departement.nom);
            }
        }
    }

    #[test]
    fn un_angle_aigu_du_contour_ne_fait_pas_de_pointe() {
        let sommet = |lon, lat| LonLat { lon, lat };
        // Presqu'île très fine
        let anneau = vec![
            sommet(5.0, 47.0),
            sommet(5.1, 47.0),
            sommet(5.1, 47.1),
            sommet(5.4, 47.1001),
            sommet(5.1, 47.1002),
            sommet(5.0, 47.1),
        ];
        let zone = Rect::from_min_size(Pos2::ZERO, Vec2::splat(800.0));
        let mut memoire = MapMemory::default();
        memoire.set_zoom(10.0).expect("zoom valide");
        let projector = Projector::new(zone, &MercatorProjection, &memoire, lon_lat(5.2, 47.05));
        let points = Rect::from_points(&anneau_a_l_ecran(&projector, &anneau));
        let traits = [Stroke::new(5.0, Color32::WHITE); 2];
        let mut maillage = Mesh::default();
        let mut tesselateur = Tessellator::new(1.0, Default::default(), [1, 1], Vec::new());
        for forme in formes_anneaux(&projector, &[anneau], traits) {
            tesselateur.tessellate_shape(forme, &mut maillage);
        }
        let dessin = maillage.calc_bounds();
        assert!(points.expand(10.0).contains_rect(dessin), "{dessin:?}");
    }

    #[test]
    fn la_ligne_de_cap_suit_l_axe_de_la_vue_jusqu_au_bord_de_la_carte() {
        let zone = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let centre = Pos2::new(10.0, 590.0);
        for (cap, sens) in [
            (0.0, Vec2::new(0.0, -1.0)),
            (std::f64::consts::FRAC_PI_2, Vec2::new(1.0, 0.0)),
            (std::f64::consts::FRAC_PI_4, Vec2::new(1.0, -1.0)),
        ] {
            let bout = bout_de_la_ligne_de_cap(centre, cap, zone);
            assert!(!zone.contains(bout), "cap {cap} : {bout:?}");
            let ecart = (bout - centre).normalized() - sens.normalized();
            assert!(ecart.length() < 1e-5, "cap {cap}");
        }
    }

    #[test]
    fn la_ligne_de_cap_part_de_l_arc_du_cone() {
        let centre = Pos2::new(100.0, 100.0);
        assert_eq!(
            depart_de_la_ligne_de_cap(centre, Pos2::new(100.0, 400.0)),
            Some(Pos2::new(100.0, 100.0 + RAYON_CONE))
        );
        let limite_dans_le_cone = Pos2::new(100.0, 90.0);
        assert_eq!(depart_de_la_ligne_de_cap(centre, limite_dans_le_cone), None);
    }

    #[test]
    fn la_ligne_de_cap_s_arrete_a_la_premiere_limite() {
        let carre = |x: f32, cote: f32| {
            let coins = Rect::from_min_size(Pos2::new(x, 0.0), Vec2::splat(cote));
            vec![
                coins.left_top(),
                coins.right_top(),
                coins.right_bottom(),
                coins.left_bottom(),
            ]
        };
        let (centre, bout) = (Pos2::new(50.0, 20.0), Pos2::new(1050.0, 20.0));
        let departement = carre(0.0, 400.0);
        let enclave = carre(200.0, 50.0);
        let arret = |anneaux: &[Vec<Pos2>]| arreter_aux_limites(centre, bout, anneaux);
        assert!(arret(std::slice::from_ref(&departement)).distance(Pos2::new(400.0, 20.0)) < 0.01);
        assert!(arret(&[departement, enclave]).distance(Pos2::new(200.0, 20.0)) < 0.01);
        assert_eq!(arret(&[]), bout, "contour pas encore reçu");
        // Le dernier côté, du dernier sommet au premier, compte aussi.
        let vers_la_gauche =
            arreter_aux_limites(centre, Pos2::new(-950.0, 20.0), &[carre(0.0, 400.0)]);
        assert!(vers_la_gauche.distance(Pos2::new(0.0, 20.0)) < 0.01);
    }

    const DIJON: LonLat = LonLat {
        lon: 5.04,
        lat: 47.32,
    };

    fn carte_d_essai() -> Carte {
        let application = services::Application {
            dossier_cache: "visura-essais",
            agent: "visura-essais",
        };
        Carte::new(
            &Context::default(),
            Arc::new(ClientWeb::new(application, None)),
            ApiPanoramax::default(),
            FiltrePhotos::default(),
            geo::departements::DEPARTEMENTS
                .iter()
                .find(|d| d.nom == "Côte-d'Or")
                .expect("Côte-d'Or"),
        )
    }

    /// Carte déjà affichée, centrée sur Dijon au zoom donné.
    fn carte_sur_dijon(zoom: f64) -> Carte {
        let mut carte = carte_d_essai();
        carte.derniere_zone = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 600.0)));
        carte.centrer_sur(DIJON, zoom);
        carte
    }

    #[test]
    fn la_route_surlignee_est_attendue_sur_tous_les_fonds() {
        let mut carte = carte_d_essai();
        for fond in [Fond::PlanIgn, Fond::Orthophotos, Fond::OrthophotoPlus] {
            assert!(!carte.en_cours_avec(fond, false), "{fond:?}");
            assert!(carte.en_cours_avec(fond, true), "{fond:?}");
        }
    }

    #[test]
    fn la_photo_rouverte_au_lancement_laisse_le_departement_centre() {
        // Photo reçue avant la première image de la carte
        let mut carte = carte_d_essai();
        carte.suivre_la_photo(DIJON);
        assert_eq!(carte.suivi, None);
        // ... ou après
        let taille = Vec2::new(600.0, 600.0);
        carte.ajuster_vue_ouverture(taille);
        carte.derniere_zone = Some(Rect::from_min_size(Pos2::ZERO, taille));
        carte.suivre_la_photo(DIJON);
        assert_eq!(carte.suivi, None);
        assert!(carte.memoire.detached().is_none());
    }

    #[test]
    fn la_carte_cachee_par_le_plein_ecran_garde_son_cadrage() {
        let mut carte = carte_sur_dijon(10.0);
        carte.noter_cachee();
        assert_eq!(carte.zone_visible(), None);
        carte.suivre_la_photo(DIJON);
        assert_eq!(carte.suivi, None, "vue éloignée : la carte reste en place");
        carte.centrer_sur_largeur(DIJON, 40.0);
        assert!(carte.memoire.zoom() > 15.0, "zoom de la vue du dessus");
    }

    #[test]
    fn la_carte_suit_la_photo_au_zoom_ou_les_photos_se_voient() {
        // Une centaine de mètres plus loin
        let suivante = LonLat {
            lat: DIJON.lat + 0.001,
            ..DIJON
        };
        for (zoom, suit) in [(12.0, false), (14.9, false), (15.0, true), (18.0, true)] {
            let mut carte = carte_sur_dijon(zoom);
            carte.suivre_la_photo(suivante);
            assert_eq!(carte.suivi.is_some(), suit, "zoom {zoom}");
        }
    }

    #[test]
    fn de_loin_la_carte_rejoint_une_photo_sortie_de_la_vue() {
        let beaune = LonLat {
            lon: 4.84,
            lat: 47.02,
        };
        let mut carte = carte_sur_dijon(12.0);
        carte.suivre_la_photo(beaune);
        assert_eq!(carte.suivi.map(|s| s.cible), Some(beaune));
    }

    /// Une image de 1/60 s : la carte puis le marqueur avancent ; retourne le marqueur dessiné.
    fn image_du_suivi(
        carte: &mut Carte,
        contexte: &Context,
        numero: i32,
        voulu: Marqueur,
    ) -> Marqueur {
        let entree = RawInput {
            time: Some(f64::from(numero) / 60.0),
            ..RawInput::default()
        };
        let mut dessine = None;
        let mut sortie = contexte.run_ui(entree, |ui| {
            let depart = carte.depart();
            carte.avancer_suivi(ui, depart);
            dessine = carte.avancer_marqueur(ui, depart, Some(voulu));
        });
        sortie.textures_delta.clear();
        dessine.expect("marqueur")
    }

    #[test]
    fn le_cone_reste_au_centre_de_la_carte_quand_on_avance_vite() {
        let contexte = Context::default();
        let mut carte = carte_sur_dijon(19.0);
        let milieu = carte.derniere_zone.expect("zone").center();
        let mut voulu = Marqueur {
            position: DIJON,
            cap: 0.0,
            champ_horizontal: 1.0,
        };
        for numero in 0..120 {
            // Une photo toutes les 10 images, environ 5 m plus loin
            if numero % 10 == 5 {
                voulu.position.lat += 0.000_045;
                carte.suivre_la_photo(voulu.position);
            }
            let dessine = image_du_suivi(&mut carte, &contexte, numero, voulu);
            let ecran = carte.projet_ecran(dessine.position).expect("écran");
            assert!(ecran.distance(milieu) < 1.0, "image {numero} : {ecran:?}");
        }
    }

    #[test]
    fn le_cone_tourne_doucement_au_changement_de_photo_et_sans_retard_a_la_main() {
        let contexte = Context::default();
        let mut carte = carte_sur_dijon(19.0);
        let mut voulu = Marqueur {
            position: DIJON,
            cap: 0.1,
            champ_horizontal: 1.0,
        };
        image_du_suivi(&mut carte, &contexte, 0, voulu);
        // Vue tournée à la main : suivie aussitôt
        voulu.cap = 0.2;
        let dessine = image_du_suivi(&mut carte, &contexte, 1, voulu);
        assert!(proches(dessine.cap, 0.2, 1e-9));
        // Photo suivante, de l'autre côté du nord : par le plus court chemin
        voulu.cap = std::f64::consts::TAU - 0.2;
        voulu.position.lat += 0.000_045;
        let dessine = image_du_suivi(&mut carte, &contexte, 2, voulu);
        let reste = normaliser_angle(dessine.cap - voulu.cap);
        assert!(reste > 0.2 && reste < 0.4, "reste {reste}");
        let fin = (3..200)
            .map(|numero| image_du_suivi(&mut carte, &contexte, numero, voulu))
            .last()
            .expect("image");
        assert!(proches(fin.cap, voulu.cap, 1e-9));
        assert_eq!(fin.position, voulu.position);
    }

    #[test]
    fn constante_de_suivi_s_adoucit_aux_zooms_avances() {
        assert!(proches(constante_suivi(15.0), CONSTANTE_SUIVI_BASE_S, 1e-9));
        assert!(proches(constante_suivi(17.0), CONSTANTE_SUIVI_BASE_S, 1e-9));
        assert!(constante_suivi(19.0) > CONSTANTE_SUIVI_BASE_S);
        assert!(constante_suivi(19.0) < CONSTANTE_SUIVI_ZOOM_FORT_S);
        assert!(proches(
            constante_suivi(21.0),
            CONSTANTE_SUIVI_ZOOM_FORT_S,
            1e-9
        ));
        assert!(proches(
            constante_suivi(23.0),
            CONSTANTE_SUIVI_ZOOM_FORT_S,
            1e-9
        ));
    }

    #[test]
    fn suivi_doux_rapproche_progressivement_sans_depassement() {
        let depart = LonLat {
            lon: 4.8,
            lat: 47.3,
        };
        let cible = LonLat {
            lon: 4.81,
            lat: 47.31,
        };
        let ecart = EcartSuivi {
            px: 80.0,
            metres: 20.0,
            seuil_saut_px: 600.0,
        };
        let mut courant = depart;
        let mut vitesse = (0.0, 0.0);
        let (suivant, v, termine) = etape_suivi(
            courant,
            SuiviCarte { cible, vitesse },
            ecart,
            0.0,
            18.0,
            0.016,
        );
        assert!(!termine);
        assert!(suivant.lon > depart.lon && suivant.lon < cible.lon);
        assert!(suivant.lat > depart.lat && suivant.lat < cible.lat);
        assert!(v.0 > 0.0 && v.1 > 0.0);

        for _ in 0..120 {
            (courant, vitesse, _) = etape_suivi(
                courant,
                SuiviCarte { cible, vitesse },
                ecart,
                10.0,
                21.0,
                0.016,
            );
            assert!(courant.lon <= cible.lon + 1e-12);
            assert!(courant.lat <= cible.lat + 1e-12);
        }
        assert!(proches(courant.lon, cible.lon, 1e-5));
        assert!(proches(courant.lat, cible.lat, 1e-5));
    }

    #[test]
    fn suivi_doux_glisse_au_zoom_avance_meme_hors_ecran_si_proche_au_sol() {
        let courant = LonLat {
            lon: 4.8,
            lat: 47.3,
        };
        let cible = LonLat {
            lon: 4.8001,
            lat: 47.3001,
        };
        let ecart_court_au_sol = EcartSuivi {
            px: 800.0,
            metres: 10.0,
            seuil_saut_px: 600.0,
        };
        let (_, _, termine) = etape_suivi(
            courant,
            SuiviCarte {
                cible,
                vitesse: (0.0, 0.0),
            },
            ecart_court_au_sol,
            0.0,
            22.0,
            0.016,
        );
        assert!(!termine);
    }

    #[test]
    fn suivi_doux_se_pose_sur_la_cible_a_l_arrivee_ou_sur_grand_saut() {
        let courant = LonLat {
            lon: 4.8,
            lat: 47.3,
        };
        let cible = LonLat {
            lon: 5.0,
            lat: 47.5,
        };
        let suivi = SuiviCarte {
            cible,
            vitesse: (0.0, 0.0),
        };
        let arrive = EcartSuivi {
            px: 0.4,
            metres: 0.1,
            seuil_saut_px: 600.0,
        };
        assert_eq!(
            etape_suivi(courant, suivi, arrive, 1.0, 18.0, 0.016),
            (cible, (0.0, 0.0), true)
        );
        let grand_saut = EcartSuivi {
            px: 800.0,
            metres: 500.0,
            seuil_saut_px: 600.0,
        };
        assert_eq!(
            etape_suivi(courant, suivi, grand_saut, 0.0, 18.0, 0.016),
            (cible, (0.0, 0.0), true)
        );
    }

    #[test]
    fn suivi_doux_borne_un_grand_dt_apres_une_pause() {
        let courant = LonLat {
            lon: 4.8,
            lat: 47.3,
        };
        let cible = LonLat {
            lon: 4.81,
            lat: 47.31,
        };
        let suivi = SuiviCarte {
            cible,
            vitesse: (0.0, 0.0),
        };
        let ecart = EcartSuivi {
            px: 80.0,
            metres: 20.0,
            seuil_saut_px: 600.0,
        };
        let apres_pause = etape_suivi(courant, suivi, ecart, 0.0, 21.0, 5.0);
        let au_plafond = etape_suivi(courant, suivi, ecart, 0.0, 21.0, DT_MAX_SUIVI_S);
        assert!(!apres_pause.2);
        assert_eq!(apres_pause, au_plafond);
        assert!(apres_pause.0.lon < cible.lon);
    }

    #[test]
    fn cache_limites_territoire_reutilise_la_projection_pour_une_meme_vue() {
        let client = ClientWeb::new(
            services::Application {
                dossier_cache: "essai",
                agent: "essai",
            },
            None,
        );
        let territoire = Territoire::new(Arc::new(client), Departement::cote_dor());
        let zone = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut memoire = MapMemory::default();
        memoire.set_zoom(12.0).expect("zoom valide");
        let projector = Projector::new(
            zone,
            &walkers::MercatorProjection,
            &memoire,
            walkers::lon_lat(5.04, 47.32),
        );
        let vue = VueCarte::new(&projector, zone, zone, 12.0);
        let mut cache = CacheLimitesTerritoire::default();

        assert!(cache.cle.is_none());
        let premier = cache.obtenir(&territoire, &vue, &projector).as_ptr();
        assert_eq!(cache.cle.as_ref().map(|(_, v)| v), Some(&vue));
        let second = cache.obtenir(&territoire, &vue, &projector).as_ptr();
        assert_eq!(premier, second);

        let vue_zoomee = VueCarte::new(&projector, zone, zone, 13.0);
        let _ = cache.obtenir(&territoire, &vue_zoomee, &projector);
        assert_eq!(
            cache.cle.as_ref().map(|(_, v)| v),
            Some(&vue_zoomee),
            "la clé est mise à jour quand la vue change"
        );
    }
}
