// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessin et gestes de la mesure de hauteur sur la photo : verticale verte du pied, curseurs rouges du pied et des
//! sommets (glisser, molette), pointillés bleus des visées des autres photos, croix de la visée.
//!
//! Ici, de la géométrie d'écran seulement : les directions et les hauteurs viennent de `mesure_hauteur`.
//! Les curseurs se règlent par les événements du pointeur lus avant la visionneuse (qui ne tourne ni ne vise pendant
//! le geste) ; le réglage en cours (hauteur « en direct ») est gardé dans la mémoire d'egui jusqu'au relâchement.
//! La droite se pivote autour du pied de mesure en la saisissant par son corps : chaque image change l'inclinaison de
//! la mesure (`Mesures::incliner_droite`), et la droite, la valeur et la loupe suivent par le recalcul habituel.

use coeur::calage::Calage;
use coeur::hauteur::Direction;
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{
    Align2, Color32, Context, CursorIcon, Event, Id, MouseWheelUnit, Painter, PointerButton, Pos2,
    Rect, Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use interface::theme::{COULEUR_ACCENT, nombre, nombre_signe};

use crate::mesures::etiquettes::Etiquettes;
use crate::mesures::mesure_hauteur::{
    DROITE_BAS, DROITE_HAUT, DROITE_PAS, Mesure, Mesures, Verticale, direction_brute_a,
    est_inclinee, hauteur_du_pied_permise, hauteur_permise, metres_par_pixel_hd,
};
use crate::mesures::preparation::Preparations;
use crate::photo::PhotoOuverte;

pub(crate) const VERT: Color32 = Color32::from_rgb(0x39, 0xff, 0x14);
pub(crate) const ROUGE: Color32 = Color32::from_rgb(0xff, 0x1f, 0x3d);
pub(crate) const EPAISSEUR_DROITE: f32 = 2.5;
/// Épaisseur de la droite survolée ou en cours de pivot.
pub(crate) const EPAISSEUR_DROITE_SURVOL: f32 = 4.0;
/// Trait d'une mesure faite ou à l'arrêt, hauteur ou largeur : plus fin et atténué, sans curseur.
const EPAISSEUR_FIXE: f32 = 1.5;
const ATTENUATION_FIXE: f32 = 0.6;
/// Degrés dont la droite s'incline par point de glissement horizontal : la même douceur où qu'on la saisisse, car on ne
/// l'incline que de quelques degrés (100 points pour 1°).
const DEGRES_PAR_POINT: f64 = 0.01;
pub(crate) const LONGUEUR_CURSEUR: f32 = 28.0;
pub(crate) const EPAISSEUR_CURSEUR: f32 = 3.0;
pub(crate) const EPAISSEUR_CURSEUR_SURVOL: f32 = 5.0;
pub(crate) const RAYON_POINT: f32 = 1.5;
/// Durée (s) pendant laquelle la loupe reste après le dernier cran de molette si le pointeur ne s'éloigne pas.
pub(crate) const DUREE_LOUPE_MOLETTE: f64 = 1.5;
/// Portée de la saisie d'un curseur : distance du pointeur à son trait (px).
pub(crate) const SAISIE_PX: f32 = 8.0;
/// Délai sans nouveau cran de molette avant d'enregistrer la hauteur (s).
pub(crate) const ATTENTE_MOLETTE: f64 = 0.3;
/// Défilement (points) d'un cran de molette entier ; en deçà (pavé tactile), des fractions de cran.
const POINTS_PAR_CRAN: f32 = 40.0;
/// Largeur de l'image HD (pixels) supposée quand la fiche ne la donne pas.
const LARGEUR_HD_DEFAUT: f64 = 8192.0;
/// Au-delà de ces coordonnées normalisées, un point de la droite est trop loin de l'écran pour être tracé.
const PORTEE_ECRAN: f64 = 8.0;
/// Taille du texte d'une étiquette de valeur.
pub(crate) const POLICE_ETIQUETTE: f32 = 14.0;
const LONGUEUR_TIRET: f32 = 6.0;
const ECART_TIRET: f32 = 5.0;
const DEMI_CROIX: f32 = 7.0;

/// Passage entre les directions brutes d'une photo et les positions à l'écran.
#[derive(Clone, Copy)]
pub struct Cadre {
    /// Cap (degrés) du centre de l'image.
    pub cap_mesure: f64,
    pub vue: Vue,
    pub zone: Rect,
    pub rapport: f64,
}

impl Cadre {
    /// Cadre de la photo affichée ; `None` si elle n'est pas affichable en 360° avec un cap.
    pub fn de_la_photo(photo: &PhotoOuverte, zone: Rect, rapport: f64) -> Option<Self> {
        if photo.en_chargement() || photo.erreur.is_some() || !photo.est_a_360() {
            return None;
        }
        Some(Self {
            cap_mesure: photo.fiche.cap_de_mesure()?,
            vue: photo.vue,
            zone,
            rapport,
        })
    }

    pub fn vers_ecran(&self, direction: Direction) -> Option<Pos2> {
        let lacet = normaliser_angle((direction.cap - self.cap_mesure).to_radians());
        let (x, y) = self
            .vue
            .position(lacet, direction.elevation.to_radians(), self.rapport)?;
        (x.abs() <= PORTEE_ECRAN && y.abs() <= PORTEE_ECRAN).then(|| {
            pos2(
                self.zone.left() + (x as f32 + 1.0) / 2.0 * self.zone.width(),
                self.zone.top() + (1.0 - y as f32) / 2.0 * self.zone.height(),
            )
        })
    }

    /// Direction brute vue à la position `point` de l'écran.
    pub fn depuis_ecran(&self, point: Pos2) -> Direction {
        let x = f64::from(2.0 * (point.x - self.zone.left()) / self.zone.width() - 1.0);
        let y = f64::from(1.0 - 2.0 * (point.y - self.zone.top()) / self.zone.height());
        let (lacet, tangage) = self.vue.direction(x, y, self.rapport);
        Direction {
            cap: (self.cap_mesure + lacet.to_degrees()).rem_euclid(360.0),
            elevation: tangage.to_degrees(),
        }
    }
}

/// Curseur du pied (h = 0) ou d'un sommet, par son indice de saisie (le nombre de sommets posés désigne le curseur en
/// attente).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curseur {
    Pied,
    Sommet(usize),
}

/// Verticale du pied d'une photo à l'écran, avec les hauteurs des curseurs au repos.
pub struct Trace {
    photo: String,
    /// Positions à l'écran de la droite, de `DROITE_BAS` à `DROITE_HAUT` par pas de `DROITE_PAS` ; `None` hors de vue.
    points: Vec<Option<Pos2>>,
    /// Hauteurs des curseurs au repos : pied à 0, sommets posés puis curseur en attente.
    repos: Hauteurs,
    /// Hauteur (m) dont un cran de molette déplace un curseur.
    metres_par_cran: f64,
    /// Inclinaison de la droite (degrés).
    axe: f64,
}

impl Trace {
    /// Trace de la mesure sur `photo`, si la photo porte une verticale du pied.
    pub fn nouvelle(
        cadre: &Cadre,
        calage: &Calage,
        mesure: &Mesure,
        photo: &str,
        largeur_hd: f64,
    ) -> Option<Self> {
        let verticale = mesure.calcul.verticale(photo)?;
        Some(Self {
            photo: photo.to_owned(),
            points: points_de_la_droite(cadre, calage, verticale),
            repos: hauteurs_de_la_mesure(mesure, calage),
            metres_par_cran: metres_par_pixel_hd(calage, verticale, largeur_hd),
            axe: verticale.axe,
        })
    }

    /// Position à l'écran du point de la droite à la hauteur `h`, interpolée entre deux points.
    pub fn position_a(&self, h: f64) -> Option<Pos2> {
        let f = ((h - DROITE_BAS) / DROITE_PAS).clamp(0.0, (self.points.len() - 1) as f64);
        let i = (f.floor() as usize).min(self.points.len() - 2);
        let t = (f - i as f64) as f32;
        let (a, b) = (self.points[i]?, self.points[i + 1]?);
        Some(a + (b - a) * t)
    }

    /// Hauteur (m) du point de la droite le plus proche de `point` à l'écran, sur les segments visibles.
    pub fn hauteur_au_pointeur(&self, point: Pos2) -> Option<f64> {
        self.plus_proche(point).map(|(_, h)| h)
    }

    /// Distance (points) de `point` à la droite visible, et hauteur (m) de son point le plus proche.
    fn plus_proche(&self, point: Pos2) -> Option<(f32, f64)> {
        let mut meilleur: Option<(f32, f64)> = None;
        for (i, paire) in self.points.windows(2).enumerate() {
            let (Some(a), Some(b)) = (paire[0], paire[1]) else {
                continue;
            };
            let (t, distance) = projeter_sur_segment(point, a, b);
            if meilleur.is_none_or(|(d, _)| distance < d) {
                meilleur = Some((
                    distance,
                    DROITE_BAS + (i as f64 + f64::from(t)) * DROITE_PAS,
                ));
            }
        }
        meilleur
    }

    /// Hauteur (m) du point de la droite saisi en `point`, à portée de saisie du segment visible entre les curseurs.
    /// Les curseurs, prioritaires, se testent avant.
    pub fn corps_a(&self, point: Pos2, hauteurs: &Hauteurs) -> Option<f64> {
        let (distance, h) = self.plus_proche(point)?;
        let (bas, haut) = hauteurs.bornes_droite();
        (distance <= SAISIE_PX && h >= bas && h <= haut).then_some(h)
    }

    /// Inclinaison (degrés) de la droite.
    pub fn axe(&self) -> f64 {
        self.axe
    }

    /// Extrémités à l'écran du trait du curseur à la hauteur `h`, perpendiculaire à la droite.
    pub fn trait_du_curseur(&self, h: f64) -> Option<[Pos2; 2]> {
        self.trait_de_longueur(h, LONGUEUR_CURSEUR)
    }

    /// Comme `trait_du_curseur`, avec un trait de `longueur` points (la loupe le dessine plus long).
    pub fn trait_de_longueur(&self, h: f64, longueur: f32) -> Option<[Pos2; 2]> {
        let centre = self.position_a(h)?;
        let (voisin, signe) = if h + DROITE_PAS <= DROITE_HAUT {
            (self.position_a(h + DROITE_PAS)?, 1.0)
        } else {
            (self.position_a(h - DROITE_PAS)?, -1.0)
        };
        let sens = (voisin - centre) * signe;
        if sens.length() < 1e-6 {
            return None;
        }
        let normale = vec2(-sens.y, sens.x).normalized() * longueur / 2.0;
        Some([centre - normale, centre + normale])
    }

