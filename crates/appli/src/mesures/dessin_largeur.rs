// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessin et gestes de la mesure de largeur sur la photo : droite posée au sol (verte si la photo est calée, rouge
//! sinon), poignées rouges des deux bords, étiquette de la valeur, largeurs déjà faites en discret, loupe d'une poignée.
//!
//! Ici, de la géométrie d'écran seulement : directions, décalages et valeurs viennent de `mesure_largeur`. Chaque image
//! d'un glisser applique le geste à la mesure (un seul geste d'annulation) ; la droite, la valeur et la loupe suivent par
//! le recalcul de l'image suivante.
//!
//! Gestes (la visionneuse ne tourne, ne zoome ni ne vise pendant eux) :
//! - glisser une poignée : règle le bord ; molette sur une poignée, tenue ou non : un pixel de l'image HD par cran ;
//! - glisser la droite : la fait avancer ou reculer ; Maj + glisser, ou glisser avec le bouton droit : la tourne
//!   (0,1° par point, dix fois moins avec Alt) ; double clic : la remet perpendiculaire à la route.

use coeur::hauteur::Direction;
use coeur::largeur::{DEMI_LONGUEUR, ROTATION_MAX};
use eframe::egui::{
    Align2, Color32, Context, CursorIcon, Id, Painter, PointerButton, Pos2, Rect, Stroke, Ui, vec2,
};

use crate::mesures::dessin_hauteur::{
    ATTENTE_MOLETTE, Cadre, DUREE_LOUPE_MOLETTE, EPAISSEUR_CURSEUR, EPAISSEUR_CURSEUR_SURVOL,
    EPAISSEUR_DROITE, EPAISSEUR_DROITE_SURVOL, POLICE_ETIQUETTE, RAYON_POINT, ROUGE, SAISIE_PX,
    VERT, crans_de_l_image, morceaux_visibles, projeter_sur_segment, tracer_morceau_en,
};
use crate::mesures::etiquettes::{Etiquettes, LE_LONG_DU_TRAIT};
use crate::mesures::loupe::{LONGUEUR_TRAIT, Loupe, Place, Traits, Visee};
use crate::mesures::mesure_hauteur::Mesures;
use crate::mesures::mesure_largeur::{Apercu, Bord, Fixe, PAS_DE_LA_DROITE, Prise};
use crate::photo::PhotoOuverte;
use interface::theme::nombre;

/// Degrés dont la droite tourne par point de glissement horizontal (choix de Visura : 10 points pour 1°).
const DEGRES_PAR_POINT: f64 = 0.1;
/// Fraction du pas de rotation avec Alt.
const FINESSE_ALT: f64 = 0.1;
/// Distance (points) à la poignée au-delà de laquelle une molette récente ne l'atteint plus.
const PORTEE_MOLETTE: f32 = 40.0;
/// Écart (points) entre l'étiquette et la droite.
const ECART_ETIQUETTE: f32 = 14.0;
/// Longueur (points) du trait rouge de la poignée, uniquement au-dessus du sol.
const LONGUEUR_POIGNEE: f32 = 18.0;
const EPAISSEUR_FIXE: f32 = 1.5;
/// Atténuation d'une largeur déjà faite.
const ATTENUATION_FIXE: f32 = 0.6;

/// Droite en cours à l'écran, avec ce qu'il faut pour la saisir.
pub struct TraceLargeur {
    apercu: Apercu,
    points: Vec<Option<Pos2>>,
}

impl TraceLargeur {
    /// Trace de l'aperçu dans le cadre de la photo (ou de la loupe).
    pub fn nouvelle(cadre: &Cadre, apercu: &Apercu) -> Self {
        Self {
            points: apercu.droite.iter().map(|d| cadre.vers_ecran(*d)).collect(),
            apercu: apercu.clone(),
        }
    }

    /// Même droite vue dans un autre cadre.
    fn dans(&self, cadre: &Cadre) -> Self {
        Self::nouvelle(cadre, &self.apercu)
    }

    /// Photo pour laquelle la trace est faite.
    pub fn photo(&self) -> &str {
        &self.apercu.photo
    }

    /// Position à l'écran du point de la droite à `decalage` m, interpolée entre deux points.
    fn position_a(&self, decalage: f64) -> Option<Pos2> {
        let f = ((decalage + DEMI_LONGUEUR) / PAS_DE_LA_DROITE)
            .clamp(0.0, (self.points.len() - 1) as f64);
        let i = (f.floor() as usize).min(self.points.len() - 2);
        let t = (f - i as f64) as f32;
        let (a, b) = (self.points[i]?, self.points[i + 1]?);
        Some(a + (b - a) * t)
    }

    /// Positions à l'écran de la droite entre les deux bords (bornes exactes incluses).
    fn points_entre_bords(&self) -> Vec<Option<Pos2>> {
        let [gauche, droit] = self.apercu.decalages;
        let gauche = gauche.clamp(-DEMI_LONGUEUR, DEMI_LONGUEUR);
        let droit = droit.clamp(-DEMI_LONGUEUR, DEMI_LONGUEUR);
        if droit <= gauche {
            return Vec::new();
        }
        let mut points = Vec::with_capacity(self.points.len());
        points.push(self.position_a(gauche));
        for (i, &point) in self.points.iter().enumerate() {
            let d = -DEMI_LONGUEUR + i as f64 * PAS_DE_LA_DROITE;
            if d > gauche + 1e-9 && d < droit - 1e-9 {
                points.push(point);
            }
        }
        points.push(self.position_a(droit));
        points
    }

