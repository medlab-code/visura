// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Poignées du graphique : bords et accotements, saisis sur leur trait ; haut et pied du talus, saisis sur le terrain.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Ui, vec2};

use super::curseurs::{ACCOTEMENT, BORD};
use super::dessin::TALUS;
use super::etiquettes::Boite;
use super::recalage::{Curseur, Poignee};
use super::saisie::{Geste, Saisie, Vue};
use super::scene::{Cadre, Point, Sujet};

/// Portée de la saisie d'un trait et d'un bout de talus (points).
const PORTEE_TRAIT: f32 = 6.0;
const PORTEE_TALUS: f32 = 10.0;

/// Curseurs d'un graphique et leur place.
pub struct Poignees<'a> {
    pub sujet: &'a Sujet<'a>,
    pub curseurs: &'a [Curseur],
    pub cadre: &'a Cadre,
    /// Coin haut gauche du graphique à l'écran.
    pub origine: Pos2,
}

impl Poignees<'_> {
    /// Point du terrain sous un curseur ; `None` hors du cadre.
    fn pied(&self, curseur: &Curseur) -> Option<Point> {
        let Boite {
            gauche,
            haut,
            droite,
            bas,
        } = self.cadre.boite;
        let altitude = self.sujet.altitude_de(curseur)?;
        let (x, y) = (self.cadre.x(curseur.abscisse), self.cadre.y(altitude));
        ((gauche..=droite).contains(&x) && (haut..=bas).contains(&y)).then_some((x, y))
    }

    /// Le bout du talus, petit et souvent au pied d'un bord, passe avant le trait du bord, saisi plus haut.
    fn sous(&self, (x, y): Point) -> Option<Poignee> {
        let portee = |curseur: &Curseur| -> Option<(bool, f32)> {
            let (cx, cy) = self.pied(curseur)?;
            let talus = curseur.poignee.est_du_talus();
            let distance = if talus {
                (x - cx).hypot(y - cy)
            } else {
                (x - cx).abs()
            };
            let a_portee = if talus {
                distance <= PORTEE_TALUS
            } else {
                distance <= PORTEE_TRAIT && (self.cadre.boite.haut..=cy).contains(&y)
            };
            a_portee.then_some((!talus, distance))
        };
        self.curseurs
            .iter()
            .filter_map(|c| Some((portee(c)?, c.poignee)))
            .min_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)))
            .map(|(_, poignee)| poignee)
    }

    /// Geste sur les poignées. `pointeur` : sa position dans le graphique, s'il est dessus.
    pub fn regler(&self, ui: &Ui, pointeur: Option<Point>, saisie: &mut Saisie) -> Option<Geste> {
        let partout = ui.input(|i| i.pointer.latest_pos());
        saisie.avancer(
            ui,
            &Vue {
                curseurs: self.curseurs,
                dessous: pointeur.and_then(|p| self.sous(p)),
                pointeur: partout.map(|p| self.cadre.abscisse(p.x - self.origine.x)),
                sens: 1.0,
            },
        )
    }

    /// Bouts des talus, seulement si le pointeur est sur le graphique, et poignée active avec sa place.
    pub fn dessiner(
        &self,
        peintre: &Painter,
        sur_le_graphique: bool,
        active: Option<Poignee>,
    ) -> Option<(Pos2, &str)> {
        let mut place_active = None;
        for curseur in self.curseurs {
            let Some((x, y)) = self.pied(curseur) else {
                continue;
            };
            let pied = self.origine + vec2(x, y);
            let en_evidence = active == Some(curseur.poignee);
            let couleur = couleur(curseur.poignee);
            if curseur.poignee.est_du_talus() {
                if sur_le_graphique || en_evidence {
                    let rayon = if en_evidence { 7.0 } else { 4.5 };
                    peintre.circle(pied, rayon, couleur, Stroke::new(2.0, Color32::WHITE));
                }
            } else if en_evidence {
                let haut = self.origine.y + self.cadre.boite.haut;
                peintre.vline(x + self.origine.x, haut..=pied.y, Stroke::new(3.0, couleur));
            }
            // Marque discrète : ce trait se saisit
            if !curseur.poignee.est_du_talus() && sur_le_graphique {
                let haut = self.origine.y + self.cadre.boite.haut;
                let prise = Rect::from_center_size(
                    Pos2::new(pied.x, f32::midpoint(haut, pied.y)),
                    vec2(6.0, 16.0),
                );
                peintre.rect_filled(prise, 2.0, couleur);
            }
            if en_evidence {
                place_active = Some((pied, curseur.texte.as_str()));
            }
        }
        place_active
    }
}

fn couleur(poignee: Poignee) -> Color32 {
    match poignee {
        Poignee::Bord(_) => BORD,
        Poignee::Accotement(_) => ACCOTEMENT,
        Poignee::HautDuTalus(_) | Poignee::PiedDuTalus(_) => TALUS,
    }
}

#[cfg(test)]
mod tests {
    use coeur::profil::Cote;

    use super::*;
    use crate::profil::essais::{Cas, largeur_approchee};
    use crate::profil::scene;

    #[test]
    fn le_bord_se_saisit_sur_son_trait_et_le_talus_sur_le_terrain() {
        let cas = Cas::en_remblai();
        let sujet = cas.sujet();
        let scene =
            scene::composer(&sujet, (1100.0, 360.0), &largeur_approchee).expect("assez de place");
        let poignees = Poignees {
            sujet: &sujet,
            curseurs: &cas.calcule.curseurs,
            cadre: &scene.cadre,
            origine: Pos2::ZERO,
        };
        let pied = |poignee| {
            let curseur = cas.calcule.curseurs.iter().find(|c| c.poignee == poignee);
            poignees.pied(curseur.expect("curseur")).expect("visible")
        };
        let haut = scene.cadre.boite.haut + 4.0;
        for poignee in [
            Poignee::Bord(Cote::Gauche),
            Poignee::Bord(Cote::Droit),
            Poignee::Accotement(Cote::Droit),
        ] {
            assert_eq!(poignees.sous((pied(poignee).0, haut)), Some(poignee));
        }
        for poignee in [
            Poignee::HautDuTalus(Cote::Droit),
            Poignee::PiedDuTalus(Cote::Droit),
        ] {
            assert_eq!(poignees.sous(pied(poignee)), Some(poignee));
        }
    }
}