    /// Curseur dont le trait est à portée de saisie de `point` (le plus proche s'ils le sont plusieurs).
    pub fn curseur_a(&self, point: Pos2, hauteurs: &Hauteurs) -> Option<Curseur> {
        hauteurs
            .curseurs()
            .filter_map(|(curseur, h)| {
                let [a, b] = self.trait_du_curseur(h)?;
                let distance = projeter_sur_segment(point, a, b).1;
                (distance <= SAISIE_PX).then_some((distance, curseur))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, curseur)| curseur)
    }

    /// Positions à l'écran du segment de droite compris entre `bas` et `haut` (m).
    pub fn points_entre(&self, bas: f64, haut: f64) -> Vec<Option<Pos2>> {
        let bas = bas.clamp(DROITE_BAS, DROITE_HAUT);
        let haut = haut.clamp(DROITE_BAS, DROITE_HAUT);
        if haut <= bas {
            return Vec::new();
        }
        let mut points = Vec::with_capacity(self.points.len());
        points.push(self.position_a(bas));
        for (i, &point) in self.points.iter().enumerate() {
            let h = DROITE_BAS + i as f64 * DROITE_PAS;
            if h > bas + 1e-9 && h < haut - 1e-9 {
                points.push(point);
            }
        }
        points.push(self.position_a(haut));
        points
    }

    /// Hauteurs des curseurs au repos.
    pub fn hauteurs_au_repos(&self) -> Hauteurs {
        self.repos.clone()
    }

    /// Le curseur existe-t-il encore sur cette trace ? Un indice de sommet garde de l'ancien état (annulation, sommet
    /// supprimé) peut ne plus désigner aucun curseur.
    fn a_le_curseur(&self, curseur: Curseur) -> bool {
        self.repos.de(curseur).is_some()
    }
}

/// Hauteurs des curseurs (m), au repos ou en direct.
#[derive(Clone, Debug, PartialEq)]
pub struct Hauteurs {
    pub pied: f64,
    /// Hauteurs des sommets : les posés (`poses`, dans l'ordre de la saisie) puis, s'il y en a un, le curseur en attente.
    pub sommets: Vec<f64>,
    /// Nombre de sommets posés.
    pub poses: usize,
}

impl Hauteurs {
    /// Bornes (m) de la droite verte visible : du pied au curseur le plus haut (posés et en attente).
    pub(crate) fn bornes_droite(&self) -> (f64, f64) {
        let haut = self.sommets.iter().copied().fold(self.pied, f64::max);
        (self.pied, haut)
    }

    /// Hauteur du curseur ; `None` s'il n'existe pas.
    pub(crate) fn de(&self, curseur: Curseur) -> Option<f64> {
        match curseur {
            Curseur::Pied => Some(self.pied),
            Curseur::Sommet(i) => self.sommets.get(i).copied(),
        }
    }

    /// Les curseurs et leur hauteur : le pied, puis les sommets.
    pub(crate) fn curseurs(&self) -> impl Iterator<Item = (Curseur, f64)> {
        std::iter::once((Curseur::Pied, self.pied)).chain(
            self.sommets
                .iter()
                .enumerate()
                .map(|(i, h)| (Curseur::Sommet(i), *h)),
        )
    }

    /// Même nombre de sommets, posés et en attente : les indices des curseurs désignent les mêmes curseurs.
    fn a_la_forme_de(&self, autres: &Self) -> bool {
        self.sommets.len() == autres.sommets.len() && self.poses == autres.poses
    }

    /// Hauteur du sommet `i` au-dessus du pied (m).
    pub(crate) fn hauteur_du_sommet(&self, i: usize) -> Option<f64> {
        Some(self.sommets.get(i)? - self.pied)
    }

    /// Les hauteurs avec le curseur `curseur` à `h`, bornée ; inchangées si le curseur n'existe pas.
    fn avec(&self, curseur: Curseur, h: f64) -> Self {
        let mut hauteurs = self.clone();
        match curseur {
            Curseur::Pied => hauteurs.pied = hauteur_du_pied_permise(h, &self.sommets),
            Curseur::Sommet(i) if i < self.sommets.len() => {
                hauteurs.sommets[i] = hauteur_permise(h, i, &self.sommets[..self.poses]);
            }
            Curseur::Sommet(_) => {}
        }
        hauteurs
    }

    /// Les hauteurs avec le curseur `curseur` déplacé de `delta` ; inchangées si le curseur n'existe pas.
    fn decale(&self, curseur: Curseur, delta: f64) -> Self {
        match self.de(curseur) {
            Some(h) => self.avec(curseur, h + delta),
            None => self.clone(),
        }
    }
}

/// Hauteurs au repos des curseurs de la mesure : pied à 0, sommets posés, puis le curseur en attente s'il y en a un.
fn hauteurs_de_la_mesure(mesure: &Mesure, calage: &Calage) -> Hauteurs {
    let mut sommets = mesure.longueurs_des_sommets(calage);
    let poses = sommets.len();
    sommets.extend(mesure.hauteur_du_curseur_en_attente(calage));
    Hauteurs {
        pied: 0.0,
        sommets,
        poses,
    }
}

fn points_de_la_droite(cadre: &Cadre, calage: &Calage, verticale: &Verticale) -> Vec<Option<Pos2>> {
    let nombre = ((DROITE_HAUT - DROITE_BAS) / DROITE_PAS).round() as usize + 1;
    (0..nombre)
        .map(|i| {
            let h = DROITE_BAS + i as f64 * DROITE_PAS;
            cadre.vers_ecran(direction_brute_a(calage, verticale, h))
        })
        .collect()
}