    /// Distance (points) de `point` au segment visible entre les deux bords.
    fn distance_a(&self, point: Pos2) -> Option<f32> {
        self.points_entre_bords()
            .windows(2)
            .filter_map(|paire| Some(projeter_sur_segment(point, paire[0]?, paire[1]?).1))
            .min_by(f32::total_cmp)
    }

    /// La droite est à portée de saisie de `point`.
    fn corps_a(&self, point: Pos2) -> bool {
        self.distance_a(point).is_some_and(|d| d <= SAISIE_PX)
    }

    /// Segment `[sol, haut]` de la poignée du bord, perpendiculaire à la droite, uniquement vers le haut à partir du sol.
    fn trait_de_la_poignee(&self, bord: Bord, longueur: f32) -> Option<[Pos2; 2]> {
        let decalage = self.apercu.decalages[rang(bord)];
        let centre = self.position_a(decalage)?;
        let voisin = self
            .position_a(decalage + PAS_DE_LA_DROITE)
            .or_else(|| self.position_a(decalage - PAS_DE_LA_DROITE))?;
        let sens = voisin - centre;
        if sens.length() < 1e-6 {
            return None;
        }
        let mut normale = vec2(-sens.y, sens.x).normalized();
        if normale.y > 0.0 {
            normale = -normale;
        }
        Some([centre, centre + normale * longueur])
    }

    /// Poignée à portée de saisie de `point` (la plus proche s'il y en a deux).
    fn bord_a(&self, point: Pos2) -> Option<Bord> {
        Bord::TOUS
            .into_iter()
            .filter_map(|bord| {
                let [a, b] = self.trait_de_la_poignee(bord, LONGUEUR_POIGNEE)?;
                let distance = projeter_sur_segment(point, a, b).1;
                (distance <= SAISIE_PX).then_some((distance, bord))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, bord)| bord)
    }

    /// Déplacement (m) du bord pour ces crans de molette : un pixel HD par cran, vers la droite de l'écran en roulant vers
    /// le haut.
    fn metres_des_crans(&self, bord: Bord, crans: f64) -> f64 {
        crans * self.apercu.metres_par_cran[rang(bord)] * self.sens_a_l_ecran(bord)
    }

    /// Sens d'un décalage croissant à l'écran : +1 vers la droite de l'écran, -1 vers la gauche.
    fn sens_a_l_ecran(&self, bord: Bord) -> f64 {
        let decalage = self.apercu.decalages[rang(bord)];
        match (
            self.position_a(decalage - 0.5),
            self.position_a(decalage + 0.5),
        ) {
            (Some(avant), Some(apres)) if apres.x < avant.x => -1.0,
            _ => 1.0,
        }
    }
}

fn rang(bord: Bord) -> usize {
    match bord {
        Bord::Gauche => 0,
        Bord::Droit => 1,
    }
}

// -- Gestes ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Action {
    /// Bord tenu, et son écart (m) au pointeur : celui de la prise, puis ce que la molette y ajoute.
    Bord {
        bord: Bord,
        ecart: f64,
    },
    Profondeur {
        prise: Prise,
        saisie: Direction,
    },
    /// Rotation voulue (degrés par rapport à la perpendiculaire à la route) et abscisse au dernier point.
    Rotation {
        voulue: f64,
        dernier_x: f32,
    },
}

/// Geste en cours, gardé entre deux images.
#[derive(Clone)]
struct Geste {
    photo: String,
    action: Action,
    bouton: PointerButton,
    /// Le geste a déjà changé la mesure : les images suivantes continuent le même geste d'annulation.
    commence: bool,
}

/// Dernier cran de molette reçu.
#[derive(Clone)]
struct Molette {
    photo: String,
    bord: Bord,
    instant: f64,
}

fn id_geste() -> Id {
    Id::unique("geste_largeur")
}

fn id_molette() -> Id {
    Id::unique("molette_largeur")
}

fn geste_en_cours(contexte: &Context, photo: &str) -> Option<Geste> {
    contexte
        .data(|d| d.get_temp::<Option<Geste>>(id_geste()))?
        .filter(|g| g.photo == photo)
}

fn garder_geste(contexte: &Context, geste: Option<Geste>) {
    contexte.data_mut(|d| d.insert_temp(id_geste(), geste));
}

/// Molette reçue il y a moins de `duree` s sur cette photo, tant que le pointeur reste près de la poignée.
fn molette_recente(contexte: &Context, trace: &TraceLargeur, duree: f64) -> Option<Molette> {
    let (pointeur, maintenant) = contexte.input(|i| (i.pointer.latest_pos(), i.time));
    let molette = contexte.data(|d| d.get_temp::<Option<Molette>>(id_molette()))??;
    let pres = pointeur.is_some_and(|p| {
        trace
            .position_a(trace.apercu.decalages[rang(molette.bord)])
            .is_some_and(|poignee| (poignee - p).length() <= PORTEE_MOLETTE)
    });
    (molette.photo == trace.photo() && pres && maintenant - molette.instant < duree)
        .then_some(molette)
}

