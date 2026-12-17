// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessin et gestes de la mesure de hauteur sur la photo : verticale verte du pied, curseurs rouges du pied et du
//! sommet (glisser, molette), pointillés bleus des visées des autres photos, croix de la visée.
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
    Align2, Color32, Context, CursorIcon, Event, FontId, Id, MouseWheelUnit, Painter,
    PointerButton, Pos2, Rect, Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use interface::theme::{COULEUR_ACCENT, nombre, nombre_signe};

use crate::mesure_hauteur::{
    DROITE_BAS, DROITE_HAUT, DROITE_PAS, ECART_PIED_SOMMET, Mesure, Mesures, PIED_MAX, SOMMET_MAX,
    SOMMET_MIN, Verticale, direction_brute_a, est_inclinee, metres_par_pixel_hd,
};
use crate::photo::PhotoOuverte;
use crate::preparation::Preparations;

pub(crate) const VERT: Color32 = Color32::from_rgb(0x39, 0xff, 0x14);
pub(crate) const ROUGE: Color32 = Color32::from_rgb(0xff, 0x1f, 0x3d);
pub(crate) const EPAISSEUR_DROITE: f32 = 2.5;
/// Épaisseur de la droite survolée ou en cours de pivot.
const EPAISSEUR_DROITE_SURVOL: f32 = 4.0;
/// Degrés dont la droite s'incline par point de glissement horizontal : la même douceur où qu'on la saisisse, car on ne
/// l'incline que de quelques degrés (100 points pour 1°).
const DEGRES_PAR_POINT: f64 = 0.01;
const LONGUEUR_CURSEUR: f32 = 28.0;
const EPAISSEUR_CURSEUR: f32 = 3.0;
pub(crate) const EPAISSEUR_CURSEUR_SURVOL: f32 = 5.0;
pub(crate) const RAYON_POINT: f32 = 1.5;
/// Durée (s) pendant laquelle la loupe reste après le dernier cran de molette si le pointeur ne s'éloigne pas.
const DUREE_LOUPE_MOLETTE: f64 = 1.5;
/// Portée de la saisie d'un curseur : distance du pointeur à son trait (px).
const SAISIE_PX: f32 = 8.0;
/// Délai sans nouveau cran de molette avant d'enregistrer la hauteur (s).
const ATTENTE_MOLETTE: f64 = 0.3;
/// Défilement (points) d'un cran de molette entier ; en deçà (pavé tactile), des fractions de cran.
const POINTS_PAR_CRAN: f32 = 40.0;
/// Largeur de l'image HD (pixels) supposée quand la fiche ne la donne pas.
const LARGEUR_HD_DEFAUT: f64 = 8192.0;
/// Au-delà de ces coordonnées normalisées, un point de la droite est trop loin de l'écran pour être tracé.
const PORTEE_ECRAN: f64 = 8.0;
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

/// Curseur du pied (h = 0) ou du sommet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curseur {
    Pied,
    Sommet,
}

/// Verticale du pied d'une photo à l'écran, avec les hauteurs des deux curseurs.
pub struct Trace {
    photo: String,
    /// Positions à l'écran de la droite, de `DROITE_BAS` à `DROITE_HAUT` par pas de `DROITE_PAS` ; `None` hors de vue.
    points: Vec<Option<Pos2>>,
    /// Hauteur du sommet (m) et s'il est posé.
    sommet: (f64, bool),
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
            sommet: mesure.hauteur_du_sommet(calage),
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