/// Paramètre (0 à 1) du point de `[a, b]` le plus proche de `p`, et distance de `p` à ce point.
pub(crate) fn projeter_sur_segment(p: Pos2, a: Pos2, b: Pos2) -> (f32, f32) {
    let ab = b - a;
    let longueur2 = ab.length_sq();
    let t = if longueur2 > 0.0 {
        ((p - a).dot(ab) / longueur2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (t, (p - (a + ab * t)).length())
}

// -- Gestes ------------------------------------------------------------------------------------------------------

/// Réglage d'un curseur en cours, gardé entre deux images.
#[derive(Clone, Debug, PartialEq)]
struct Reglage {
    photo: String,
    curseur: Curseur,
    /// Hauteurs des curseurs, avec celle du curseur réglé en direct.
    hauteurs: Hauteurs,
    /// Hauteur du curseur au début du geste.
    depart: f64,
    /// Écart (m) du curseur au pointeur qui le tient : ce que la molette a ajouté pendant le glisser.
    ecart: f64,
    /// Instant du dernier cran de molette ; `None` : réglage à la souris.
    molette: Option<f64>,
}

/// Curseur réglé à la molette : il la garde tant que le pointeur ne s'éloigne pas, même si le curseur a glissé sous lui.
#[derive(Clone, Debug, PartialEq)]
struct Engagement {
    photo: String,
    curseur: Curseur,
    pointeur: Pos2,
    /// Instant du dernier cran de molette.
    instant: f64,
}

fn id_engagement() -> Id {
    Id::unique("engagement_molette_hauteur")
}

/// Engagement de la molette sur cette trace, tant que le pointeur reste à portée de sa place au dernier cran et que le
/// curseur existe encore : Ctrl+Z peut avoir retiré un sommet sans que le pointeur bouge.
fn engagement_valide(
    contexte: &Context,
    trace: &Trace,
    pointeur: Option<Pos2>,
) -> Option<Engagement> {
    let engagement = contexte.data(|d| d.get_temp::<Option<Engagement>>(id_engagement()))??;
    let proche = pointeur?.distance(engagement.pointeur) <= SAISIE_PX;
    (proche && engagement.photo == trace.photo && trace.a_le_curseur(engagement.curseur))
        .then_some(engagement)
}

/// Curseur qui garde la molette : même photo, pointeur resté à portée de sa place au dernier cran.
fn curseur_engage(contexte: &Context, trace: &Trace, pointeur: Option<Pos2>) -> Option<Curseur> {
    engagement_valide(contexte, trace, pointeur).map(|e| e.curseur)
}

/// Ce que la loupe montre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SujetLoupe {
    /// Un curseur ; `molette` : réglé à la molette, la loupe est alors immobile.
    Curseur { curseur: Curseur, molette: bool },
    /// Le point de la droite saisi à la longueur `h` (m) du pied, pendant qu'on la pivote.
    Droite { h: f64 },
}

/// Ce que la loupe montre : le pivot de la droite, le curseur qu'on règle, ou, à la molette, celui qui l'a reçue il y a
/// moins de `DUREE_LOUPE_MOLETTE` tant que le pointeur ne s'éloigne pas.
pub fn sujet_de_la_loupe(contexte: &Context, trace: &Trace) -> Option<SujetLoupe> {
    if let Some(r) = reglage_de_la_trace(contexte, trace) {
        return Some(SujetLoupe::Curseur {
            curseur: r.curseur,
            molette: r.molette.is_some(),
        });
    }
    if let Some(p) =
        pivot_en_cours(contexte).filter(|p| p.photo == trace.photo && p.x_depart.is_some())
    {
        return Some(SujetLoupe::Droite { h: p.h });
    }
    let (pointeur, maintenant) = contexte.input(|i| (i.pointer.latest_pos(), i.time));
    let engagement = engagement_valide(contexte, trace, pointeur)?;
    let reste = DUREE_LOUPE_MOLETTE - (maintenant - engagement.instant);
    if reste <= 0.0 {
        return None;
    }
    contexte.request_repaint_after(std::time::Duration::from_secs_f64(reste));
    Some(SujetLoupe::Curseur {
        curseur: engagement.curseur,
        molette: true,
    })
}

fn id_reglage() -> Id {
    Id::unique("reglage_hauteur")
}

fn reglage_en_cours(contexte: &Context) -> Option<Reglage> {
    contexte.data(|d| d.get_temp::<Option<Reglage>>(id_reglage()))?
}

/// Réglage en cours sur cette trace : de cette photo, et dont les curseurs sont encore ceux de la trace (une mesure qui
/// change pendant le réglage, par Ctrl+Z, l'abandonne).
fn reglage_de_la_trace(contexte: &Context, trace: &Trace) -> Option<Reglage> {
    reglage_en_cours(contexte)
        .filter(|r| r.photo == trace.photo && r.hauteurs.a_la_forme_de(&trace.repos))
}

fn garder_reglage(contexte: &Context, reglage: Option<Reglage>) {
    contexte.data_mut(|d| d.insert_temp(id_reglage(), reglage));
}

/// Pivot de la droite en cours, gardé entre deux images.
#[derive(Clone, Debug, PartialEq)]
struct Pivot {
    photo: String,
    /// Inclinaison de la droite à l'appui (degrés).
    axe_depart: f64,
    /// Abscisse du pointeur au début du glisser ; `None` tant qu'il n'a pas commencé (simple appui).
    x_depart: Option<f32>,
    /// Longueur (m) du point saisi : la loupe le montre.
    h: f64,
}

fn id_pivot() -> Id {
    Id::unique("pivot_hauteur")
}

fn pivot_en_cours(contexte: &Context) -> Option<Pivot> {
    contexte.data(|d| d.get_temp::<Option<Pivot>>(id_pivot()))?
}

fn garder_pivot(contexte: &Context, pivot: Option<Pivot>) {
    contexte.data_mut(|d| d.insert_temp(id_pivot(), pivot));
}

/// Hauteurs à dessiner : celles du réglage en cours sur cette photo, sinon celles au repos.
pub fn hauteurs_affichees(contexte: &Context, trace: &Trace) -> Hauteurs {
    reglage_de_la_trace(contexte, trace).map_or_else(|| trace.hauteurs_au_repos(), |r| r.hauteurs)
}

/// Crans de molette (positifs en roulant vers le haut) d'un défilement `delta` : une ligne est un cran ; en points,
/// un cran entier à partir de 40 points, des fractions en deçà (pavé tactile).
fn crans(unite: MouseWheelUnit, delta: f32) -> f64 {
    match unite {
        MouseWheelUnit::Line | MouseWheelUnit::Page => f64::from(delta),
        MouseWheelUnit::Point if delta.abs() >= POINTS_PAR_CRAN => {
            f64::from((delta / POINTS_PAR_CRAN).round())
        }
        MouseWheelUnit::Point => f64::from(delta / POINTS_PAR_CRAN),
    }
}

/// Crans de molette reçus pendant cette image.
pub(crate) fn crans_de_l_image(ui: &Ui) -> f64 {
    ui.input(|i| {
        i.raw
            .events
            .iter()
            .filter_map(|e| match e {
                Event::MouseWheel { unit, delta, .. } => Some(crans(*unit, delta.y)),
                _ => None,
            })
            .sum()
    })
}

/// Lit le pointeur : règle les curseurs de la photo et enregistre le geste achevé. Vrai si le pointeur sert aux
/// curseurs pendant cette image (la visionneuse ne tourne, ne zoome ni ne vise alors). À appeler avant les gestes de
/// la visionneuse. `sur_la_photo` : le pointeur est sur la photo, sans rien par-dessus ; ailleurs, aucun geste ne commence.
pub fn saisir(
    ui: &Ui,
    trace: Option<&Trace>,
    sur_la_photo: bool,
    mesures: &mut Mesures,
    calage: &Calage,
) -> bool {
    let contexte = ui.ctx();
    let Some(trace) = trace else {
        garder_reglage(contexte, None);
        garder_pivot(contexte, None);
        return false;
    };
    // Un réglage commencé sur une autre photo, ou sur des curseurs qui ont changé, est abandonné.
    let mut reglage = reglage_de_la_trace(contexte, trace);
    let (pointeur, appui, maintenu, maintenant) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.time,
        )
    });
    let defilement = crans_de_l_image(ui);
    let repos = reglage.as_ref().map_or(&trace.repos, |r| &r.hauteurs);
    let survole = pointeur
        .filter(|_| sur_la_photo)
        .and_then(|p| trace.curseur_a(p, repos));
    let a_la_molette =
        survole.or_else(|| curseur_engage(contexte, trace, pointeur.filter(|_| sur_la_photo)));
    let mut occupe = false;
    if reglage.is_none()
        && appui
        && let Some(curseur) = survole
    {
        reglage = nouveau_reglage(trace, curseur, None);
        // La loupe d'une molette récente ne revient pas après le glisser.
        contexte.data_mut(|d| d.insert_temp(id_engagement(), None::<Engagement>));
    }
    if reglage.as_ref().is_some_and(|r| r.molette.is_none()) {
        occupe = true;
        if maintenu {
            suivre_la_souris(&mut reglage, trace, pointeur);
            affiner_a_la_molette(&mut reglage, trace, pointeur, defilement);
        } else if let Some(fini) = reglage.take() {
            enregistrer(mesures, calage, &fini, contexte);
        }
    } else if let (Some(curseur), true) = (a_la_molette, defilement != 0.0) {
        occupe = true;
        let place = survole
            .and(pointeur)
            .or_else(|| engagement_valide(contexte, trace, pointeur).map(|e| e.pointeur));
        if let Some(pointeur) = place {
            let engagement = Engagement {
                photo: trace.photo.clone(),
                curseur,
                pointeur,
                instant: maintenant,
            };
            contexte.data_mut(|d| d.insert_temp(id_engagement(), Some(engagement)));
        }
        reglage = reglage
            .take()
            .or_else(|| nouveau_reglage(trace, curseur, Some(maintenant)))
            .map(|mut r| {
                r.hauteurs = r
                    .hauteurs
                    .decale(r.curseur, defilement * trace.metres_par_cran);
                r.molette = Some(maintenant);
                r
            });
    }
    if let Some(r) = &reglage
        && let Some(dernier) = r.molette
    {
        occupe = true;
        let attente = ATTENTE_MOLETTE - (maintenant - dernier);
        if attente <= 0.0 {
            let fini = reglage.take().expect("réglage à la molette");
            enregistrer(mesures, calage, &fini, contexte);
        } else {
            contexte.request_repaint_after(std::time::Duration::from_secs_f64(attente));
        }
    }
    let corps = pointeur
        .filter(|_| sur_la_photo && survole.is_none() && reglage.is_none())
        .and_then(|p| trace.corps_a(p, &trace.repos));
    let mut pivot = pivot_en_cours(contexte).filter(|p| p.photo == trace.photo);
    if reglage.is_none() {
        occupe |= pivoter_la_droite(ui, trace, calage, mesures, &mut pivot, corps);
    }
    if survole.is_some() || reglage.is_some() {
        contexte.set_cursor_icon(CursorIcon::ResizeVertical);
    } else if corps.is_some() || pivot.is_some() {
        contexte.set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    garder_reglage(contexte, reglage);
    garder_pivot(contexte, pivot);
    occupe
}

/// Pivot de la droite par son corps : appui, glisser horizontal démultiplié (`DEGRES_PAR_POINT`), relâchement ; double
/// clic pour la remettre à la verticale. `corps` : longueur du point de la droite sous le pointeur. Vrai du début à la fin du geste,
/// image du relâchement comprise : la visionneuse ne tourne ni ne vise alors.
fn pivoter_la_droite(
    ui: &Ui,
    trace: &Trace,
    calage: &Calage,
    mesures: &mut Mesures,
    pivot: &mut Option<Pivot>,
    corps: Option<f64>,
) -> bool {
    let (pointeur, appui, maintenu, glisse, double_clic) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.is_decidedly_dragging(),
            i.pointer.button_double_clicked(PointerButton::Primary),
        )
    });
    if pivot.is_none()
        && appui
        && let Some(h) = corps
    {
        *pivot = Some(Pivot {
            photo: trace.photo.clone(),
            axe_depart: trace.axe,
            x_depart: None,
            h,
        });
    }
    let Some(p) = pivot.as_mut() else {
        return false;
    };
    if glisse && let Some(point) = pointeur {
        let nouveau_geste = p.x_depart.is_none();
        let glissement = f64::from(point.x - *p.x_depart.get_or_insert(point.x));
        // Sous le pied, la partie saisie part de l'autre côté : elle suit quand même la main.
        let sens = if p.h < 0.0 { -1.0 } else { 1.0 };
        let axe = p.axe_depart + sens * glissement * DEGRES_PAR_POINT;
        mesures.incliner_droite(calage, &trace.photo, axe, nouveau_geste);
        ui.ctx().request_repaint();
    }
    if !maintenu {
        let commence = p.x_depart.is_some();
        *pivot = None;
        if double_clic && !commence && est_inclinee(trace.axe) {
            mesures.incliner_droite(calage, &trace.photo, 0.0, true);
            ui.ctx().request_repaint();
        }
    }
    true
}

/// Réglage du curseur `curseur` à partir de sa hauteur au repos ; `None` si la trace n'a pas ce curseur.
fn nouveau_reglage(trace: &Trace, curseur: Curseur, molette: Option<f64>) -> Option<Reglage> {
    let hauteurs = trace.hauteurs_au_repos();
    Some(Reglage {
        photo: trace.photo.clone(),
        curseur,
        depart: hauteurs.de(curseur)?,
        ecart: 0.0,
        hauteurs,
        molette,
    })
}

fn suivre_la_souris(reglage: &mut Option<Reglage>, trace: &Trace, pointeur: Option<Pos2>) {
    let (Some(r), Some(p)) = (reglage.as_mut(), pointeur) else {
        return;
    };
    if let Some(h) = trace.hauteur_au_pointeur(p) {
        r.hauteurs = r.hauteurs.avec(r.curseur, h + r.ecart);
    }
}

/// Crans de molette reçus pendant qu'on tient le curseur : il s'écarte d'autant du pointeur, et garde cet écart si le
/// glisser continue.
fn affiner_a_la_molette(
    reglage: &mut Option<Reglage>,
    trace: &Trace,
    pointeur: Option<Pos2>,
    crans: f64,
) {
    let (Some(r), Some(p), true) = (reglage.as_mut(), pointeur, crans != 0.0) else {
        return;
    };
    r.hauteurs = r.hauteurs.decale(r.curseur, crans * trace.metres_par_cran);
    if let (Some(h), Some(au_pointeur)) = (r.hauteurs.de(r.curseur), trace.hauteur_au_pointeur(p)) {
        r.ecart = h - au_pointeur;
    }
}

