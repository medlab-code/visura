// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Loupe ronde pendant le réglage d'un curseur (glisser ou molette), comme `src/loupe.js` du site : curseur de hauteur
//! (et pivot de la droite, centrée alors sur le point saisi, sans trait de curseur) ou poignée d'un bord de largeur.
//!
//! La loupe agrandit ce qui est à l'écran : la même perspective que la visionneuse, autour du point visé, dans un carré de
//! 180 points dont la carte graphique ne dessine que le disque (`Cible::Loupe`). Une vue recentrée sur la direction visée
//! changerait l'inclinaison des lignes loin du centre de l'écran. Ce qu'elle vise ([`Visee`]) et ce qu'elle trace
//! par-dessus ([`Traits`]) viennent de l'outil : ici, la géométrie du disque, sa place, son agrandissement et son dessin
//! sont communs ; [`LoupeHauteur`] donne à la loupe ce que la hauteur montre. Affichage seulement : aucune mesure ne
//! s'appuie sur ce fichier.

use std::f64::consts::TAU;

use coeur::calage::Calage;
use coeur::hauteur::Direction;
use coeur::vue::Vue;
use eframe::egui::{Align2, Color32, Context, FontId, Id, Painter, Pos2, Rect, Stroke, Ui, vec2};
use eframe::egui_wgpu::Callback;
use interface::theme::{COULEUR_ACCENT, nombre, nombre_signe};

use crate::mesures::dessin_hauteur::{
    Cadre, Curseur, EPAISSEUR_CURSEUR_SURVOL, EPAISSEUR_DROITE, Hauteurs, RAYON_POINT, ROUGE,
    SujetLoupe, Trace, hauteurs_affichees, largeur_hd, sujet_de_la_loupe, tracer_morceau,
};
use crate::mesures::mesure_hauteur::{Mesures, est_inclinee};
use crate::photo::PhotoOuverte;
use crate::photo::rendu_photo::{Cible, Parametres, RappelPhoto};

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
pub(crate) const LONGUEUR_TRAIT: f32 = 56.0;
const VIDE_VISEE: f32 = 9.0;

/// Place de la loupe par rapport au point visé.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// À gauche ; à droite seulement si la place manque (hauteur).
    AGauche,
    /// Au-dessus ; à gauche, puis à droite, si la place manque (largeur).
    AuDessus,
}

/// Mémoire du disque posé à la molette : il ne bouge pas pendant la série de crans.
fn id_disque_pose() -> Id {
    Id::unique("loupe_disque_pose")
}

/// Ce que la loupe vise : sa place à l'écran dans la visionneuse, où la loupe se tient, et si elle est réglée à la
/// molette (le disque est alors posé et ne bouge plus pendant la série de crans).
pub struct Visee {
    pub ecran: Pos2,
    pub place: Place,
    pub molette: bool,
}

/// Ce que la loupe trace par-dessus la photo agrandie, en points de l'écran de la loupe ([`Loupe::cadre`]).
pub struct Traits {
    /// Points de la droite, découpée au disque et au vide autour du point visé.
    pub droite: Vec<Option<Pos2>>,
    /// Trait du curseur, avec son vide autour du point visé ; `None` : pas de trait.
    pub curseur: Option<[Pos2; 2]>,
    /// Demi-curseur `[sol, haut]` vers le haut uniquement, avec point blanc au sol.
    pub demi_curseur: Option<[Pos2; 2]>,
    /// Point blanc au centre, sans trait de curseur (le pivot de la droite).
    pub point: bool,
    /// Réticule de visée en croix centré sur le point visé.
    pub reticule: bool,
    /// Texte sous le disque.
    pub legende: Option<String>,
}

impl Traits {
    /// Traits d'une loupe de visée : uniquement le réticule centré.
    pub fn visee() -> Self {
        Self {
            droite: Vec::new(),
            curseur: None,
            demi_curseur: None,
            point: false,
            reticule: true,
            legende: None,
        }
    }
}