/// Ce que le pointeur fait pendant cette image.
struct Entree {
    pointeur: Option<Pos2>,
    primaire_appui: bool,
    secondaire_appui: bool,
    primaire: bool,
    secondaire: bool,
    glisse: bool,
    double_clic: bool,
    maj: bool,
    alt: bool,
}

fn lire_l_entree(ui: &Ui) -> Entree {
    ui.input(|i| Entree {
        pointeur: i.pointer.latest_pos(),
        primaire_appui: i.pointer.primary_pressed(),
        secondaire_appui: i.pointer.secondary_pressed(),
        primaire: i.pointer.primary_down(),
        secondaire: i.pointer.secondary_down(),
        glisse: i.pointer.is_decidedly_dragging(),
        double_clic: i.pointer.button_double_clicked(PointerButton::Primary),
        maj: i.modifiers.shift,
        alt: i.modifiers.alt,
    })
}

/// Geste qui commence à cet appui : une poignée prime sur la droite.
fn commencer(
    trace: &TraceLargeur,
    cadre: &Cadre,
    mesures: &Mesures,
    entree: &Entree,
) -> Option<Geste> {
    let point = entree.pointeur?;
    let photo = trace.photo().to_owned();
    let (bouton, action) = if entree.primaire_appui {
        if let Some(bord) = trace.bord_a(point) {
            let ecart = mesures.ecart_au_pointeur(bord, cadre.depuis_ecran(point))?;
            (PointerButton::Primary, Action::Bord { bord, ecart })
        } else if !trace.corps_a(point) {
            return None;
        } else if entree.maj {
            (PointerButton::Primary, rotation_depuis(mesures, point)?)
        } else {
            let saisie = cadre.depuis_ecran(point);
            let prise = mesures.saisir_la_droite(saisie)?;
            (PointerButton::Primary, Action::Profondeur { prise, saisie })
        }
    } else if entree.secondaire_appui && trace.corps_a(point) {
        (PointerButton::Secondary, rotation_depuis(mesures, point)?)
    } else {
        return None;
    };
    Some(Geste {
        photo,
        action,
        bouton,
        commence: false,
    })
}

fn rotation_depuis(mesures: &Mesures, point: Pos2) -> Option<Action> {
    Some(Action::Rotation {
        voulue: mesures.rotation_de_la_droite()?,
        dernier_x: point.x,
    })
}

/// Un point de plus du geste ; vrai si la mesure a changé.
fn avancer(geste: &mut Geste, cadre: &Cadre, mesures: &mut Mesures, entree: &Entree) -> bool {
    let Some(point) = entree.pointeur else {
        return false;
    };
    let premier = !geste.commence;
    let change = match &mut geste.action {
        Action::Bord { bord, ecart } => {
            mesures.regler_bord(*bord, (cadre.depuis_ecran(point), *ecart), premier)
        }
        Action::Profondeur { prise, saisie } => {
            mesures.glisser_la_droite(*prise, (*saisie, cadre.depuis_ecran(point)), premier)
        }
        Action::Rotation { voulue, dernier_x } => {
            let pas = DEGRES_PAR_POINT * if entree.alt { FINESSE_ALT } else { 1.0 };
            // Vers la droite de l'écran, la droite tourne dans le sens des aiguilles d'une montre.
            *voulue = (*voulue - f64::from(point.x - *dernier_x) * pas)
                .clamp(-ROTATION_MAX, ROTATION_MAX);
            *dernier_x = point.x;
            mesures.tourner_la_droite(*voulue, premier)
        }
    };
    geste.commence |= change;
    change
}

/// Lit le pointeur : règle les poignées, glisse et tourne la droite, applique la molette. Vrai si le pointeur sert à
/// la mesure pendant cette image (la visionneuse ne tourne, ne zoome ni ne vise alors). À appeler avant les gestes de la
/// visionneuse. `sur_la_photo` : le pointeur est sur la photo, sans rien par-dessus.
pub fn saisir(
    ui: &Ui,
    trace: Option<&TraceLargeur>,
    cadre: Option<&Cadre>,
    sur_la_photo: bool,
    mesures: &mut Mesures,
) -> bool {
    let contexte = ui.ctx();
    let (Some(trace), Some(cadre)) = (trace, cadre) else {
        garder_geste(contexte, None);
        return false;
    };
    let entree = lire_l_entree(ui);
    let mut geste = geste_en_cours(contexte, trace.photo());
    if geste.is_none() && sur_la_photo {
        geste = commencer(trace, cadre, mesures, &entree);
    }
    let mut occupe = geste.is_some();
    if let Some(g) = geste.as_mut() {
        let maintenu = match g.bouton {
            PointerButton::Primary => entree.primaire,
            _ => entree.secondaire,
        };
        if maintenu {
            if entree.glisse && avancer(g, cadre, mesures, &entree) {
                contexte.request_repaint();
            }
            affiner_a_la_molette(ui, g, trace, cadre, mesures);
        } else {
            let sans_glisser = !g.commence && !matches!(g.action, Action::Bord { .. });
            if entree.double_clic && sans_glisser && mesures.remettre_perpendiculaire() {
                contexte.request_repaint();
            }
            geste = None;
        }
    }
    if geste.is_none() {
        occupe |= appliquer_la_molette(
            ui,
            trace,
            mesures,
            sur_la_photo.then_some(entree.pointeur).flatten(),
        );
    }
    icone_du_pointeur(
        contexte,
        trace,
        geste.as_ref(),
        entree.pointeur.filter(|_| sur_la_photo),
    );
    garder_geste(contexte, geste);
    occupe
}