/// Enregistre le geste achevé, s'il a déplacé le curseur.
fn enregistrer(mesures: &mut Mesures, calage: &Calage, fini: &Reglage, contexte: &Context) {
    let Some(h) = fini.hauteurs.de(fini.curseur) else {
        return;
    };
    if (h - fini.depart).abs() < 1e-3 {
        return;
    }
    match fini.curseur {
        Curseur::Sommet(indice) => mesures.poser_sommet(calage, &fini.photo, indice, h),
        Curseur::Pied => mesures.regler_pied(calage, &fini.photo, h),
    };
    contexte.request_repaint();
}

// -- Dessin ------------------------------------------------------------------------------------------------------

/// Droite verte et curseurs rouges de la mesure en cours sur cette photo.
///
/// Les étiquettes de valeur s'ajoutent à `posees`.
pub fn dessiner_droite(
    painter: &Painter,
    contexte: &Context,
    trace: &Trace,
    posees: &mut Etiquettes,
) {
    let hauteurs = hauteurs_affichees(contexte, trace);
    let pointeur = contexte.input(|i| i.pointer.latest_pos());
    let survol = pointeur.and_then(|p| trace.curseur_a(p, &hauteurs));
    let regle = reglage_de_la_trace(contexte, trace).map(|r| r.curseur);
    let pivote = pivot_en_cours(contexte).is_some_and(|p| p.photo == trace.photo);
    let sur_le_corps = survol.is_none()
        && regle.is_none()
        && pointeur.is_some_and(|p| trace.corps_a(p, &hauteurs).is_some());
    let epaisseur = if pivote || sur_le_corps {
        EPAISSEUR_DROITE_SURVOL
    } else {
        EPAISSEUR_DROITE
    };
    let (bas, haut) = hauteurs.bornes_droite();
    let points = trace.points_entre(bas, haut);
    trace_de_la_droite(painter, &points, epaisseur);
    for (curseur, h) in hauteurs.curseurs() {
        let actif = survol == Some(curseur) || regle == Some(curseur);
        dessiner_curseur(painter, trace, h, actif);
    }
    for (curseur, texte) in etiquettes(&hauteurs, regle) {
        let trait_ = hauteurs.de(curseur).and_then(|h| trace.trait_du_curseur(h));
        if let Some([_, bout]) = trait_ {
            etiquette(painter, bout, &texte, posees);
        }
    }
}

fn trace_de_la_droite(painter: &Painter, points: &[Option<Pos2>], epaisseur: f32) {
    for morceau in morceaux_visibles(points.iter().copied()) {
        tracer_morceau(painter, morceau, epaisseur);
    }
}

/// Un morceau de la droite verte, avec son ombre.
pub(crate) fn tracer_morceau(painter: &Painter, morceau: Vec<Pos2>, epaisseur: f32) {
    tracer_morceau_en(painter, morceau, epaisseur, VERT);
}

/// Un morceau de droite de la couleur `couleur`, avec son ombre.
pub(crate) fn tracer_morceau_en(
    painter: &Painter,
    morceau: Vec<Pos2>,
    epaisseur: f32,
    couleur: Color32,
) {
    painter.add(Shape::line(
        morceau.clone(),
        Stroke::new(epaisseur + 2.0, Color32::from_black_alpha(110)),
    ));
    painter.add(Shape::line(morceau, Stroke::new(epaisseur, couleur)));
}

/// Trait d'une mesure faite ou à l'arrêt, de la couleur `couleur` atténuée.
pub(crate) fn tracer_fixe(
    painter: &Painter,
    points: impl Iterator<Item = Option<Pos2>>,
    couleur: Color32,
) {
    let couleur = couleur.gamma_multiply(ATTENUATION_FIXE);
    for morceau in morceaux_visibles(points) {
        tracer_morceau_en(painter, morceau, EPAISSEUR_FIXE, couleur);
    }
}

/// Suites de points consécutifs visibles.
pub(crate) fn morceaux_visibles(points: impl Iterator<Item = Option<Pos2>>) -> Vec<Vec<Pos2>> {
    let mut morceaux: Vec<Vec<Pos2>> = Vec::new();
    let mut courant: Vec<Pos2> = Vec::new();
    for point in points {
        match point {
            Some(p) => courant.push(p),
            None if !courant.is_empty() => morceaux.push(std::mem::take(&mut courant)),
            None => {}
        }
    }
    if !courant.is_empty() {
        morceaux.push(courant);
    }
    morceaux.retain(|m| m.len() >= 2);
    morceaux
}

fn dessiner_curseur(painter: &Painter, trace: &Trace, h: f64, actif: bool) {
    let Some([a, b]) = trace.trait_du_curseur(h) else {
        return;
    };
    let epaisseur = if actif {
        EPAISSEUR_CURSEUR_SURVOL
    } else {
        EPAISSEUR_CURSEUR
    };
    trait_de_curseur(painter, [a, b], epaisseur, ROUGE);
}

pub(crate) fn trait_de_curseur(
    painter: &Painter,
    [a, b]: [Pos2; 2],
    epaisseur: f32,
    couleur: Color32,
) {
    painter.line_segment(
        [a, b],
        Stroke::new(epaisseur + 2.0, Color32::from_black_alpha(110)),
    );
    painter.line_segment([a, b], Stroke::new(epaisseur, couleur));
    painter.circle_filled(a + (b - a) * 0.5, RAYON_POINT, Color32::WHITE);
}

/// Étiquettes à afficher, chacune avec le curseur qui la porte, le curseur réglé en premier : la hauteur au-dessus du
/// pied de chaque sommet posé et du sommet qu'on règle même s'il n'est pas posé ; sans aucun sommet posé, le décalage
/// du pied pendant son réglage. Le pied qui bouge change en direct toutes les hauteurs.
pub(crate) fn etiquettes(hauteurs: &Hauteurs, regle: Option<Curseur>) -> Vec<(Curseur, String)> {
    let texte_du_sommet = |i: usize| {
        hauteurs
            .hauteur_du_sommet(i)
            .map(|h| (Curseur::Sommet(i), texte_de_la_hauteur(h)))
    };
    let regle_un_sommet = match regle {
        Some(Curseur::Sommet(i)) => texte_du_sommet(i),
        _ => None,
    };
    let posees = (0..hauteurs.poses)
        .filter(|i| regle != Some(Curseur::Sommet(*i)))
        .filter_map(texte_du_sommet);
    let mut etiquettes: Vec<_> = regle_un_sommet.into_iter().chain(posees).collect();
    if hauteurs.poses == 0 && regle == Some(Curseur::Pied) {
        let texte = format!("pied {} m", nombre_signe(hauteurs.pied, 2));
        etiquettes.push((Curseur::Pied, texte));
    }
    etiquettes
}

/// « 4,25 m » : valeur d'un sommet sur la photo (l'incertitude reste dans le panneau et la liste).
fn texte_de_la_hauteur(h: f64) -> String {
    format!("{} m", nombre(h, 2))
}

/// Texte à droite du trait d'un curseur, qui finit en `bout`.
fn etiquette(painter: &Painter, bout: Pos2, texte: &str, posees: &mut Etiquettes) {
    posees.ecrire(painter, texte, POLICE_ETIQUETTE, bout, |taille| {
        vec![Align2::LEFT_CENTER.anchor_size(bout + vec2(18.0, 0.0), taille)]
    });
}

/// Droite d'une mesure faite ou à l'arrêt, vue de la photo : du pied au plus haut sommet.
pub struct DroiteFixe<'a> {
    cadre: &'a Cadre,
    calage: &'a Calage,
    verticale: &'a Verticale,
    /// Hauteurs des sommets (m).
    hauteurs: Vec<f64>,
    /// La plus grande des hauteurs (m).
    haut: f64,
}

impl<'a> DroiteFixe<'a> {
    /// `None` sans hauteur.
    pub fn nouvelle(
        cadre: &'a Cadre,
        calage: &'a Calage,
        verticale: &'a Verticale,
        hauteurs: Vec<f64>,
    ) -> Option<Self> {
        let haut = hauteurs.iter().copied().max_by(f64::total_cmp)?;
        Some(Self {
            cadre,
            calage,
            verticale,
            hauteurs,
            haut,
        })
    }

    fn position_a(&self, h: f64) -> Option<Pos2> {
        self.cadre
            .vers_ecran(direction_brute_a(self.calage, self.verticale, h))
    }

    /// Bouts qu'aurait le curseur à la hauteur `h`, le premier à gauche de la droite, le second à droite : l'étiquette garde
    /// ainsi sa place quand l'outil s'arrête.
    fn curseur_a(&self, h: f64) -> Option<[Pos2; 2]> {
        // Le voisin donne le sens de la droite ; au bout, on regarde vers le bas.
        let signe = if h + DROITE_PAS <= self.haut {
            1.0
        } else {
            -1.0
        };
        let centre = self.position_a(h)?;
        let voisin = self.position_a(h + signe * DROITE_PAS)?;
        let sens = (voisin - centre) * signe as f32;
        if sens.length() < 1e-6 {
            return None;
        }
        let normale = vec2(-sens.y, sens.x).normalized() * LONGUEUR_CURSEUR / 2.0;
        Some([centre - normale, centre + normale])
    }

    /// La droite, sans curseur. Les valeurs s'écrivent ensuite ([`Self::etiqueter`]) : la mesure en cours choisit sa place
    /// avant elles.
    pub fn dessiner(&self, painter: &Painter) {
        let pas = (self.haut / DROITE_PAS).ceil().max(1.0) as usize;
        let points = (0..=pas).map(|i| self.position_a((i as f64 * DROITE_PAS).min(self.haut)));
        tracer_fixe(painter, points, VERT);
    }

    /// La hauteur de chaque sommet.
    pub fn etiqueter(&self, painter: &Painter, posees: &mut Etiquettes) {
        for &h in &self.hauteurs {
            if let Some([_, bout]) = self.curseur_a(h) {
                etiquette(painter, bout, &texte_de_la_hauteur(h), posees);
            }
        }
    }
}

/// Visées des autres photos, en pointillés bleus.
pub fn dessiner_traces(painter: &Painter, cadre: &Cadre, traces: &[Vec<Direction>]) {
    let trait_ = Stroke::new(2.0, COULEUR_ACCENT);
    for trace in traces {
        let points = trace.iter().map(|d| cadre.vers_ecran(*d));
        for morceau in morceaux_visibles(points) {
            painter.extend(Shape::dashed_line(
                &morceau,
                trait_,
                LONGUEUR_TIRET,
                ECART_TIRET,
            ));
        }
    }
}