/// Loupe à dessiner pendant cette image.
pub struct Loupe {
    disque: Rect,
    /// Point de l'écran montré au centre du disque.
    vise: Pos2,
    agrandissement: f64,
    /// Luminosité et contraste de la photo agrandie, comme ceux de la photo (facteurs, 1 = inchangé).
    reglage: [f32; 2],
}

impl Loupe {
    /// Applique à la photo agrandie la luminosité et le contraste de la visionneuse.
    pub fn avec_reglage(self, reglage: [f32; 2]) -> Self {
        Self { reglage, ..self }
    }

    /// Loupe de ce qui est visé, si la zone est assez grande et que la visée est à l'écran ; sans visée, le
    /// disque posé à la molette est oublié. `largeur_hd` : pixels de l'image HD pour 360°.
    pub fn nouvelle(
        contexte: &Context,
        cadre: &Cadre,
        visee: Option<Visee>,
        largeur_hd: f64,
    ) -> Option<Self> {
        let loupe = visee.and_then(|visee| Self::placee(contexte, cadre, &visee, largeur_hd));
        if loupe.is_none() {
            contexte.data_mut(|d| d.insert_temp(id_disque_pose(), None::<Rect>));
        }
        loupe
    }

    fn placee(contexte: &Context, cadre: &Cadre, visee: &Visee, largeur_hd: f64) -> Option<Self> {
        let pose = contexte
            .data(|d| d.get_temp::<Option<Rect>>(id_disque_pose()))
            .flatten()
            .filter(|r| visee.molette && cadre.zone.contains_rect(encombrement(*r)));
        let disque = match pose {
            Some(pose) => pose,
            None => placer(visee.ecran, cadre.zone, visee.place)?,
        };
        contexte.data_mut(|d| d.insert_temp(id_disque_pose(), visee.molette.then_some(disque)));
        Some(Self {
            disque,
            vise: visee.ecran,
            agrandissement: agrandissement(
                echelle_en(cadre, visee.ecran),
                f64::from(contexte.pixels_per_point()),
                largeur_hd,
            ),
            reglage: [1.0, 1.0],
        })
    }

    /// Zone occupée, légende comprise : l'étiquette de valeur de la visionneuse ne s'y dessine pas.
    pub fn zone(&self) -> Rect {
        encombrement(self.disque)
    }

    /// Cadre de la loupe : celui de la visionneuse, agrandi autour du point visé, qui passe au centre du disque.
    pub fn cadre(&self, cadre: &Cadre) -> Cadre {
        let facteur = self.agrandissement as f32;
        let coin = self.disque.center() + (cadre.zone.min - self.vise) * facteur;
        Cadre {
            zone: Rect::from_min_size(coin, cadre.zone.size() * facteur),
            ..*cadre
        }
    }

    /// Même extrait pour la carte graphique : champ vertical (radians) du disque et place de son centre dans le plan de
    /// l'image, à une unité de la caméra (voir [`Parametres::decentrage`]).
    fn extrait(&self, cadre: &Cadre) -> (f64, [f64; 2]) {
        let hauteur = f64::from(cadre.zone.height());
        let par_point = 2.0 * (cadre.vue.champ_vertical / 2.0).tan() / hauteur;
        let ecart = self.vise - cadre.zone.center();
        let demi = f64::from(DIAMETRE) / 2.0 / self.agrandissement * par_point;
        (
            2.0 * demi.atan(),
            [
                f64::from(ecart.x) * par_point,
                f64::from(-ecart.y) * par_point,
            ],
        )
    }