    /// Hauteur (m) du point de la droite saisi en `point`, à portée de saisie de la droite visible. Les curseurs,
    /// prioritaires, se testent avant.
    pub fn corps_a(&self, point: Pos2) -> Option<f64> {
        let (distance, h) = self.plus_proche(point)?;
        (distance <= SAISIE_PX).then_some(h)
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

    /// Curseur dont le trait est à portée de saisie de `point` (le plus proche s'ils le sont tous deux).
    pub fn curseur_a(&self, point: Pos2, hauteurs: Hauteurs) -> Option<Curseur> {
        [
            (Curseur::Pied, hauteurs.pied),
            (Curseur::Sommet, hauteurs.sommet),
        ]
        .into_iter()
        .filter_map(|(curseur, h)| {
            let [a, b] = self.trait_du_curseur(h)?;
            let distance = projeter_sur_segment(point, a, b).1;
            (distance <= SAISIE_PX).then_some((distance, curseur))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, curseur)| curseur)
    }

    /// Positions à l'écran de la droite, de `DROITE_BAS` à `DROITE_HAUT` ; `None` hors de vue.
    pub fn points(&self) -> &[Option<Pos2>] {
        &self.points
    }

    /// Hauteurs des curseurs au repos : pied à 0, sommet posé ou en attente.
    pub fn hauteurs_au_repos(&self) -> Hauteurs {
        Hauteurs {
            pied: 0.0,
            sommet: self.sommet.0,
        }
    }

    pub fn sommet_pose(&self) -> bool {
        self.sommet.1
    }

    /// Bornes (m) de la hauteur d'un curseur ; le pied reste sous le sommet.
    pub fn bornes(curseur: Curseur, sommet: f64) -> (f64, f64) {
        match curseur {
            Curseur::Sommet => (SOMMET_MIN, SOMMET_MAX),
            Curseur::Pied => (-PIED_MAX, PIED_MAX.min(sommet - ECART_PIED_SOMMET)),
        }
    }
}

/// Hauteurs des deux curseurs (m), au repos ou en direct.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hauteurs {
    pub pied: f64,
    pub sommet: f64,
}

impl Hauteurs {
    pub(crate) fn de(&self, curseur: Curseur) -> f64 {
        match curseur {
            Curseur::Pied => self.pied,
            Curseur::Sommet => self.sommet,
        }
    }