/// Croix bleue sur la visée du pied.
pub fn dessiner_croix(painter: &Painter, cadre: &Cadre, visee: Direction) {
    let Some(c) = cadre.vers_ecran(visee) else {
        return;
    };
    for sens in [vec2(1.0, 1.0), vec2(1.0, -1.0)] {
        let demi: Vec2 = sens * DEMI_CROIX;
        painter.line_segment(
            [c - demi, c + demi],
            Stroke::new(4.0, Color32::from_black_alpha(120)),
        );
        painter.line_segment([c - demi, c + demi], Stroke::new(2.0, COULEUR_ACCENT));
    }
}

/// Largeur de l'image HD (pixels) pour 360° : celle de la fiche, sinon une valeur par défaut.
pub fn largeur_hd(largeur_fiche: Option<u32>) -> f64 {
    largeur_fiche.map_or(LARGEUR_HD_DEFAUT, f64::from)
}

/// Trace de la mesure courante sur une photo, si la mesure est active et que la photo porte une verticale.
pub fn trace_de_la_mesure_courante(
    cadre: &Cadre,
    mesures: &Mesures,
    preparations: &Preparations,
    photo: &str,
    largeur_hd: f64,
) -> Option<Trace> {
    if !mesures.active() {
        return None;
    }
    Trace::nouvelle(
        cadre,
        preparations.calage(),
        mesures.courante()?,
        photo,
        largeur_hd,
    )
}

#[cfg(test)]
mod tests {
    use coeur::hauteur::Direction;
    use eframe::egui::{
        FontId, Modifiers, MouseWheelSource, PointerButton, RawInput, TouchPhase, pos2,
    };

    use coeur::repere::{PointLocal, vers_geographique, vers_local};
    use geo::geodesie::LonLat;
    use services::panoramax::Photo;

    use super::*;
    use crate::mesures::mesure_hauteur::Mesures;
    use crate::photo::essais::{fiche_a_360, photo_pour_essai};