    /// Dessine la photo agrandie, la droite, le trait du curseur, l'anneau et la légende.
    pub fn dessiner(&self, ui: &Ui, photo: &PhotoOuverte, cadre: &Cadre, traits: &Traits) {
        let contexte = ui.ctx();
        let peintre = ui.painter_at(cadre.zone);
        let pixels = contexte.pixels_per_point();
        let (champ_vertical, decentrage) = self.extrait(cadre);
        let rappel = RappelPhoto {
            panneau: photo.panneau(),
            cible: Cible::Loupe,
            zone: self.disque,
            parametres: Parametres {
                vue: Vue {
                    champ_vertical,
                    ..cadre.vue
                },
                decentrage,
                reglage: self.reglage,
                ..photo.parametres(1.0, [DIAMETRE * pixels; 2])
            },
            table: photo.table(),
            envois: photo.envois(),
        };
        peintre.add(Callback::new_paint_callback(self.disque, rappel));
        let centre = self.disque.center();
        let rayon = DIAMETRE / 2.0;
        for morceau in morceaux_du_disque(&traits.droite, centre, rayon, VIDE_VISEE) {
            tracer_morceau(&peintre, morceau, EPAISSEUR_DROITE);
        }
        if let Some(bouts) = traits.curseur {
            trait_avec_vide(&peintre, bouts);
        }
        if let Some(bouts) = traits.demi_curseur {
            trait_demi_avec_vide(&peintre, bouts);
        }
        if traits.point {
            peintre.circle_filled(centre, RAYON_POINT, Color32::WHITE);
        }
        if traits.reticule {
            dessiner_reticule(&peintre, centre);
        }
        anneau(&peintre, centre, rayon);
        if let Some(texte) = &traits.legende {
            dessiner_legende(&peintre, self.disque, texte);
        }
    }
}

/// Loupe d'un curseur de hauteur ou du pivot de la droite : ce qu'elle vise et ce qu'elle trace viennent de la mesure.
pub struct LoupeHauteur {
    loupe: Loupe,
    sujet: SujetLoupe,
    /// Longueur (m) du point visé, sur la droite.
    h: f64,
}

impl LoupeHauteur {
    /// Loupe du curseur en cours de réglage ou de la droite en pivot, si la zone est assez grande et que le curseur est à
    /// l'écran.
    pub fn nouvelle(
        contexte: &Context,
        cadre: &Cadre,
        trace: &Trace,
        photo: &PhotoOuverte,
    ) -> Option<Self> {
        let sujet = sujet_de_la_loupe(contexte, trace);
        let point_vise = sujet.and_then(|sujet| match sujet {
            SujetLoupe::Curseur { curseur, molette } => {
                Some((hauteurs_affichees(contexte, trace).de(curseur)?, molette))
            }
            SujetLoupe::Droite { h } => Some((h, false)),
        });
        let visee = point_vise.and_then(|(h, molette)| {
            Some(Visee {
                ecran: trace.position_a(h)?,
                place: Place::AGauche,
                molette,
            })
        });
        let largeur = largeur_hd(photo.fiche.dimensions.map(|d| d.0));
        let loupe = Loupe::nouvelle(contexte, cadre, visee, largeur)?;
        Some(Self {
            loupe,
            sujet: sujet?,
            h: point_vise?.0,
        })
    }

    /// Applique à la photo agrandie la luminosité et le contraste de la visionneuse.
    pub fn avec_reglage(self, reglage: [f32; 2]) -> Self {
        Self {
            loupe: self.loupe.avec_reglage(reglage),
            ..self
        }
    }

    /// Zone occupée, légende comprise : l'étiquette de valeur de la visionneuse ne s'y dessine pas.
    pub fn zone(&self) -> Rect {
        self.loupe.zone()
    }

    /// Dessine la loupe : la droite, le trait du curseur (ou le point du pivot) et la légende.
    pub fn dessiner(
        &self,
        ui: &Ui,
        cadre: &Cadre,
        trace: &Trace,
        (photo, mesures, calage): (&PhotoOuverte, &Mesures, &Calage),
    ) {
        let cadre_loupe = self.loupe.cadre(cadre);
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
        let hauteurs = hauteurs_affichees(ui.ctx(), trace);
        let (bas, haut) = hauteurs.bornes_droite();
        let (curseur, point, legende) = match self.sujet {
            SujetLoupe::Curseur { curseur, .. } => (
                trace_loupe.trait_de_longueur(self.h, LONGUEUR_TRAIT),
                false,
                legende(&hauteurs, curseur),
            ),
            SujetLoupe::Droite { .. } => (None, true, Some(legende_inclinaison(trace.axe()))),
        };
        let traits = Traits {
            droite: trace_loupe.points_entre(bas, haut),
            curseur,
            demi_curseur: None,
            point,
            reticule: false,
            legende,
        };
        self.loupe.dessiner(ui, photo, cadre, &traits);
    }
}