/// Molette sur une poignée, ou près d'une poignée réglée à la molette depuis moins de `DUREE_LOUPE_MOLETTE`. Vrai si
/// des crans ont été reçus, ou si leur défilement continue ([`defilement_en_cours`]).
fn appliquer_la_molette(
    ui: &Ui,
    trace: &TraceLargeur,
    mesures: &mut Mesures,
    pointeur: Option<Pos2>,
) -> bool {
    let contexte = ui.ctx();
    let crans = crans_de_l_image(ui);
    let recente = molette_recente(contexte, trace, DUREE_LOUPE_MOLETTE);
    if crans == 0.0 {
        if let Some(r) = &recente {
            let reste = DUREE_LOUPE_MOLETTE - (contexte.input(|i| i.time) - r.instant);
            contexte.request_repaint_after(std::time::Duration::from_secs_f64(reste.max(0.0)));
        }
        return defilement_en_cours(contexte, trace);
    }
    let bord = pointeur
        .and_then(|p| trace.bord_a(p))
        .or(recente.as_ref().map(|r| r.bord));
    let Some(bord) = bord else {
        return false;
    };
    let maintenant = contexte.input(|i| i.time);
    let nouveau = recente
        .filter(|r| r.bord == bord && maintenant - r.instant < ATTENTE_MOLETTE)
        .is_none();
    mesures.decaler_bord(bord, trace.metres_des_crans(bord, crans), nouveau);
    noter_la_molette(contexte, trace, bord);
    true
}

/// Crans de molette reçus pendant qu'on tient une poignée : elle s'écarte d'autant du pointeur, et garde cet écart si le
/// glisser continue. Même geste d'annulation que le glisser.
fn affiner_a_la_molette(
    ui: &Ui,
    geste: &mut Geste,
    trace: &TraceLargeur,
    cadre: &Cadre,
    mesures: &mut Mesures,
) {
    let crans = crans_de_l_image(ui);
    let (Action::Bord { bord, ecart }, true) = (&mut geste.action, crans != 0.0) else {
        return;
    };
    let metres = trace.metres_des_crans(*bord, crans);
    geste.commence |= mesures.decaler_bord(*bord, metres, !geste.commence);
    let pointeur = ui.input(|i| i.pointer.latest_pos());
    if let Some(nouveau) =
        pointeur.and_then(|p| mesures.ecart_au_pointeur(*bord, cadre.depuis_ecran(p)))
    {
        *ecart = nouveau;
    }
    noter_la_molette(ui.ctx(), trace, *bord);
}

fn noter_la_molette(contexte: &Context, trace: &TraceLargeur, bord: Bord) {
    let molette = Molette {
        photo: trace.photo().to_owned(),
        bord,
        instant: contexte.input(|i| i.time),
    };
    contexte.data_mut(|d| d.insert_temp(id_molette(), Some(molette)));
    contexte.request_repaint();
}

/// Une poignée vient de recevoir la molette : egui étale le défilement sur les images qui suivent le cran, et cette suite
/// ne doit pas zoomer la photo.
fn defilement_en_cours(contexte: &Context, trace: &TraceLargeur) -> bool {
    let maintenant = contexte.input(|i| i.time);
    contexte
        .data(|d| d.get_temp::<Option<Molette>>(id_molette()))
        .flatten()
        .is_some_and(|m| m.photo == trace.photo() && maintenant - m.instant < ATTENTE_MOLETTE)
}