    /// Les hauteurs avec le curseur `curseur` à `h`, borné.
    fn avec(mut self, curseur: Curseur, h: f64) -> Self {
        let (bas, haut) = Trace::bornes(curseur, self.sommet);
        let h = h.clamp(bas, haut.max(bas));
        match curseur {
            Curseur::Pied => self.pied = h,
            Curseur::Sommet => self.sommet = h,
        }
        self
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
fn projeter_sur_segment(p: Pos2, a: Pos2, b: Pos2) -> (f32, f32) {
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
    /// Hauteurs des deux curseurs, avec celle du curseur réglé en direct.
    hauteurs: Hauteurs,
    /// Hauteur du curseur au début du geste.
    depart: f64,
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

/// Engagement de la molette sur cette photo, tant que le pointeur reste à portée de sa place au dernier cran.
fn engagement_valide(
    contexte: &Context,
    photo: &str,
    pointeur: Option<Pos2>,
) -> Option<Engagement> {
    let engagement = contexte.data(|d| d.get_temp::<Option<Engagement>>(id_engagement()))??;
    let proche = pointeur?.distance(engagement.pointeur) <= SAISIE_PX;
    (proche && engagement.photo == photo).then_some(engagement)
}

/// Curseur qui garde la molette : même photo, pointeur resté à portée de sa place au dernier cran.
fn curseur_engage(contexte: &Context, photo: &str, pointeur: Option<Pos2>) -> Option<Curseur> {
    engagement_valide(contexte, photo, pointeur).map(|e| e.curseur)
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
    if let Some(r) = reglage_en_cours(contexte).filter(|r| r.photo == trace.photo) {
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
    let engagement = engagement_valide(contexte, &trace.photo, pointeur)?;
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
    reglage_en_cours(contexte)
        .filter(|r| r.photo == trace.photo)
        .map_or_else(|| trace.hauteurs_au_repos(), |r| r.hauteurs)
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
fn crans_de_l_image(ui: &Ui) -> f64 {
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
    let mut reglage = reglage_en_cours(contexte);
    let Some(trace) = trace else {
        garder_reglage(contexte, None);
        garder_pivot(contexte, None);
        return false;
    };
    // Un réglage commencé sur une autre photo est abandonné.
    if reglage.as_ref().is_some_and(|r| r.photo != trace.photo) {
        reglage = None;
    }
    let (pointeur, appui, maintenu, maintenant) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.time,
        )
    });
    let defilement = crans_de_l_image(ui);
    let repos = reglage
        .as_ref()
        .map_or_else(|| trace.hauteurs_au_repos(), |r| r.hauteurs);
    let survole = pointeur
        .filter(|_| sur_la_photo)
        .and_then(|p| trace.curseur_a(p, repos));
    let a_la_molette = survole
        .or_else(|| curseur_engage(contexte, &trace.photo, pointeur.filter(|_| sur_la_photo)));
    let mut occupe = false;
    if reglage.is_none()
        && appui
        && let Some(curseur) = survole
    {
        reglage = Some(nouveau_reglage(trace, curseur, None));
        // La loupe d'une molette récente ne revient pas après le glisser.
        contexte.data_mut(|d| d.insert_temp(id_engagement(), None::<Engagement>));
    }
    if reglage.as_ref().is_some_and(|r| r.molette.is_none()) {
        occupe = true;
        if maintenu {
            suivre_la_souris(&mut reglage, trace, pointeur);
        } else if let Some(fini) = reglage.take() {
            enregistrer(mesures, calage, &fini, contexte);
        }
    } else if let (Some(curseur), true) = (a_la_molette, defilement != 0.0) {
        occupe = true;
        let place = survole
            .and(pointeur)
            .or_else(|| engagement_valide(contexte, &trace.photo, pointeur).map(|e| e.pointeur));
        if let Some(pointeur) = place {
            let engagement = Engagement {
                photo: trace.photo.clone(),
                curseur,
                pointeur,
                instant: maintenant,
            };
            contexte.data_mut(|d| d.insert_temp(id_engagement(), Some(engagement)));
        }
        let mut r = reglage
            .take()
            .unwrap_or_else(|| nouveau_reglage(trace, curseur, Some(maintenant)));
        r.hauteurs = r.hauteurs.avec(
            r.curseur,
            r.hauteurs.de(r.curseur) + defilement * trace.metres_par_cran,
        );
        r.molette = Some(maintenant);
        reglage = Some(r);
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
        .and_then(|p| trace.corps_a(p));
    let mut pivot = pivot_en_cours(contexte).filter(|p| p.photo == trace.photo);
    if reglage.is_none() {
        occupe |= pivoter_la_droite(ui, trace, calage, mesures, &mut pivot, corps);
    }
    if survole.is_some() || reglage.is_some() {
        contexte.set_cursor_icon(CursorIcon::Grab);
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

fn nouveau_reglage(trace: &Trace, curseur: Curseur, molette: Option<f64>) -> Reglage {
    let hauteurs = trace.hauteurs_au_repos();
    Reglage {
        photo: trace.photo.clone(),
        curseur,
        depart: hauteurs.de(curseur),
        hauteurs,
        molette,
    }
}

fn suivre_la_souris(reglage: &mut Option<Reglage>, trace: &Trace, pointeur: Option<Pos2>) {
    let (Some(r), Some(p)) = (reglage.as_mut(), pointeur) else {
        return;
    };
    if let Some(h) = trace.hauteur_au_pointeur(p) {
        r.hauteurs = r.hauteurs.avec(r.curseur, h);
    }
}

/// Enregistre le geste achevé, s'il a déplacé le curseur.
fn enregistrer(mesures: &mut Mesures, calage: &Calage, fini: &Reglage, contexte: &Context) {
    let h = fini.hauteurs.de(fini.curseur);
    if (h - fini.depart).abs() < 1e-3 {
        return;
    }
    match fini.curseur {
        Curseur::Sommet => mesures.poser_sommet(calage, &fini.photo, h),
        Curseur::Pied => mesures.regler_pied(calage, &fini.photo, h),
    };
    contexte.request_repaint();
}

// -- Dessin ------------------------------------------------------------------------------------------------------

/// Droite verte et curseurs rouges de la mesure en cours sur cette photo.
///
/// `masque` : zone que la loupe occupe ; l'étiquette de valeur, que la loupe montre aussi, ne s'y dessine pas.
pub fn dessiner_droite(painter: &Painter, contexte: &Context, trace: &Trace, masque: Option<Rect>) {
    let hauteurs = hauteurs_affichees(contexte, trace);
    let pointeur = contexte.input(|i| i.pointer.latest_pos());
    let survol = pointeur.and_then(|p| trace.curseur_a(p, hauteurs));
    let reglage = reglage_en_cours(contexte).filter(|r| r.photo == trace.photo);
    let pivote = pivot_en_cours(contexte).is_some_and(|p| p.photo == trace.photo);
    let sur_le_corps = survol.is_none()
        && reglage.is_none()
        && pointeur.is_some_and(|p| trace.corps_a(p).is_some());
    let epaisseur = if pivote || sur_le_corps {
        EPAISSEUR_DROITE_SURVOL
    } else {
        EPAISSEUR_DROITE
    };
    trace_de_la_droite(painter, &trace.points, epaisseur);
    for curseur in [Curseur::Pied, Curseur::Sommet] {
        let attenue = curseur == Curseur::Sommet && !trace.sommet_pose() && reglage.is_none();
        let actif =
            survol == Some(curseur) || reglage.as_ref().is_some_and(|r| r.curseur == curseur);
        dessiner_curseur(painter, trace, hauteurs.de(curseur), actif, attenue);
    }
    let regle = reglage.map(|r| r.curseur);
    if let Some((curseur, texte)) = valeur_affichee(hauteurs, trace.sommet_pose(), regle) {
        etiquette(painter, trace, hauteurs.de(curseur), &texte, masque);
    }
}

fn trace_de_la_droite(painter: &Painter, points: &[Option<Pos2>], epaisseur: f32) {
    for morceau in morceaux_visibles(points.iter().copied()) {
        tracer_morceau(painter, morceau, epaisseur);
    }
}

/// Un morceau de la droite verte, avec son ombre.
pub(crate) fn tracer_morceau(painter: &Painter, morceau: Vec<Pos2>, epaisseur: f32) {
    painter.add(Shape::line(
        morceau.clone(),
        Stroke::new(epaisseur + 2.0, Color32::from_black_alpha(110)),
    ));
    painter.add(Shape::line(morceau, Stroke::new(epaisseur, VERT)));
}

/// Suites de points consécutifs visibles.
fn morceaux_visibles(points: impl Iterator<Item = Option<Pos2>>) -> Vec<Vec<Pos2>> {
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

fn dessiner_curseur(painter: &Painter, trace: &Trace, h: f64, actif: bool, attenue: bool) {
    let Some([a, b]) = trace.trait_du_curseur(h) else {
        return;
    };
    let couleur = if attenue {
        ROUGE.gamma_multiply(0.45)
    } else {
        ROUGE
    };
    let epaisseur = if actif {
        EPAISSEUR_CURSEUR_SURVOL
    } else {
        EPAISSEUR_CURSEUR
    };
    trait_de_curseur(painter, [a, b], epaisseur, couleur);
}

fn trait_de_curseur(painter: &Painter, [a, b]: [Pos2; 2], epaisseur: f32, couleur: Color32) {
    painter.line_segment(
        [a, b],
        Stroke::new(epaisseur + 2.0, Color32::from_black_alpha(110)),
    );
    painter.line_segment([a, b], Stroke::new(epaisseur, couleur));
    painter.circle_filled(a + (b - a) * 0.5, RAYON_POINT, Color32::WHITE);
}

/// Texte à afficher et curseur qui le porte : la hauteur du pied au sommet dès que le sommet est posé ou réglé, sinon le
/// décalage du pied pendant son réglage.
pub(crate) fn valeur_affichee(
    hauteurs: Hauteurs,
    sommet_pose: bool,
    regle: Option<Curseur>,
) -> Option<(Curseur, String)> {
    if sommet_pose || regle == Some(Curseur::Sommet) {
        let hauteur = hauteurs.sommet - hauteurs.pied;
        return Some((Curseur::Sommet, format!("{} m", nombre(hauteur, 2))));
    }
    (regle == Some(Curseur::Pied)).then(|| {
        (
            Curseur::Pied,
            format!("pied {} m", nombre_signe(hauteurs.pied, 2)),
        )
    })
}

/// Texte à côté du trait du curseur à la hauteur `h`.
fn etiquette(painter: &Painter, trace: &Trace, h: f64, texte: &str, masque: Option<Rect>) {
    let Some([_, bout]) = trace.trait_du_curseur(h) else {
        return;
    };
    let police = FontId::proportional(14.0);
    let place = bout + vec2(10.0, 0.0);
    let taille = painter
        .layout_no_wrap(texte.to_owned(), police.clone(), Color32::WHITE)
        .size();
    let zone = Rect::from_min_size(place - vec2(0.0, taille.y / 2.0), taille);
    if masque.is_some_and(|m| m.intersects(zone)) {
        return;
    }
    painter.text(
        place + vec2(1.0, 1.0),
        Align2::LEFT_CENTER,
        texte,
        police.clone(),
        Color32::BLACK,
    );
    painter.text(place, Align2::LEFT_CENTER, texte, police, Color32::WHITE);
}

/// Mesure faite ou à l'arrêt : droite du pied au sommet et curseurs fixes à ses bouts.
pub fn dessiner_fixe(
    painter: &Painter,
    cadre: &Cadre,
    calage: &Calage,
    verticale: &Verticale,
    hauteur: f64,
) {
    let direction = |h: f64| cadre.vers_ecran(direction_brute_a(calage, verticale, h));
    let pas = (hauteur / DROITE_PAS).ceil().max(1.0) as usize;
    let points: Vec<Option<Pos2>> = (0..=pas)
        .map(|i| direction((i as f64 * DROITE_PAS).min(hauteur)))
        .collect();
    trace_de_la_droite(painter, &points, EPAISSEUR_DROITE);
    for (h, vers) in [(0.0, DROITE_PAS), (hauteur, hauteur - DROITE_PAS)] {
        if let (Some(c), Some(v)) = (direction(h), direction(vers)) {
            let sens = v - c;
            if sens.length() > 1e-6 {
                let normale = vec2(-sens.y, sens.x).normalized() * LONGUEUR_CURSEUR / 2.0;
                let bouts = [c - normale, c + normale];
                trait_de_curseur(painter, bouts, EPAISSEUR_CURSEUR, ROUGE);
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
    use eframe::egui::{Modifiers, MouseWheelSource, PointerButton, RawInput, TouchPhase, pos2};

    use coeur::repere::{PointLocal, vers_geographique, vers_local};
    use geo::geodesie::LonLat;
    use services::panoramax::Photo;

    use super::*;
    use crate::mesure_hauteur::Mesures;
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

    fn sujet(curseur: Curseur, molette: bool) -> SujetLoupe {
        SujetLoupe::Curseur { curseur, molette }
    }

    /// Mesures où la photo « a » porte une visée et une verticale (sans passer par la triangulation).
    fn trace_d_essai(sommet: Option<f64>) -> (Trace, Mesures) {
        let cadre = cadre();
        let calage = Calage::default();
        let v = verticale();
        let trace = Trace {
            photo: "a".to_owned(),
            points: points_de_la_droite(&cadre, &calage, &v),
            sommet: (sommet.unwrap_or(2.0), sommet.is_some()),
            metres_par_cran: metres_par_pixel_hd(&calage, &v, 5760.0),
            axe: v.axe,
        };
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
        let repos = trace.hauteurs_au_repos();
        let [a, _] = trace.trait_du_curseur(3.0).unwrap();
        let centre = trace.position_a(3.0).unwrap();
        let hors_du_trait = a + (a - centre).normalized() * 7.0;
        assert_eq!(trace.curseur_a(hors_du_trait, repos), Some(Curseur::Sommet));
        // Perpendiculairement au trait, à 7 px : saisi ; à 9 px : non.
        let sens = trace.position_a(3.1).unwrap() - centre;
        let dessus = centre + sens.normalized() * 7.0;
        let loin = centre + sens.normalized() * 9.0;
        assert_eq!(trace.curseur_a(dessus, repos), Some(Curseur::Sommet));
        assert_eq!(trace.curseur_a(loin, repos), None);
        // Le pied (h = 0) est saisi à son tour.
        assert_eq!(
            trace.curseur_a(trace.position_a(0.0).unwrap(), repos),
            Some(Curseur::Pied)
        );
    }

    #[test]
    fn les_bornes_du_pied_et_du_sommet() {
        assert_eq!(Trace::bornes(Curseur::Sommet, 3.0), (0.05, 12.0));
        assert_eq!(Trace::bornes(Curseur::Pied, 3.0), (-2.0, 2.0));
        let (_, haut) = Trace::bornes(Curseur::Pied, 1.0);
        assert!((haut - 0.95).abs() < 1e-12);
        let h = Hauteurs {
            pied: 0.0,
            sommet: 1.0,
        };
        assert!((h.avec(Curseur::Pied, 5.0).pied - 0.95).abs() < 1e-12);
        assert_eq!(h.avec(Curseur::Pied, -5.0).pied, -2.0);
        assert_eq!(h.avec(Curseur::Sommet, 99.0).sommet, 12.0);
        assert_eq!(h.avec(Curseur::Sommet, 0.0).sommet, 0.05);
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
        assert_eq!(direct.curseur, Curseur::Sommet);
        assert!((direct.hauteurs.sommet - 5.0).abs() < 0.02, "{direct:?}");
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
        assert!(apres_un.hauteurs.sommet > 3.0, "{apres_un:?}");
        let (e, t) = cran(0.1);
        une_image(&contexte, &trace, &mut mesures, e, t);
        let apres_deux = reglage_en_cours(&contexte).unwrap();
        assert!(apres_deux.hauteurs.sommet > apres_un.hauteurs.sommet);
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
        let gagne = reglage.hauteurs.sommet - 3.0;
        assert!((gagne - 60.0 * trace.metres_par_cran).abs() < 1e-9);
        assert_eq!(
            trace.curseur_a(sur, reglage.hauteurs),
            None,
            "hors de portée"
        );
        // Série enregistrée, pointeur immobile : toujours engagé ; éloigné : la molette revient à la visionneuse.
        une_image(&contexte, &trace, &mut mesures, Vec::new(), 7.0);
        assert_eq!(
            curseur_engage(&contexte, "a", Some(sur)),
            Some(Curseur::Sommet)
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
            Some(sujet(Curseur::Sommet, false))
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
            Some(sujet(Curseur::Sommet, false))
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
            Some(sujet(Curseur::Sommet, true))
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
            Some(sujet(Curseur::Sommet, true))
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
            // Sous le pied, la partie saisie suit la main : le haut part de l'autre côté.
            (-1.0, 100.0, -1.0),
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
        assert_eq!(essai.mesures.courante().unwrap().saisie.visees.len(), 1);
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
            .poser_sommet(essai.preparations.calage(), "a", 3.0);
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
        let haut = trace.position_a(SAISI).unwrap();
        assert!(trace.corps_a(haut).is_some_and(|h| (h - SAISI).abs() < 0.1));
        assert!(trace.corps_a(haut + vec2(7.0, 0.0)).is_some());
        assert!(trace.corps_a(haut + vec2(12.0, 0.0)).is_none());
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
    fn la_valeur_affichee_est_la_hauteur_du_pied_au_sommet() {
        let h = Hauteurs {
            pied: 0.1,
            sommet: 4.0,
        };
        let texte = |pose, regle| valeur_affichee(h, pose, regle).map(|(_, t)| t);
        assert_eq!(texte(true, None).as_deref(), Some("3,90 m"));
        assert_eq!(texte(true, Some(Curseur::Pied)).as_deref(), Some("3,90 m"));
        let pied_seul = texte(false, Some(Curseur::Pied)).unwrap();
        assert!(pied_seul.starts_with("pied +0,10"), "{pied_seul}");
        assert_eq!(texte(false, None), None);
    }

    /// Signes des boutons de la mesure : présents dans les polices, sinon egui dessine un carré.
    #[test]
    fn les_signes_des_boutons_existent_dans_les_polices() {
        let contexte = Context::default();
        interface::theme::appliquer(&contexte);
        let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|f| {
                let police = FontId::proportional(14.0);
                for signe in "↕◀▶×±⚠".chars() {
                    assert!(f.has_glyph(&police, signe), "{signe}");
                }
            });
        });
        sortie.textures_delta.clear();
    }
}