    const ZONE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 450.0));

    fn cadre() -> Cadre {
        let mut photo = photo_pour_essai(Some(0.0));
        photo.vue.lacet = 0.0;
        photo.vue.tangage = -0.1;
        Cadre {
            cap_mesure: 0.0,
            vue: photo.vue,
            zone: ZONE,
            rapport: 800.0 / 450.0,
        }
    }

    /// Verticale d'un pied à 10 m, vu 11° sous l'horizon, sur une photo sans calage.
    fn verticale() -> Verticale {
        Verticale {
            photo: "a".to_owned(),
            pied: Direction {
                cap: 0.0,
                elevation: -11.0,
            },
            distance: 10.0,
            axe: 0.0,
        }
    }

    fn sommet(i: usize) -> Curseur {
        Curseur::Sommet(i)
    }

    fn sujet(curseur: Curseur, molette: bool) -> SujetLoupe {
        SujetLoupe::Curseur { curseur, molette }
    }

    /// Trace de la photo « a » (sans passer par la triangulation) dont les curseurs de sommet sont à `sommets` m, les
    /// `poses` premiers posés.
    fn trace_a_sommets(sommets: &[f64], poses: usize) -> Trace {
        let cadre = cadre();
        let calage = Calage::default();
        let v = verticale();
        Trace {
            photo: "a".to_owned(),
            points: points_de_la_droite(&cadre, &calage, &v),
            repos: Hauteurs {
                pied: 0.0,
                sommets: sommets.to_vec(),
                poses,
            },
            metres_par_cran: metres_par_pixel_hd(&calage, &v, 5760.0),
            axe: v.axe,
        }
    }

    /// Mesures où la photo « a » porte un sommet posé ou, sans `sommet`, le curseur en attente à 2 m.
    fn trace_d_essai(sommet: Option<f64>) -> (Trace, Mesures) {
        let trace = trace_a_sommets(&[sommet.unwrap_or(2.0)], usize::from(sommet.is_some()));
        (trace, Mesures::default())
    }

    #[test]
    fn aller_retour_hauteur_ecran_hauteur() {
        let (trace, _) = trace_d_essai(Some(3.0));
        for h in [-1.5, 0.0, 0.7, 3.0, 8.4, 11.9] {
            let p = trace.position_a(h).expect("visible");
            let retour = trace.hauteur_au_pointeur(p).expect("projeté");
            assert!((retour - h).abs() < 1e-3, "{h} → {retour}");
        }
        // Un pointeur à côté de la droite se projette sur elle.
        let p = trace.position_a(2.0).unwrap() + vec2(5.0, 0.0);
        assert!((trace.hauteur_au_pointeur(p).unwrap() - 2.0).abs() < 0.15);
    }

    #[test]
    fn le_trait_du_curseur_est_perpendiculaire_a_la_droite_et_mesure_28_px() {
        let (trace, _) = trace_d_essai(Some(3.0));
        let [a, b] = trace.trait_du_curseur(3.0).unwrap();
        assert!(((b - a).length() - LONGUEUR_CURSEUR).abs() < 1e-3);
        let droite = trace.position_a(3.1).unwrap() - trace.position_a(3.0).unwrap();
        assert!((b - a).dot(droite).abs() < 1e-3 * (b - a).length() * droite.length());
        // Au bout de la droite, le trait se calcule vers le bas.
        assert!(trace.trait_du_curseur(DROITE_HAUT).is_some());
    }

    #[test]
    fn la_saisie_est_a_8_px_du_trait() {
        let (trace, _) = trace_d_essai(Some(3.0));
        let repos = &trace.hauteurs_au_repos();
        let [a, _] = trace.trait_du_curseur(3.0).unwrap();
        let centre = trace.position_a(3.0).unwrap();
        let hors_du_trait = a + (a - centre).normalized() * 7.0;
        assert_eq!(trace.curseur_a(hors_du_trait, repos), Some(sommet(0)));
        // Perpendiculairement au trait, à 7 px : saisi ; à 9 px : non.
        let sens = trace.position_a(3.1).unwrap() - centre;
        let dessus = centre + sens.normalized() * 7.0;
        let loin = centre + sens.normalized() * 9.0;
        assert_eq!(trace.curseur_a(dessus, repos), Some(sommet(0)));
        assert_eq!(trace.curseur_a(loin, repos), None);
        // Le pied (h = 0) est saisi à son tour.
        assert_eq!(
            trace.curseur_a(trace.position_a(0.0).unwrap(), repos),
            Some(Curseur::Pied)
        );
    }

    #[test]
    fn les_bornes_du_pied_et_du_sommet() {
        let h = Hauteurs {
            pied: 0.0,
            sommets: vec![1.0],
            poses: 1,
        };
        assert!((h.avec(Curseur::Pied, 5.0).pied - 0.95).abs() < 1e-12);
        assert_eq!(h.avec(Curseur::Pied, -5.0).pied, -2.0);
        assert_eq!(h.avec(sommet(0), 99.0).sommets[0], 12.0);
        assert_eq!(h.avec(sommet(0), 0.0).sommets[0], 0.05);
        // Un sommet à 3 m laisse le pied monter jusqu'à +2 m.
        let haut = Hauteurs {
            sommets: vec![3.0],
            ..h.clone()
        };
        assert_eq!(haut.avec(Curseur::Pied, 5.0).pied, 2.0);
        // Un curseur qui n'existe pas ne change rien.
        assert_eq!(h.avec(sommet(4), 3.0), h);
    }

    #[test]
    fn les_sommets_poses_s_arretent_a_5_cm_de_leurs_voisins_en_direct() {
        let h = Hauteurs {
            pied: 0.0,
            sommets: vec![1.0, 3.0, 2.0],
            poses: 2,
        };
        // Le sommet bas ne dépasse pas le haut ; le haut ne descend pas sous le bas.
        assert!((h.avec(sommet(0), 9.0).sommets[0] - 2.95).abs() < 1e-12);
        assert!((h.avec(sommet(1), 0.0).sommets[1] - 1.05).abs() < 1e-12);
        // Le curseur en attente passe par-dessus, mais pas à moins de 5 cm d'un sommet posé.
        assert_eq!(h.avec(sommet(2), 9.0).sommets[2], 9.0);
        assert!((h.avec(sommet(2), 1.02).sommets[2] - 1.05).abs() < 1e-12);
        assert!((h.avec(sommet(2), 0.98).sommets[2] - 0.95).abs() < 1e-12);
        // Le pied reste sous le plus bas sommet, en attente compris.
        let bas = Hauteurs {
            sommets: vec![1.0, 3.0, 0.5],
            ..h.clone()
        };
        assert!((bas.avec(Curseur::Pied, 5.0).pied - 0.45).abs() < 1e-12);
    }

    #[test]
    fn un_cran_de_molette_est_un_pixel_hd() {
        assert_eq!(crans(MouseWheelUnit::Line, 1.0), 1.0);
        assert_eq!(crans(MouseWheelUnit::Point, 40.0), 1.0);
        assert_eq!(crans(MouseWheelUnit::Point, -80.0), -2.0);
        assert!((crans(MouseWheelUnit::Point, 10.0) - 0.25).abs() < 1e-9);
        let (trace, _) = trace_d_essai(Some(3.0));
        // Un pixel HD (2π / 5760) à 10 m, sous un angle de 11° : environ 1,1 cm.
        assert!(
            trace.metres_par_cran > 0.010 && trace.metres_par_cran < 0.013,
            "{}",
            trace.metres_par_cran
        );
    }

    #[test]
    fn la_droite_partiellement_hors_vue_est_coupee() {
        let mut cadre = cadre();
        // Vue baissée : le haut de la droite sort de l'écran en restant devant la caméra ; vue tournée de 100° : tout
        // est derrière.
        cadre.vue.lacet = 100.0_f64.to_radians();
        let points = points_de_la_droite(&cadre, &Calage::default(), &verticale());
        assert!(points.iter().all(Option::is_none));
        assert!(morceaux_visibles(points.into_iter()).is_empty());
        // Une suite avec un trou donne deux morceaux.
        let a = Some(pos2(0.0, 0.0));
        let b = Some(pos2(1.0, 1.0));
        let morceaux = morceaux_visibles([a, b, None, a, b, a].into_iter());
        assert_eq!(morceaux.len(), 2);
        assert_eq!(morceaux[1].len(), 3);
    }

    #[test]
    fn la_direction_depuis_l_ecran_est_l_inverse_du_dessin() {
        let cadre = cadre();
        let d = Direction {
            cap: 5.0,
            elevation: -8.0,
        };
        let retour = cadre.depuis_ecran(cadre.vers_ecran(d).unwrap());
        assert!((retour.cap - d.cap).abs() < 1e-3 && (retour.elevation - d.elevation).abs() < 1e-3);
    }

    // -- Gestes réels dans egui ------------------------------------------------------------------------------

    fn evenement_pointeur(p: Pos2, appuye: Option<bool>) -> Vec<Event> {
        let mut evenements = vec![Event::PointerMoved(p)];
        if let Some(appuye) = appuye {
            evenements.push(Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed: appuye,
                modifiers: Modifiers::NONE,
            });
        }
        evenements
    }

    /// Une image de `saisir` avec ces événements ; retourne si le pointeur est pris par les curseurs.
    fn une_image(
        contexte: &Context,
        trace: &Trace,
        mesures: &mut Mesures,
        evenements: Vec<Event>,
        temps: f64,
    ) -> bool {
        let mut pris = false;
        let entree = RawInput {
            events: evenements,
            time: Some(temps),
            screen_rect: Some(ZONE),
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            pris = saisir(ui, Some(trace), true, mesures, &Calage::default());
        });
        sortie.textures_delta.clear();
        pris
    }

    #[test]
    fn glisser_un_curseur_le_regle_en_direct_et_pas_de_rotation() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let depart = trace.position_a(3.0).unwrap();
        let arrivee = trace.position_a(5.0).unwrap();
        assert!(une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(depart, Some(true)),
            0.0
        ));
        assert!(une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(arrivee, None),
            0.1
        ));
        let direct = reglage_en_cours(&contexte).expect("réglage en cours");
        assert_eq!(direct.curseur, sommet(0));
        assert!(
            (direct.hauteurs.sommets[0] - 5.0).abs() < 0.02,
            "{direct:?}"
        );
        // Le relâchement achève le geste : le pointeur est encore pris cette image-là.
        assert!(une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(arrivee, Some(false)),
            0.2
        ));
        assert!(reglage_en_cours(&contexte).is_none());
        // Un appui hors des curseurs ne prend rien : la visionneuse tourne.
        let loin = pos2(50.0, 50.0);
        assert!(!une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(loin, Some(true)),
            0.3
        ));
    }

    #[test]
    fn la_molette_sur_un_curseur_regle_puis_enregistre_apres_300_ms() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let sur = trace.position_a(3.0).unwrap();
        let cran = |temps| {
            let mut e = evenement_pointeur(sur, None);
            e.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
            (e, temps)
        };
        let (e, t) = cran(0.0);
        assert!(une_image(&contexte, &trace, &mut mesures, e, t));
        let apres_un = reglage_en_cours(&contexte).expect("réglage à la molette");
        assert!(apres_un.molette.is_some());
        assert!(apres_un.hauteurs.sommets[0] > 3.0, "{apres_un:?}");
        let (e, t) = cran(0.1);
        une_image(&contexte, &trace, &mut mesures, e, t);
        let apres_deux = reglage_en_cours(&contexte).unwrap();
        assert!(apres_deux.hauteurs.sommets[0] > apres_un.hauteurs.sommets[0]);
        // Sans nouveau cran, le réglage reste 300 ms puis s'achève.
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(sur, None),
            0.3,
        );
        assert!(reglage_en_cours(&contexte).is_some());
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(sur, None),
            0.5,
        );
        assert!(reglage_en_cours(&contexte).is_none());
    }

    #[test]
    fn la_molette_affine_un_curseur_tenu_et_le_glisser_garde_l_ecart() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let (bas, haut) = (
            trace.position_a(3.0).unwrap(),
            trace.position_a(4.0).unwrap(),
        );
        let hauteur = |contexte: &Context| reglage_en_cours(contexte).unwrap().hauteurs.sommets[0];
        let appui = evenement_pointeur(bas, Some(true));
        une_image(&contexte, &trace, &mut mesures, appui, 0.0);
        let tenu = hauteur(&contexte);
        let mut cran = evenement_pointeur(bas, None);
        cran.push(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 5.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        assert!(une_image(&contexte, &trace, &mut mesures, cran, 0.1));
        let ajout = 5.0 * trace.metres_par_cran;
        assert!((hauteur(&contexte) - tenu - ajout).abs() < 1e-9);
        // Souris immobile : le curseur reste où la molette l'a mis.
        une_image(&contexte, &trace, &mut mesures, Vec::new(), 0.2);
        assert!((hauteur(&contexte) - tenu - ajout).abs() < 1e-9);
        let suite = evenement_pointeur(haut, None);
        une_image(&contexte, &trace, &mut mesures, suite, 0.3);
        let attendue = trace.hauteur_au_pointeur(haut).unwrap() + ajout;
        assert!((hauteur(&contexte) - attendue).abs() < 1e-9);
    }

    #[test]
    fn la_molette_hors_des_curseurs_ne_prend_pas_le_pointeur() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let mut e = evenement_pointeur(pos2(40.0, 40.0), None);
        e.push(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        assert!(!une_image(&contexte, &trace, &mut mesures, e, 0.0));
        assert!(reglage_en_cours(&contexte).is_none());
    }

    fn un_cran(p: Pos2) -> Vec<Event> {
        let mut e = evenement_pointeur(p, None);
        e.push(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        e
    }

    /// Le curseur glisse sous un pointeur immobile : la molette continue de le régler, sans passer au zoom, jusqu'à ce
    /// que le pointeur s'éloigne.
    #[test]
    fn la_molette_garde_le_curseur_qui_s_eloigne_du_pointeur() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let sur = trace.position_a(3.0).unwrap();
        for n in 0..60 {
            let temps = f64::from(n) * 0.1;
            assert!(
                une_image(&contexte, &trace, &mut mesures, un_cran(sur), temps),
                "cran {n}"
            );
        }
        let reglage = reglage_en_cours(&contexte).unwrap();
        let gagne = reglage.hauteurs.sommets[0] - 3.0;
        assert!((gagne - 60.0 * trace.metres_par_cran).abs() < 1e-9);
        assert_eq!(
            trace.curseur_a(sur, &reglage.hauteurs),
            None,
            "hors de portée"
        );
        // Série enregistrée, pointeur immobile : toujours engagé ; éloigné : la molette revient à la visionneuse.
        une_image(&contexte, &trace, &mut mesures, Vec::new(), 7.0);
        assert_eq!(
            curseur_engage(&contexte, &trace, Some(sur)),
            Some(sommet(0))
        );
        let loin = pos2(40.0, 40.0);
        assert!(!une_image(
            &contexte,
            &trace,
            &mut mesures,
            un_cran(loin),
            8.0
        ));
    }

    #[test]
    fn la_loupe_est_visible_pendant_le_glisser_et_plus_apres() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let depart = trace.position_a(3.0).unwrap();
        let arrivee = trace.position_a(5.0).unwrap();
        assert_eq!(sujet_de_la_loupe(&contexte, &trace), None);
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(depart, Some(true)),
            0.0,
        );
        assert_eq!(
            sujet_de_la_loupe(&contexte, &trace),
            Some(sujet(sommet(0), false))
        );
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(arrivee, None),
            0.1,
        );
        assert_eq!(
            sujet_de_la_loupe(&contexte, &trace),
            Some(sujet(sommet(0), false))
        );
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(arrivee, Some(false)),
            0.2,
        );
        assert_eq!(sujet_de_la_loupe(&contexte, &trace), None);
    }

    #[test]
    fn la_loupe_de_la_molette_reste_1_5_s_ou_jusqu_a_l_eloignement_du_pointeur() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let sur = trace.position_a(3.0).unwrap();
        une_image(&contexte, &trace, &mut mesures, un_cran(sur), 0.0);
        assert_eq!(
            sujet_de_la_loupe(&contexte, &trace),
            Some(sujet(sommet(0), true))
        );
        // Le réglage est enregistré à 300 ms ; la loupe reste, immobile (molette).
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(sur, None),
            0.5,
        );
        assert!(reglage_en_cours(&contexte).is_none());
        assert_eq!(
            sujet_de_la_loupe(&contexte, &trace),
            Some(sujet(sommet(0), true))
        );
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(sur, None),
            1.4,
        );
        assert!(sujet_de_la_loupe(&contexte, &trace).is_some());
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(sur, None),
            1.6,
        );
        assert_eq!(sujet_de_la_loupe(&contexte, &trace), None);
        // Un nouveau cran la rouvre ; le pointeur qui s'éloigne la ferme aussitôt.
        une_image(&contexte, &trace, &mut mesures, un_cran(sur), 2.0);
        assert!(sujet_de_la_loupe(&contexte, &trace).is_some());
        une_image(
            &contexte,
            &trace,
            &mut mesures,
            evenement_pointeur(pos2(40.0, 40.0), None),
            2.7,
        );
        assert_eq!(sujet_de_la_loupe(&contexte, &trace), None);
    }

    /// Curseur caché par le panneau ou la carte : ni l'appui ni la molette ne le prennent.
    #[test]
    fn un_curseur_hors_de_la_photo_ne_se_saisit_pas() {
        let (trace, mut mesures) = trace_d_essai(Some(3.0));
        let contexte = Context::default();
        let sur = trace.position_a(3.0).unwrap();
        for evenements in [evenement_pointeur(sur, Some(true)), un_cran(sur)] {
            let entree = RawInput {
                events: evenements,
                screen_rect: Some(ZONE),
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                let calage = Calage::default();
                assert!(!saisir(ui, Some(&trace), false, &mut mesures, &calage));
            });
            sortie.textures_delta.clear();
        }
        assert!(reglage_en_cours(&contexte).is_none());
    }

    // -- Plusieurs sommets ---------------------------------------------------------------------------------------

    /// Essai à deux photos dont la photo « a » porte un sommet posé à 3 m et un curseur en attente (ajouté).
    fn essai_avec_un_curseur_en_attente() -> Essai {
        let mut essai = Essai::nouveau();
        let calage = essai.preparations.calage();
        assert!(essai.mesures.poser_sommet(calage, "a", 0, 3.0));
        assert!(essai.mesures.ajouter_sommet());
        essai.mesures.actualiser(&essai.preparations);
        essai
    }

    #[test]
    fn le_curseur_en_attente_a_deja_le_rouge_des_autres() {
        let essai = essai_avec_un_curseur_en_attente();
        let trace = essai.trace();
        let ecran = RawInput {
            screen_rect: Some(ZONE),
            ..RawInput::default()
        };
        let mut sortie = Context::default().run_ui(ecran, |ui| {
            dessiner_droite(ui.painter(), ui.ctx(), &trace, &mut Etiquettes::default());
        });
        sortie.textures_delta.clear();
        let rouges = sortie.shapes.iter().filter(|forme| {
            matches!(&forme.shape, Shape::LineSegment { stroke, .. } if stroke.color == ROUGE)
        });
        assert_eq!(rouges.count(), 3, "le pied, le sommet posé et le suivant");
    }

    #[test]
    fn glisser_le_curseur_en_attente_pose_le_second_sommet_sans_bouger_le_premier() {
        let mut essai = essai_avec_un_curseur_en_attente();
        let contexte = Context::default();
        let premier = essai.mesures.courante().unwrap().saisie.sommets[0].clone();
        let repos = essai.trace().hauteurs_au_repos();
        assert_eq!(repos.poses, 1);
        assert_eq!(repos.sommets.len(), 2);
        let depart = essai.trace().position_a(repos.sommets[1]).unwrap();
        let arrivee = essai.trace().position_a(5.0).unwrap();
        assert!(essai.image(&contexte, evenement_pointeur(depart, Some(true)), 0.0));
        assert_eq!(reglage_en_cours(&contexte).unwrap().curseur, sommet(1));
        essai.image(&contexte, evenement_pointeur(arrivee, None), 0.1);
        essai.image(&contexte, evenement_pointeur(arrivee, Some(false)), 0.2);
        let saisie = &essai.mesures.courante().unwrap().saisie;
        assert_eq!(saisie.sommets.len(), 2);
        assert!(!saisie.ajout, "le curseur en attente est posé");
        assert_eq!(
            saisie.sommets[0], premier,
            "le premier sommet n'a pas bougé"
        );
        let longueurs = essai
            .mesures
            .courante()
            .unwrap()
            .longueurs_des_sommets(essai.preparations.calage());
        assert!((longueurs[0] - 3.0).abs() < 1e-6, "{longueurs:?}");
        assert!((longueurs[1] - 5.0).abs() < 0.02, "{longueurs:?}");
    }

    /// Ctrl+Z retire un sommet pendant que la molette le garde engagé et que le pointeur ne bouge pas : l'indice
    /// périmé ne désigne plus aucun curseur, sans panique ni geste fantôme.
    #[test]
    fn un_indice_perime_apres_ctrl_z_ne_fait_pas_de_panique() {
        let deux = trace_a_sommets(&[1.0, 3.0], 2);
        let un = trace_a_sommets(&[1.0], 1);
        let mut mesures = Mesures::default();
        let contexte = Context::default();
        // La molette engage le second sommet, puis son réglage est enregistré.
        let sur = deux.position_a(3.0).unwrap();
        une_image(&contexte, &deux, &mut mesures, un_cran(sur), 0.0);
        une_image(
            &contexte,
            &deux,
            &mut mesures,
            evenement_pointeur(sur, None),
            0.5,
        );
        assert_eq!(curseur_engage(&contexte, &deux, Some(sur)), Some(sommet(1)));
        // Le sommet est retiré : même pointeur, mêmes crans, trace à un seul sommet.
        assert_eq!(curseur_engage(&contexte, &un, Some(sur)), None);
        assert!(!une_image(&contexte, &un, &mut mesures, un_cran(sur), 1.0));
        assert!(reglage_en_cours(&contexte).is_none());
        assert_eq!(sujet_de_la_loupe(&contexte, &un), None);
    }

    /// Un réglage en cours quand la mesure change (Ctrl+Z) est abandonné, sans enregistrer sur un autre curseur.
    #[test]
    fn un_reglage_en_cours_est_abandonne_quand_les_curseurs_changent() {
        let deux = trace_a_sommets(&[1.0, 3.0], 2);
        let un = trace_a_sommets(&[1.0], 1);
        let mut mesures = Mesures::default();
        let contexte = Context::default();
        let depart = deux.position_a(3.0).unwrap();
        assert!(une_image(
            &contexte,
            &deux,
            &mut mesures,
            evenement_pointeur(depart, Some(true)),
            0.0
        ));
        assert_eq!(reglage_en_cours(&contexte).unwrap().curseur, sommet(1));
        let ailleurs = un.position_a(2.0).unwrap();
        assert!(!une_image(
            &contexte,
            &un,
            &mut mesures,
            evenement_pointeur(ailleurs, None),
            0.1
        ));
        assert!(reglage_en_cours(&contexte).is_none());
        assert_eq!(hauteurs_affichees(&contexte, &un), un.hauteurs_au_repos());
    }

    #[test]
    fn le_curseur_saisi_est_le_plus_proche_parmi_le_pied_et_tous_les_sommets() {
        let trace = trace_a_sommets(&[1.0, 3.0, 6.0], 3);
        let repos = trace.hauteurs_au_repos();
        for (h, attendu) in [
            (0.0, Curseur::Pied),
            (1.0, sommet(0)),
            (3.0, sommet(1)),
            (6.0, sommet(2)),
        ] {
            let sur = trace.position_a(h).unwrap();
            assert_eq!(trace.curseur_a(sur, &repos), Some(attendu), "à {h} m");
        }
    }

    // -- Pivot de la droite ----------------------------------------------------------------------------------

    const ORIGINE: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.322,
    };
    /// Pied de l'objet, en (est, nord) de l'origine ; les photos visent à 2 m de hauteur de caméra.
    const PIED: (f64, f64) = (0.0, 15.0);
    /// Longueur (m) du point saisi.
    const SAISI: f64 = 8.0;

    fn photo(id: &str, est: f64, nord: f64) -> Photo {
        Photo {
            id: id.to_owned(),
            position: vers_geographique(PointLocal { est, nord }, ORIGINE),
            ..fiche_a_360(Some(0.0))
        }
    }

    fn viser_le_pied(depuis: &Photo) -> Direction {
        let local = vers_local(
            vers_geographique(
                PointLocal {
                    est: PIED.0,
                    nord: PIED.1,
                },
                ORIGINE,
            ),
            depuis.position,
        );
        Direction {
            cap: local.est.atan2(local.nord).to_degrees().rem_euclid(360.0),
            elevation: (-2.0_f64).atan2(local.est.hypot(local.nord)).to_degrees(),
        }
    }

    /// Mesure de deux photos visant le même pied, avec droite sur « a » ; sa trace se refait à chaque image.
    struct Essai {
        mesures: Mesures,
        preparations: Preparations,
    }

    impl Essai {
        fn nouveau() -> Self {
            let (a, b) = (photo("a", 0.0, 0.0), photo("b", 10.0, 3.0));
            let mut essai = Self {
                mesures: Mesures::default(),
                preparations: Preparations::default(),
            };
            essai.mesures.poser_visee(&a, viser_le_pied(&a));
            essai.mesures.poser_visee(&b, viser_le_pied(&b));
            essai.mesures.actualiser(&essai.preparations);
            essai
                .mesures
                .poser_sommet(essai.preparations.calage(), "a", 0, 10.0);
            essai.mesures.actualiser(&essai.preparations);
            essai
        }

        fn trace(&self) -> Trace {
            let mesure = self.mesures.courante().expect("mesure");
            Trace::nouvelle(&cadre(), self.preparations.calage(), mesure, "a", 5760.0)
                .expect("droite sur la photo « a »")
        }

        fn axe(&self) -> f64 {
            self.mesures.courante().unwrap().visee("a").unwrap().axe
        }

        /// Une image de `saisir` sur la trace actuelle, puis le recalcul qui suit les gestes.
        fn image(&mut self, contexte: &Context, evenements: Vec<Event>, temps: f64) -> bool {
            let trace = self.trace();
            let pris = une_image(contexte, &trace, &mut self.mesures, evenements, temps);
            self.mesures.actualiser(&self.preparations);
            pris
        }
    }

    #[test]
    fn a_l_arret_la_droite_est_fine_et_attenuee_sans_curseur() {
        let essai = Essai::nouveau();
        let calcul = &essai.mesures.courante().expect("mesure").calcul;
        let verticale = calcul.verticale("a").expect("droite sur la photo « a »");
        let (cadre, calage) = (cadre(), essai.preparations.calage());
        let droite = DroiteFixe::nouvelle(&cadre, calage, verticale, vec![10.0]).expect("sommet");
        let mut sortie = Context::default().run_ui(RawInput::default(), |ui| {
            droite.dessiner(ui.painter());
        });
        sortie.textures_delta.clear();
        // L'ombre, puis le trait : rien d'autre.
        let traits: Vec<_> = sortie
            .shapes
            .iter()
            .filter(|forme| !matches!(forme.shape, Shape::Noop))
            .map(|forme| match &forme.shape {
                Shape::Path(trait_) => trait_.stroke.clone(),
                autre => panic!("ni curseur ni point : {autre:?}"),
            })
            .collect();
        let vert = Stroke::new(EPAISSEUR_FIXE, VERT.gamma_multiply(ATTENUATION_FIXE));
        assert_eq!(traits.len(), 2);
        assert_eq!(traits[1], vert.into());
    }

    /// Glisse la droite saisie à la longueur `h` de `points` vers la droite ; l'appui est à 5 points de la droite.
    /// Le glisser se mesure depuis la première image où il est reconnu.
    fn glisser_la_droite(essai: &mut Essai, contexte: &Context, h: f64, points: f32) {
        let depart = essai.trace().position_a(h).expect("visible") + vec2(5.0, 0.0);
        let reconnu = depart + vec2(10.0_f32.copysign(points), 0.0);
        let arrivee = reconnu + vec2(points, 0.0);
        assert!(essai.image(contexte, evenement_pointeur(depart, Some(true)), 0.0));
        assert!(essai.image(contexte, evenement_pointeur(reconnu, None), 0.1));
        assert_eq!(
            essai.axe(),
            0.0,
            "la droite ne saute pas au début du glisser"
        );
        assert!(essai.image(contexte, evenement_pointeur(arrivee, None), 0.2));
    }

    #[test]
    fn le_glisser_incline_la_droite_doucement_et_se_defait_d_un_coup() {
        let mut essai = Essai::nouveau();
        let contexte = Context::default();
        glisser_la_droite(&mut essai, &contexte, SAISI, 100.0);
        assert!((essai.axe() - 1.0).abs() < 1e-6, "{}", essai.axe());
        // La loupe montre le point saisi pendant le pivot, plus après le relâchement.
        let sujet = sujet_de_la_loupe(&contexte, &essai.trace());
        assert!(
            matches!(sujet, Some(SujetLoupe::Droite { h }) if (h - SAISI).abs() < 0.2),
            "{sujet:?}"
        );
        assert!(essai.image(
            &contexte,
            evenement_pointeur(pos2(400.0, 200.0), Some(false)),
            0.3
        ));
        assert!(pivot_en_cours(&contexte).is_none());
        assert_eq!(sujet_de_la_loupe(&contexte, &essai.trace()), None);
        // Un seul Ctrl+Z défait tout le glisser, et rien d'autre.
        essai.mesures.annuler();
        essai.mesures.actualiser(&essai.preparations);
        assert_eq!(essai.axe(), 0.0);
        assert_eq!(essai.mesures.courante().unwrap().saisie.visees.len(), 2);
        // Le geste suivant ne reste pas pris : un appui ailleurs rend le pointeur à la visionneuse.
        assert!(!essai.image(
            &contexte,
            evenement_pointeur(pos2(50.0, 50.0), Some(true)),
            0.4
        ));
    }

    #[test]
    fn la_douceur_du_glisser_ne_depend_pas_de_l_endroit_saisi() {
        for (h, points, attendu) in [
            (0.8, 100.0, 1.0),
            (4.0, 100.0, 1.0),
            (SAISI, 100.0, 1.0),
            (SAISI, -50.0, -0.5),
        ] {
            let mut essai = Essai::nouveau();
            glisser_la_droite(&mut essai, &Context::default(), h, points);
            assert!(
                (essai.axe() - attendu).abs() < 1e-6,
                "saisie à {h} m : {}",
                essai.axe()
            );
        }
    }

    #[test]
    fn un_clic_simple_sur_la_droite_est_sans_effet_mais_prend_le_pointeur() {
        let mut essai = Essai::nouveau();
        let contexte = Context::default();
        let avant = essai.mesures.courante().unwrap().saisie.clone();
        let sur = essai.trace().position_a(SAISI).unwrap();
        assert!(essai.image(&contexte, evenement_pointeur(sur, Some(true)), 0.0));
        // Le relâchement du clic ne pose pas non plus de visée.
        assert!(essai.image(&contexte, evenement_pointeur(sur, Some(false)), 0.05));
        assert_eq!(essai.mesures.courante().unwrap().saisie, avant);
        essai.mesures.annuler();
        assert!(essai.mesures.courante().unwrap().saisie.sommets.is_empty());
    }

    #[test]
    fn un_double_clic_sur_la_droite_la_remet_a_la_verticale() {
        let mut essai = Essai::nouveau();
        let contexte = Context::default();
        essai
            .mesures
            .incliner_droite(essai.preparations.calage(), "a", 12.0, true);
        essai.mesures.actualiser(&essai.preparations);
        let sur = essai.trace().position_a(SAISI).unwrap();
        for (appuye, temps) in [(true, 0.0), (false, 0.05), (true, 0.1), (false, 0.15)] {
            assert!(essai.image(&contexte, evenement_pointeur(sur, Some(appuye)), temps));
        }
        assert_eq!(essai.axe(), 0.0);
        // Sur une droite déjà verticale, le double clic ne mémorise rien : Ctrl+Z défait la remise à la verticale.
        let droite = essai.trace().position_a(SAISI).unwrap();
        for (appuye, temps) in [(true, 1.0), (false, 1.05), (true, 1.1), (false, 1.15)] {
            essai.image(&contexte, evenement_pointeur(droite, Some(appuye)), temps);
        }
        essai.mesures.annuler();
        essai.mesures.actualiser(&essai.preparations);
        assert_eq!(essai.axe(), 12.0);
    }

    #[test]
    fn le_curseur_est_prioritaire_sur_le_corps_de_la_droite() {
        let mut essai = Essai::nouveau();
        let contexte = Context::default();
        essai
            .mesures
            .poser_sommet(essai.preparations.calage(), "a", 0, 3.0);
        essai.mesures.actualiser(&essai.preparations);
        let sur_le_curseur = essai.trace().position_a(3.0).unwrap();
        assert!(essai.image(
            &contexte,
            evenement_pointeur(sur_le_curseur, Some(true)),
            0.0
        ));
        assert!(reglage_en_cours(&contexte).is_some());
        assert!(pivot_en_cours(&contexte).is_none());
    }

    #[test]
    fn le_corps_de_la_droite_se_saisit_a_8_px() {
        let essai = Essai::nouveau();
        let trace = essai.trace();
        let hauteurs = trace.hauteurs_au_repos();
        let haut = trace.position_a(SAISI).unwrap();
        assert!(
            trace
                .corps_a(haut, &hauteurs)
                .is_some_and(|h| (h - SAISI).abs() < 0.1)
        );
        assert!(trace.corps_a(haut + vec2(7.0, 0.0), &hauteurs).is_some());
        assert!(trace.corps_a(haut + vec2(12.0, 0.0), &hauteurs).is_none());
        let sous_pied = trace.position_a(-1.0).unwrap();
        assert!(trace.corps_a(sous_pied, &hauteurs).is_none());
        let au_dessus = trace.position_a(11.0).unwrap();
        assert!(trace.corps_a(au_dessus, &hauteurs).is_none());
    }

    #[test]
    fn la_droite_ne_se_saisit_pas_hors_de_la_photo_et_la_molette_reste_au_zoom() {
        let mut essai = Essai::nouveau();
        let contexte = Context::default();
        let haut = essai.trace().position_a(SAISI).unwrap();
        let trace = essai.trace();
        let entree = RawInput {
            events: evenement_pointeur(haut, Some(true)),
            screen_rect: Some(ZONE),
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            let calage = Calage::default();
            assert!(!saisir(
                ui,
                Some(&trace),
                false,
                &mut essai.mesures,
                &calage
            ));
        });
        sortie.textures_delta.clear();
        assert!(pivot_en_cours(&contexte).is_none());
        // La molette sur la droite, hors des curseurs : au zoom de la visionneuse.
        assert!(!essai.image(&contexte, un_cran(haut), 1.0));
        assert!(reglage_en_cours(&contexte).is_none());
    }

    #[test]
    fn le_pivot_est_abandonne_quand_la_trace_disparait() {
        let mut essai = Essai::nouveau();
        let contexte = Context::default();
        let haut = essai.trace().position_a(SAISI).unwrap();
        essai.image(&contexte, evenement_pointeur(haut, Some(true)), 0.0);
        assert!(pivot_en_cours(&contexte).is_some());
        let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
            assert!(!saisir(
                ui,
                None,
                true,
                &mut essai.mesures,
                &Calage::default()
            ));
        });
        sortie.textures_delta.clear();
        assert!(pivot_en_cours(&contexte).is_none());
    }

    #[test]
    fn les_etiquettes_donnent_la_hauteur_de_chaque_sommet_pose_et_celle_du_sommet_regle() {
        let h = Hauteurs {
            pied: 0.1,
            sommets: vec![4.0, 2.0, 1.0],
            poses: 2,
        };
        let textes = |regle| etiquettes(&h, regle);
        // Les sommets posés, le pied qui bouge changeant toutes les hauteurs en direct ; pas le curseur en attente.
        assert_eq!(
            textes(None),
            vec![
                (sommet(0), "3,90 m".to_owned()),
                (sommet(1), "1,90 m".to_owned())
            ]
        );
        assert_eq!(textes(Some(Curseur::Pied)), textes(None));
        // Le curseur réglé passe d'abord, posé ou non.
        assert_eq!(
            textes(Some(sommet(1))),
            vec![
                (sommet(1), "1,90 m".to_owned()),
                (sommet(0), "3,90 m".to_owned())
            ]
        );
        assert_eq!(textes(Some(sommet(2)))[0], (sommet(2), "0,90 m".to_owned()));
        // Sans sommet posé : rien au repos, le décalage du pied pendant son réglage.
        let sans = Hauteurs {
            poses: 0,
            sommets: vec![2.0],
            ..h.clone()
        };
        assert!(etiquettes(&sans, None).is_empty());
        let pied = etiquettes(&sans, Some(Curseur::Pied));
        assert_eq!(pied[0].0, Curseur::Pied);
        assert!(pied[0].1.starts_with("pied +0,10"), "{pied:?}");
        assert_eq!(etiquettes(&sans, Some(sommet(0)))[0].1, "1,90 m");
        // Un indice périmé n'a pas d'étiquette.
        assert!(etiquettes(&sans, Some(sommet(7))).is_empty());
    }

    /// Signes des boutons de la mesure : présents dans les polices, sinon egui dessine un carré.
    #[test]
    fn les_signes_des_boutons_existent_dans_les_polices() {
        let contexte = Context::default();
        interface::theme::appliquer(&contexte);
        let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|f| {
                let police = FontId::proportional(14.0);
                for signe in "↕↔◀▶×±⚠".chars() {
                    assert!(f.has_glyph(&police, signe), "{signe}");
                }
            });
        });
        sortie.textures_delta.clear();
    }

    #[test]
    fn bornes_droite_du_pied_au_sommet_le_plus_haut() {
        let hauteurs = Hauteurs {
            pied: 0.0,
            sommets: vec![2.5],
            poses: 1,
        };
        assert_eq!(hauteurs.bornes_droite(), (0.0, 2.5));

        let pied_deplace = Hauteurs {
            pied: -0.4,
            sommets: vec![2.5],
            poses: 1,
        };
        assert_eq!(pied_deplace.bornes_droite(), (-0.4, 2.5));

        let deux_sommets = Hauteurs {
            pied: 0.0,
            sommets: vec![2.5, 4.1],
            poses: 1,
        };
        assert_eq!(deux_sommets.bornes_droite(), (0.0, 4.1));
    }

    #[test]
    fn points_entre_coupe_la_droite_aux_bornes() {
        let essai = Essai::nouveau();
        let trace = essai.trace();
        assert!(trace.points_entre(1.0, 1.0).is_empty());
        assert!(trace.points_entre(2.0, 1.0).is_empty());

        let points = trace.points_entre(0.3, 2.7);
        assert_eq!(points.first().copied().flatten(), trace.position_a(0.3));
        assert_eq!(points.last().copied().flatten(), trace.position_a(2.7));
        assert!(points.len() < trace.points.len());
    }
}