fn icone_du_pointeur(
    contexte: &Context,
    trace: &TraceLargeur,
    geste: Option<&Geste>,
    pointeur: Option<Pos2>,
) {
    let survole = pointeur.map(|p| (trace.bord_a(p), trace.corps_a(p)));
    match (geste.map(|g| g.action), survole) {
        (Some(Action::Bord { .. }), _) | (None, Some((Some(_), _))) => {
            contexte.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        (Some(_), _) | (None, Some((None, true))) => {
            contexte.set_cursor_icon(CursorIcon::ResizeVertical);
        }
        _ => {}
    }
}

// -- Dessin ------------------------------------------------------------------------------------------------------

/// Droite, poignées rouges et valeur de la mesure en cours.
///
/// L'étiquette de valeur s'ajoute à `posees`.
pub fn dessiner(
    painter: &Painter,
    contexte: &Context,
    trace: &TraceLargeur,
    posees: &mut Etiquettes,
) {
    let pointeur = contexte.input(|i| i.pointer.latest_pos());
    let geste = geste_en_cours(contexte, trace.photo());
    let bord_actif = match geste.as_ref().map(|g| g.action) {
        Some(Action::Bord { bord, .. }) => Some(bord),
        Some(_) => None,
        None => pointeur.and_then(|p| trace.bord_a(p)),
    };
    let sur_la_droite = match &geste {
        Some(g) => !matches!(g.action, Action::Bord { .. }),
        None => bord_actif.is_none() && pointeur.is_some_and(|p| trace.corps_a(p)),
    };
    let (couleur, epaisseur) = (
        if trace.apercu.calee { VERT } else { ROUGE },
        if sur_la_droite {
            EPAISSEUR_DROITE_SURVOL
        } else {
            EPAISSEUR_DROITE
        },
    );
    for morceau in morceaux_visibles(trace.points_entre_bords().into_iter()) {
        tracer_morceau_en(painter, morceau, epaisseur, couleur);
    }
    for bord in Bord::TOUS {
        if let Some(bouts) = trace.trait_de_la_poignee(bord, LONGUEUR_POIGNEE) {
            let epaisseur = if bord_actif == Some(bord) {
                EPAISSEUR_CURSEUR_SURVOL
            } else {
                EPAISSEUR_CURSEUR
            };
            dessiner_poignee(painter, bouts, epaisseur, ROUGE);
        }
    }
    if let Some(valeur) = trace.apercu.valeur {
        let [gauche, droite] = trace.apercu.decalages;
        let texte = format!("{} m", nombre(valeur, 2));
        etiquette_au_dessus(painter, &texte, posees, |part| {
            trace.position_a(gauche + f64::from(part) * (droite - gauche))
        });
    }
}

/// Valeur au-dessus d'une largeur, en son milieu si la place est libre. `position` : point à l'écran à une fraction de la
/// largeur, de 0 à 1.
fn etiquette_au_dessus(
    painter: &Painter,
    texte: &str,
    posees: &mut Etiquettes,
    position: impl Fn(f32) -> Option<Pos2>,
) {
    let Some(milieu) = position(LE_LONG_DU_TRAIT[0]) else {
        return;
    };
    posees.ecrire(painter, texte, POLICE_ETIQUETTE, milieu, |taille| {
        let points = LE_LONG_DU_TRAIT.into_iter().filter_map(position);
        points
            .map(|p| Align2::CENTER_BOTTOM.anchor_size(p - vec2(0.0, ECART_ETIQUETTE), taille))
            .collect()
    });
}

/// Largeurs déjà faites, vues de cette photo : trait atténué entre les deux bords. Leurs valeurs s'écrivent ensuite
/// ([`etiqueter_les_fixes`]) : la mesure en cours choisit sa place avant elles.
pub fn dessiner_fixes(painter: &Painter, cadre: &Cadre, fixes: &[Fixe]) {
    for fixe in fixes {
        let couleur = if fixe.calee { VERT } else { ROUGE }.gamma_multiply(ATTENUATION_FIXE);
        let points = fixe.directions.iter().map(|d| cadre.vers_ecran(*d));
        for morceau in morceaux_visibles(points) {
            tracer_morceau_en(painter, morceau, EPAISSEUR_FIXE, couleur);
        }
    }
}

/// Valeurs des largeurs déjà faites.
pub fn etiqueter_les_fixes(
    painter: &Painter,
    cadre: &Cadre,
    fixes: &[Fixe],
    posees: &mut Etiquettes,
) {
    for fixe in fixes {
        etiquette_au_dessus(painter, &fixe.etiquette, posees, |part| {
            let rang = part * fixe.directions.len() as f32;
            let direction = fixe.directions.get(rang as usize)?;
            cadre.vers_ecran(*direction)
        });
    }
}

// -- Loupe -------------------------------------------------------------------------------------------------------

/// Loupe de la poignée qu'on règle (glisser, ou molette récente).
pub struct LoupeLargeur {
    loupe: Loupe,
    bord: Bord,
}

impl LoupeLargeur {
    /// Loupe de la poignée en cours de réglage, si la zone est assez grande et que la poignée est à l'écran.
    pub fn nouvelle(
        contexte: &Context,
        cadre: &Cadre,
        trace: Option<&TraceLargeur>,
        largeur_hd: f64,
    ) -> Option<Self> {
        let regle = trace.and_then(|trace| {
            let (bord, molette) = bord_a_la_loupe(contexte, trace)?;
            let ecran = trace.position_a(trace.apercu.decalages[rang(bord)])?;
            let visee = Visee {
                ecran,
                place: Place::AuDessus,
                molette,
            };
            Some((bord, visee))
        });
        let bord = regle.as_ref().map(|(bord, _)| *bord);
        let loupe = Loupe::nouvelle(contexte, cadre, regle.map(|(_, visee)| visee), largeur_hd)?;
        Some(Self { loupe, bord: bord? })
    }

    /// Applique à la photo agrandie la luminosité et le contraste de la visionneuse.
    pub fn avec_reglage(self, reglage: [f32; 2]) -> Self {
        Self {
            loupe: self.loupe.avec_reglage(reglage),
            ..self
        }
    }

    /// Zone occupée, légende comprise.
    pub fn zone(&self) -> Rect {
        self.loupe.zone()
    }

    /// Dessine la loupe : la droite, le trait de la poignée et la valeur.
    pub fn dessiner(&self, ui: &Ui, photo: &PhotoOuverte, cadre: &Cadre, trace: &TraceLargeur) {
        let dans_la_loupe = trace.dans(&self.loupe.cadre(cadre));
        let traits = Traits {
            droite: dans_la_loupe.points_entre_bords(),
            curseur: None,
            demi_curseur: dans_la_loupe.trait_de_la_poignee(self.bord, LONGUEUR_TRAIT / 2.0),
            point: false,
            reticule: false,
            legende: trace
                .apercu
                .valeur
                .map(|valeur| format!("{} m", nombre(valeur, 2))),
        };
        self.loupe.dessiner(ui, photo, cadre, &traits);
    }
}

/// Poignée sans partie inférieure : trait vers le haut et point blanc au niveau du sol.
fn dessiner_poignee(painter: &Painter, [sol, haut]: [Pos2; 2], epaisseur: f32, couleur: Color32) {
    painter.line_segment(
        [sol, haut],
        Stroke::new(epaisseur + 2.0, Color32::from_black_alpha(110)),
    );
    painter.line_segment([sol, haut], Stroke::new(epaisseur, couleur));
    painter.circle_filled(sol, RAYON_POINT, Color32::WHITE);
}

/// Poignée que la loupe montre : celle qu'on glisse, sinon celle qui a reçu la molette il y a peu.
fn bord_a_la_loupe(contexte: &Context, trace: &TraceLargeur) -> Option<(Bord, bool)> {
    if let Some(Geste {
        action: Action::Bord { bord, .. },
        commence: true,
        ..
    }) = geste_en_cours(contexte, trace.photo())
    {
        return Some((bord, false));
    }
    molette_recente(contexte, trace, DUREE_LOUPE_MOLETTE).map(|m| (m.bord, true))
}

#[cfg(test)]
mod tests {
    use coeur::vue::Vue;
    use eframe::egui::{
        Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, TouchPhase, pos2,
    };

    use super::*;
    use crate::mesures::mesure_largeur::essais::{fiche, mesures_sur};

    const LARGEUR_HD: f64 = 5760.0;

    fn zone() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))
    }

    /// Cadre de la photo « a » (cap 0°), regardant un peu vers le sol, de sorte que la droite posée à 5 m soit visible.
    fn cadre() -> Cadre {
        Cadre {
            cap_mesure: 0.0,
            vue: Vue {
                lacet: 0.0,
                tangage: -0.45,
                champ_vertical: 1.6,
            },
            zone: zone(),
            rapport: f64::from(zone().width() / zone().height()),
        }
    }

    /// Une mesure de largeur sur la photo « a » et un contexte egui, comme la visionneuse les voit d'une image à l'autre.
    struct Banc {
        mesures: Mesures,
        contexte: Context,
        temps: f64,
    }

    impl Banc {
        fn nouveau() -> Self {
            Self {
                mesures: mesures_sur(&fiche("a", 0.0)),
                contexte: Context::default(),
                temps: 0.0,
            }
        }

        /// La trace de l'image : refaite à chaque image, d'après la mesure.
        fn trace(&self) -> TraceLargeur {
            let apercu = self.mesures.apercu(LARGEUR_HD).expect("aperçu");
            TraceLargeur::nouvelle(&cadre(), &apercu)
        }

        fn poignee(&self, bord: Bord) -> Pos2 {
            let trace = self.trace();
            trace
                .position_a(trace.apercu.decalages[rang(bord)])
                .expect("poignée")
        }

        fn droite(&self) -> Pos2 {
            self.trace().position_a(-1.0).expect("droite")
        }

        /// Une image de `saisir` ; retourne si le pointeur est pris par la mesure.
        fn image(&mut self, evenements: Vec<Event>) -> bool {
            self.temps += 0.016;
            let trace = self.trace();
            let entree = RawInput {
                events: evenements,
                time: Some(self.temps),
                screen_rect: Some(zone()),
                ..RawInput::default()
            };
            let mut pris = false;
            let mut sortie = self.contexte.run_ui(entree, |ui| {
                pris = saisir(ui, Some(&trace), Some(&cadre()), true, &mut self.mesures);
            });
            sortie.textures_delta.clear();
            pris
        }

        /// Appui en `depart`, déplacement jusqu'à `arrivee` en trois étapes, puis relâchement : ce que `saisir` a rendu à chaque
        /// image, le relâchement compris.
        fn glisser(
            &mut self,
            depart: Pos2,
            arrivee: Pos2,
            (bouton, modifiers): (PointerButton, Modifiers),
        ) -> Vec<bool> {
            let mut debut = vec![Event::ModifiersChanged(modifiers)];
            debut.extend(appui(depart, bouton, modifiers));
            let mut pris = vec![self.image(debut)];
            for i in 1..=3 {
                let point = depart + (arrivee - depart) * (i as f32 / 3.0);
                pris.push(self.image(vec![Event::PointerMoved(point)]));
            }
            pris.push(self.image(relache(arrivee, bouton, modifiers)));
            pris
        }
    }

    fn appui(p: Pos2, bouton: PointerButton, modifiers: Modifiers) -> Vec<Event> {
        vec![
            Event::PointerMoved(p),
            Event::PointerButton {
                pos: p,
                button: bouton,
                pressed: true,
                modifiers,
            },
        ]
    }

    fn relache(p: Pos2, bouton: PointerButton, modifiers: Modifiers) -> Vec<Event> {
        vec![Event::PointerButton {
            pos: p,
            button: bouton,
            pressed: false,
            modifiers,
        }]
    }

    fn cran(p: Pos2, crans: f32) -> Vec<Event> {
        vec![
            Event::PointerMoved(p),
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, crans),
                modifiers: Modifiers::NONE,
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
            },
        ]
    }

    const GAUCHE: (PointerButton, Modifiers) = (PointerButton::Primary, Modifiers::NONE);

    fn proche(a: f64, b: f64, tolerance: f64, message: &str) {
        assert!((a - b).abs() <= tolerance, "{message} : {a} contre {b}");
    }

    #[test]
    fn les_poignees_sont_saisies_avant_la_droite() {
        let banc = Banc::nouveau();
        let trace = banc.trace();
        assert_eq!(trace.bord_a(banc.poignee(Bord::Gauche)), Some(Bord::Gauche));
        assert_eq!(trace.bord_a(banc.poignee(Bord::Droit)), Some(Bord::Droit));
        let milieu = banc.droite();
        assert_eq!(trace.bord_a(milieu), None);
        assert!(trace.corps_a(milieu));
        assert!(!trace.corps_a(milieu + vec2(0.0, 80.0)));
    }

    #[test]
    fn le_sens_de_la_molette_suit_l_ecran() {
        let banc = Banc::nouveau();
        assert_eq!(banc.trace().sens_a_l_ecran(Bord::Droit), 1.0);
        let mut inverse = banc.mesures.apercu(LARGEUR_HD).expect("aperçu");
        inverse.droite.reverse();
        let retournee = TraceLargeur::nouvelle(&cadre(), &inverse);
        assert_eq!(retournee.sens_a_l_ecran(Bord::Droit), -1.0);
    }

    #[test]
    fn le_pointeur_montre_dans_quel_sens_tirer() {
        let banc = Banc::nouveau();
        let trace = banc.trace();
        let pointeur = |ou: Pos2| {
            let mut sortie = banc.contexte.run_ui(RawInput::default(), |ui| {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                icone_du_pointeur(ui.ctx(), &trace, None, Some(ou));
            });
            sortie.textures_delta.clear();
            sortie.platform_output.cursor_icon
        };
        assert_eq!(
            pointeur(banc.poignee(Bord::Gauche)),
            CursorIcon::ResizeHorizontal
        );
        assert_eq!(pointeur(banc.droite()), CursorIcon::ResizeVertical);
        assert_eq!(
            pointeur(pos2(20.0, 20.0)),
            CursorIcon::Grab,
            "la photo garde sa main"
        );
    }

    #[test]
    fn saisir_sans_trace_ne_prend_rien() {
        let contexte = Context::default();
        let mut mesures = Mesures::default();
        let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
            assert!(!saisir(ui, None, None, true, &mut mesures));
        });
        sortie.textures_delta.clear();
    }

    #[test]
    fn un_appui_loin_de_tout_ne_prend_pas_le_pointeur() {
        let mut banc = Banc::nouveau();
        let pris = banc.glisser(pos2(20.0, 20.0), pos2(60.0, 40.0), GAUCHE);
        assert!(pris.iter().all(|p| !p), "{pris:?}");
        assert!(banc.mesures.largeurs().is_empty());
    }

    #[test]
    fn glisser_une_poignee_regle_le_bord_en_un_geste_sans_tourner_la_photo() {
        let mut banc = Banc::nouveau();
        let depart = banc.poignee(Bord::Gauche);
        let avant = banc.trace().apercu.decalages;
        let pris = banc.glisser(depart, depart + vec2(-60.0, 0.0), GAUCHE);
        // Le pointeur est pris du premier appui jusqu'au relâchement compris : la visionneuse ne tourne pas.
        assert!(pris.iter().all(|p| *p), "{pris:?}");
        assert!(!banc.image(vec![Event::PointerMoved(pos2(400.0, 500.0))]));
        assert_eq!(banc.mesures.largeurs().len(), 1, "entrée dans la liste");
        let [gauche, droit] = banc.mesures.largeurs()[0].decalages;
        assert!(gauche < avant[0] - 0.3, "{gauche} contre {}", avant[0]);
        proche(droit, avant[1], 1e-9, "bord droit inchangé");
        banc.mesures.annuler();
        assert!(
            banc.mesures.largeurs().is_empty(),
            "un seul geste d'annulation"
        );
    }

    #[test]
    fn la_molette_sur_une_poignee_decale_le_bord_d_un_pixel_hd_par_cran() {
        let mut banc = Banc::nouveau();
        let poignee = banc.poignee(Bord::Droit);
        let avant = banc.trace().apercu.decalages[1];
        let par_cran = banc.trace().apercu.metres_par_cran[1];
        assert!(par_cran > 0.0 && par_cran < 0.05, "{par_cran}");
        assert!(banc.image(cran(poignee, 1.0)));
        let apres = banc.mesures.largeurs()[0].decalages[1];
        proche(
            apres - avant,
            par_cran,
            1e-9,
            "un cran vers la droite de l'écran",
        );
        // Un cran de plus, aussitôt : le même geste d'annulation.
        let poignee = banc.poignee(Bord::Droit);
        assert!(banc.image(cran(poignee, 2.0)));
        banc.mesures.annuler();
        assert!(banc.mesures.largeurs().is_empty());
        // Loin de toute poignée, la molette reste à la visionneuse (zoom).
        let mut ailleurs = Banc::nouveau();
        assert!(!ailleurs.image(cran(pos2(30.0, 30.0), 1.0)));
        assert!(ailleurs.mesures.largeurs().is_empty());
    }

    #[test]
    fn la_suite_du_defilement_d_un_cran_ne_zoome_pas_la_photo() {
        let mut banc = Banc::nouveau();
        let poignee = banc.poignee(Bord::Droit);
        assert!(banc.image(cran(poignee, 1.0)));
        // 0,3 s (18 images) où egui étale encore le défilement, même si le pointeur s'éloigne
        for _ in 0..17 {
            assert!(banc.image(vec![Event::PointerMoved(pos2(30.0, 30.0))]));
        }
        for _ in 0..3 {
            banc.image(Vec::new());
        }
        assert!(!banc.image(Vec::new()), "la visionneuse reprend la molette");
    }

    #[test]
    fn la_molette_affine_une_poignee_tenue_et_le_glisser_garde_l_ecart() {
        let mut banc = Banc::nouveau();
        let poignee = banc.poignee(Bord::Droit);
        let avant = banc.trace().apercu.decalages[1];
        let ajout = 5.0 * banc.trace().apercu.metres_par_cran[1];
        assert!(banc.image(appui(poignee, PointerButton::Primary, Modifiers::NONE)));
        assert!(banc.image(cran(poignee, 5.0)));
        let droit = |banc: &Banc| banc.mesures.largeurs()[0].decalages[1];
        proche(
            droit(&banc),
            avant + ajout,
            1e-9,
            "cinq crans, poignée tenue",
        );
        assert!(banc.image(Vec::new()));
        proche(droit(&banc), avant + ajout, 1e-9, "souris immobile");
        // Aller et retour de la souris : la poignée revient où la molette l'avait mise.
        assert!(banc.image(vec![Event::PointerMoved(poignee + vec2(40.0, 0.0))]));
        assert!(droit(&banc) > avant + ajout + 0.1, "le glisser continue");
        assert!(banc.image(vec![Event::PointerMoved(poignee)]));
        proche(droit(&banc), avant + ajout, 1e-3, "retour");
        banc.image(relache(poignee, PointerButton::Primary, Modifiers::NONE));
        banc.mesures.annuler();
        assert!(
            banc.mesures.largeurs().is_empty(),
            "un seul geste d'annulation"
        );
    }

    #[test]
    fn glisser_la_droite_la_fait_avancer_sans_l_ajouter_a_la_liste() {
        let mut banc = Banc::nouveau();
        let avant = banc.mesures.bilan().expect("bilan").distance;
        let depart = banc.droite();
        let pris = banc.glisser(depart, depart + vec2(0.0, 40.0), GAUCHE);
        assert!(pris.iter().all(|p| *p), "{pris:?}");
        let apres = banc.mesures.bilan().expect("bilan").distance;
        assert!(apres < avant - 0.2, "{apres} contre {avant}");
        assert!(banc.mesures.largeurs().is_empty());
        assert_eq!(banc.mesures.nombre_total(), 0);
    }

    #[test]
    fn le_bouton_droit_ou_maj_tourne_la_droite_et_alt_l_affine() {
        let mut banc = Banc::nouveau();
        let depart = banc.droite();
        banc.glisser(
            depart,
            depart + vec2(50.0, 0.0),
            (PointerButton::Secondary, Modifiers::NONE),
        );
        let rotation = banc.mesures.rotation_de_la_droite().expect("rotation");
        proche(
            rotation,
            -5.0,
            0.05,
            "50 points vers la droite : 5° dans le sens horaire",
        );
        let depart = banc.droite();
        banc.glisser(
            depart,
            depart + vec2(-20.0, 0.0),
            (PointerButton::Primary, Modifiers::SHIFT),
        );
        let rotation = banc.mesures.rotation_de_la_droite().expect("rotation");
        proche(
            rotation,
            -3.0,
            0.05,
            "Maj + 20 points vers la gauche : 2° de plus",
        );
        let depart = banc.droite();
        banc.glisser(
            depart,
            depart + vec2(30.0, 0.0),
            (PointerButton::Secondary, Modifiers::ALT),
        );
        let rotation = banc.mesures.rotation_de_la_droite().expect("rotation");
        proche(rotation, -3.3, 0.02, "Alt : dix fois plus fin");
        assert!(banc.mesures.largeurs().is_empty());
    }

    #[test]
    fn le_double_clic_sur_la_droite_la_remet_perpendiculaire() {
        let mut banc = Banc::nouveau();
        banc.mesures.tourner_la_droite(15.0, true);
        let p = banc.droite();
        let mut pris = Vec::new();
        for evenements in [
            appui(p, PointerButton::Primary, Modifiers::NONE),
            relache(p, PointerButton::Primary, Modifiers::NONE),
            appui(p, PointerButton::Primary, Modifiers::NONE),
            relache(p, PointerButton::Primary, Modifiers::NONE),
        ] {
            pris.push(banc.image(evenements));
        }
        assert!(pris[..3].iter().all(|p| *p), "{pris:?}");
        proche(
            banc.mesures.rotation_de_la_droite().expect("rotation"),
            0.0,
            1e-6,
            "perpendiculaire",
        );
    }

    #[test]
    fn la_droite_et_les_poignees_respectent_les_bornes() {
        let banc = Banc::nouveau();
        let trace = banc.trace();
        // Hors des curseurs : corps_a est faux.
        let hors_gauche = trace.position_a(-8.0).unwrap();
        let hors_droit = trace.position_a(8.0).unwrap();
        assert!(!trace.corps_a(hors_gauche));
        assert!(!trace.corps_a(hors_droit));
        // Poignées : départ au sol, extrémité uniquement vers le haut.
        for bord in Bord::TOUS {
            let [sol, haut] = trace.trait_de_la_poignee(bord, LONGUEUR_POIGNEE).unwrap();
            assert_eq!(sol, banc.poignee(bord));
            assert!(haut.y < sol.y, "{bord:?} : {sol:?} -> {haut:?}");
        }
    }
}