/// Disque et légende sous lui.
fn encombrement(disque: Rect) -> Rect {
    Rect::from_min_max(
        disque.min,
        Pos2::new(disque.right(), disque.bottom() + HAUTEUR_LEGENDE),
    )
}

/// Disque (carré de `DIAMETRE`) à la place voulue autour de `visee`, sinon à la première des places de secours où il
/// tient, légende comprise. À côté du point visé, il est centré en hauteur sur lui ; au-dessus, centré en largeur ; et
/// ramené dans la zone. `None` si la zone est trop petite pour la loupe.
fn placer(visee: Pos2, zone: Rect, place: Place) -> Option<Rect> {
    let taille = vec2(DIAMETRE, DIAMETRE + HAUTEUR_LEGENDE);
    if zone.width() < taille.x || zone.height() < taille.y {
        return None;
    }
    let x = (visee.x - DIAMETRE / 2.0).clamp(zone.left(), zone.right() - taille.x);
    let y = (visee.y - DIAMETRE / 2.0).clamp(zone.top(), zone.bottom() - taille.y);
    let dessus = Pos2::new(x, visee.y - ECART - taille.y);
    let gauche = Pos2::new(visee.x - ECART - DIAMETRE, y);
    let droite = Pos2::new(visee.x + ECART, y);
    let coins = match place {
        Place::AGauche => vec![gauche, droite],
        Place::AuDessus => vec![dessus, gauche, droite],
    };
    coins
        .into_iter()
        .find(|coin| zone.contains_rect(Rect::from_min_size(*coin, taille)))
        .map(|coin| Rect::from_min_size(coin, vec2(DIAMETRE, DIAMETRE)))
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

/// Agrandissement de la loupe pour une photo qui s'affiche à `echelle` points par radian au point visé : ×3, sans que le
/// pixel natif de la photo HD (`largeur_hd` pixels pour 360°) dépasse `TEXEL_MAX` pixels physiques (`pixels_par_point` par
/// point), et jamais moins de ×1.
fn agrandissement(echelle: f64, pixels_par_point: f64, largeur_hd: f64) -> f64 {
    let texels_par_radian = largeur_hd / TAU;
    (TEXEL_MAX * texels_par_radian / (echelle * pixels_par_point)).clamp(1.0, AGRANDISSEMENT)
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

/// Demi-trait rouge du curseur vers le haut depuis le sol, avec vide autour du point visé au sol.
fn trait_demi_avec_vide(peintre: &Painter, [sol, haut]: [Pos2; 2]) {
    let sens = (haut - sol).normalized();
    let bouts = [sol + sens * VIDE_VISEE, haut];
    peintre.line_segment(
        bouts,
        Stroke::new(
            EPAISSEUR_CURSEUR_SURVOL + 2.0,
            Color32::from_black_alpha(110),
        ),
    );
    peintre.line_segment(bouts, Stroke::new(EPAISSEUR_CURSEUR_SURVOL, ROUGE));
    peintre.circle_filled(sol, RAYON_POINT, Color32::WHITE);
}

/// Réticule en croix fin centré sur le point visé de la loupe.
fn dessiner_reticule(peintre: &Painter, centre: Pos2) {
    let demi = LONGUEUR_TRAIT / 2.0;
    let branches = [
        [centre - vec2(demi, 0.0), centre - vec2(VIDE_VISEE, 0.0)],
        [centre + vec2(VIDE_VISEE, 0.0), centre + vec2(demi, 0.0)],
        [centre - vec2(0.0, demi), centre - vec2(0.0, VIDE_VISEE)],
        [centre + vec2(0.0, VIDE_VISEE), centre + vec2(0.0, demi)],
    ];
    for bouts in branches {
        peintre.line_segment(bouts, Stroke::new(3.5, Color32::from_black_alpha(150)));
        peintre.line_segment(bouts, Stroke::new(1.5, COULEUR_ACCENT));
    }
    peintre.circle_filled(centre, RAYON_POINT, Color32::WHITE);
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
                roulis: 0.0,
            },
            zone: ZONE,
            rapport: 800.0 / 450.0,
        }
    }

    fn loupe_en(cadre: &Cadre, point: Pos2, largeur_hd: f64) -> Loupe {
        Loupe {
            disque: Rect::from_min_size(pos2(500.0, 40.0), vec2(DIAMETRE, DIAMETRE)),
            vise: point,
            agrandissement: agrandissement(echelle_en(cadre, point), 1.0, largeur_hd),
            reglage: [1.0, 1.0],
        }
    }

    const POINTS_VISES: [Pos2; 4] = [
        pos2(400.0, 225.0),
        pos2(40.0, 60.0),
        pos2(780.0, 400.0),
        pos2(700.0, 30.0),
    ];

    #[test]
    fn l_echelle_au_centre_est_celle_de_la_perspective() {
        let c = cadre(70.0, 0.0, 0.0);
        let attendue = 225.0 / (35.0_f64.to_radians()).tan();
        assert!((echelle_en(&c, ZONE.center()) - attendue).abs() < 1e-3 * attendue);
    }

    #[test]
    fn la_loupe_agrandit_l_ecran_trois_fois_sans_tourner_les_lignes() {
        for champ in [70.0, 100.0] {
            let c = cadre(champ, 20.0, -25.0);
            for point in POINTS_VISES {
                let loupe = loupe_en(&c, point, 1e6);
                let agrandi = loupe.cadre(&c);
                for ecart in [vec2(0.0, 0.0), vec2(20.0, 0.0), vec2(-9.0, 14.0)] {
                    let place = agrandi.vers_ecran(c.depuis_ecran(point + ecart)).unwrap();
                    let attendue = loupe.disque.center() + ecart * 3.0;
                    assert!(
                        (place - attendue).length() < 0.02,
                        "champ {champ}, {point:?} + {ecart:?} : {place:?}, attendu {attendue:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn la_photo_agrandie_et_les_traits_montrent_la_meme_chose() {
        let c = cadre(80.0, 20.0, -25.0);
        for point in POINTS_VISES {
            let loupe = loupe_en(&c, point, 1e6);
            let (champ, [x0, y0]) = loupe.extrait(&c);
            let demi = (champ / 2.0).tan();
            let demi_photo = (c.vue.champ_vertical / 2.0).tan();
            // Bord droit et bord haut du disque : dans la carte graphique, puis par le cadre des traits.
            for (nx, ny) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (-0.6, 0.8)] {
                let (x, y) = (x0 + nx * demi, y0 + ny * demi);
                let (lacet, tangage) =
                    c.vue
                        .direction(x / (c.rapport * demi_photo), y / demi_photo, c.rapport);
                let direction = Direction {
                    cap: lacet.to_degrees(),
                    elevation: tangage.to_degrees(),
                };
                let place = loupe.cadre(&c).vers_ecran(direction).unwrap();
                let attendue =
                    loupe.disque.center() + vec2(nx as f32, -ny as f32) * (DIAMETRE / 2.0);
                assert!(
                    (place - attendue).length() < 0.02,
                    "{place:?}, {attendue:?}"
                );
            }
        }
    }

    #[test]
    fn le_plafond_du_pixel_natif_borne_l_agrandissement() {
        let echelle = echelle_en(&cadre(70.0, 0.0, 0.0), ZONE.center());
        let largeur = |fois: f64| fois * echelle * TAU / TEXEL_MAX;
        assert!((agrandissement(echelle, 1.0, largeur(1.2)) - 1.2).abs() < 1e-9);
        assert_eq!(agrandissement(echelle, 1.0, largeur(100.0)), 3.0);
        // Photo très pauvre en pixels : la photo n'est jamais rétrécie.
        assert_eq!(agrandissement(echelle, 1.0, 100.0), 1.0);
        // Écran à 2 pixels par point : le plafond joue plus tôt.
        assert!((agrandissement(echelle, 2.0, largeur(3.0)) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn la_loupe_de_hauteur_est_a_gauche_du_point_vise() {
        for x in [210.0, 300.0, 700.0, 800.0] {
            let disque = placer(pos2(x, 200.0), ZONE, Place::AGauche).unwrap();
            assert_eq!(disque.right(), x - ECART);
            assert_eq!(disque.center().y, 200.0);
            assert_eq!(disque.size(), vec2(DIAMETRE, DIAMETRE));
        }
        // Trop près du bord gauche de la photo : à droite.
        let disque = placer(pos2(209.0, 200.0), ZONE, Place::AGauche).unwrap();
        assert_eq!(disque.left(), 209.0 + ECART);
        // Les deux côtés manquent : pas de loupe.
        let etroite = Rect::from_min_max(pos2(0.0, 0.0), pos2(300.0, 450.0));
        assert!(placer(pos2(150.0, 200.0), etroite, Place::AGauche).is_none());
    }

    #[test]
    fn la_loupe_de_largeur_est_au_dessus_du_curseur_legende_comprise() {
        let disque = placer(pos2(400.0, 300.0), ZONE, Place::AuDessus).unwrap();
        assert_eq!(encombrement(disque).bottom(), 300.0 - ECART);
        assert_eq!(disque.center().x, 400.0);
        // Près d'un bord de la photo, elle reste au-dessus, ramenée dans la zone.
        let disque = placer(pos2(20.0, 300.0), ZONE, Place::AuDessus).unwrap();
        assert_eq!(encombrement(disque).bottom(), 300.0 - ECART);
        assert_eq!(disque.left(), ZONE.left());
        // Trop près du haut : à gauche, puis à droite.
        let disque = placer(pos2(400.0, 200.0), ZONE, Place::AuDessus).unwrap();
        assert_eq!(disque.right(), 400.0 - ECART);
        let disque = placer(pos2(100.0, 200.0), ZONE, Place::AuDessus).unwrap();
        assert_eq!(disque.left(), 100.0 + ECART);
    }

    #[test]
    fn le_disque_pose_a_la_molette_ne_bouge_plus() {
        let contexte = Context::default();
        let c = cadre(70.0, 0.0, 0.0);
        let disque = |x, molette| {
            let visee = Visee {
                ecran: pos2(x, 300.0),
                place: Place::AuDessus,
                molette,
            };
            let loupe = Loupe::nouvelle(&contexte, &c, Some(visee), 1e6);
            loupe.unwrap().disque.center().x
        };
        assert_eq!(disque(400.0, true), 400.0);
        assert_eq!(disque(410.0, true), 400.0);
        // En glissant, il suit le curseur ; la série suivante de crans repart d'où il est.
        assert_eq!(disque(420.0, false), 420.0);
        assert_eq!(disque(430.0, true), 430.0);
    }

    #[test]
    fn la_loupe_reste_dans_la_zone_legende_comprise() {
        for place in [Place::AGauche, Place::AuDessus] {
            for y in [-50.0, 0.0, 60.0, 400.0, 450.0, 600.0] {
                let disque = placer(pos2(300.0, y), ZONE, place).unwrap();
                assert!(
                    ZONE.contains_rect(encombrement(disque)),
                    "{place:?}, y = {y} : {disque:?}"
                );
            }
            let basse = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 200.0));
            assert!(placer(pos2(300.0, 100.0), basse, place).is_none());
        }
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
