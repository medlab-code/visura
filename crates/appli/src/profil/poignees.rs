// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Poignées du graphique : bords et accotements, saisis sur leur trait ; haut et pied du talus, saisis sur le terrain.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Ui, vec2};

use super::curseurs::BORD;
use super::dessin::{CHUTE, TALUS};
use super::etiquettes::Boite;
use super::recalage::{Curseur, Poignee};
use super::saisie::{Geste, Saisie, Vue};
use super::scene::{Cadre, Point, Sujet};

/// Portée de la saisie d'un trait et d'un point du terrain (points).
const PORTEE_TRAIT: f32 = 6.0;
const PORTEE_POINT: f32 = 10.0;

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

    /// Ordonnée du haut du trait saisi d'une poignée verticale (dans les coordonnées du graphique).
    fn haut_du_trait(&self, curseur: &Curseur) -> Option<f32> {
        let Boite { haut, bas, .. } = self.cadre.boite;
        match curseur.poignee {
            Poignee::Bord(_) | Poignee::Accotement(_) => Some(haut),
            Poignee::ArriveeDeChute(cote) => {
                let chute = self.sujet.profil.cotes.du(cote).chute?;
                let coupe = self.sujet.coupe(chute.le_long)?;
                let bord = coupe.bord(cote)?;
                let z_depart = coupe.altitude(bord + cote.signe() * chute.depart)?;
                Some(self.cadre.y(z_depart).clamp(haut, bas))
            }
            Poignee::DepartDeChute(_) | Poignee::HautDuTalus(_) | Poignee::PiedDuTalus(_) => None,
        }
    }

    /// `(pied_sur_terrain, centre_poignee)` d'une poignée ; décale `DepartDeChute` vers le haut s'il chevauche une
    /// autre poignée ponctuelle du même côté.
    fn position(&self, curseur: &Curseur) -> Option<(Point, Point)> {
        let pied = self.pied(curseur)?;
        let mut centre = pied;
        if let Poignee::DepartDeChute(cote) = curseur.poignee {
            let chevauche = self.curseurs.iter().any(|autre| {
                matches!(
                    autre.poignee,
                    Poignee::HautDuTalus(c) | Poignee::PiedDuTalus(c) if c == cote
                ) && self
                    .pied(autre)
                    .is_some_and(|(ax, ay)| (ax - pied.0).hypot(ay - pied.1) < 10.0)
            });
            if chevauche {
                centre.1 = (pied.1 - 14.0).max(self.cadre.boite.haut + 6.0);
            }
        }
        Some((pied, centre))
    }

    /// Une poignée ponctuelle, souvent au pied d'un bord, passe avant le trait vertical.
    fn sous(&self, (x, y): Point) -> Option<Poignee> {
        let portee = |curseur: &Curseur| -> Option<(bool, f32)> {
            let (_, (cx, cy)) = self.position(curseur)?;
            let point = curseur.poignee.est_un_point();
            let distance = if point {
                (x - cx).hypot(y - cy)
            } else {
                (x - cx).abs()
            };
            let a_portee = if point {
                distance <= PORTEE_POINT
            } else {
                let haut = self.haut_du_trait(curseur)?;
                let marge = if matches!(curseur.poignee, Poignee::ArriveeDeChute(_)) {
                    4.0
                } else {
                    0.0
                };
                let min_y = (haut - marge).max(self.cadre.boite.haut);
                let max_y = (cy + marge).min(self.cadre.boite.bas);
                distance <= PORTEE_TRAIT && (min_y..=max_y).contains(&y)
            };
            a_portee.then_some((!point, distance))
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
    /// `accotement` : couleur des accotements sur le graphique.
    pub fn dessiner(
        &self,
        peintre: &Painter,
        accotement: Color32,
        sur_le_graphique: bool,
        active: Option<Poignee>,
    ) -> Option<(Pos2, &str)> {
        let mut place_active = None;
        for curseur in self.curseurs {
            let Some((pied_local, centre_local)) = self.position(curseur) else {
                continue;
            };
            let pied = self.origine + vec2(pied_local.0, pied_local.1);
            let centre = self.origine + vec2(centre_local.0, centre_local.1);
            let en_evidence = active == Some(curseur.poignee);
            let couleur = couleur(curseur.poignee, accotement);
            if curseur.poignee.est_un_point() {
                if sur_le_graphique || en_evidence {
                    if centre != pied {
                        peintre.line_segment([centre, pied], Stroke::new(1.5, couleur));
                    }
                    let rayon = if en_evidence { 7.0 } else { 4.5 };
                    peintre.circle(centre, rayon, couleur, Stroke::new(2.0, Color32::WHITE));
                }
            } else if let Some(haut_trait) = self.haut_du_trait(curseur) {
                let haut = self.origine.y + haut_trait;
                if en_evidence {
                    peintre.vline(
                        pied_local.0 + self.origine.x,
                        haut..=pied.y,
                        Stroke::new(3.0, couleur),
                    );
                }
                // Marque discrète : ce trait se saisit
                if sur_le_graphique {
                    let hauteur = (pied.y - haut).clamp(6.0, 16.0);
                    let prise = Rect::from_center_size(
                        Pos2::new(pied.x, f32::midpoint(haut, pied.y)),
                        vec2(6.0, hauteur),
                    );
                    peintre.rect_filled(prise, 2.0, couleur);
                }
            }
            if en_evidence {
                place_active = Some((centre, curseur.texte.as_str()));
            }
        }
        place_active
    }
}

fn couleur(poignee: Poignee, accotement: Color32) -> Color32 {
    match poignee {
        Poignee::Bord(_) => BORD,
        Poignee::Accotement(_) => accotement,
        Poignee::DepartDeChute(_) | Poignee::ArriveeDeChute(_) => CHUTE,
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
            Poignee::DepartDeChute(Cote::Droit),
        ] {
            let centre = poignees
                .position(
                    cas.calcule
                        .curseurs
                        .iter()
                        .find(|c| c.poignee == poignee)
                        .expect("curseur"),
                )
                .expect("visible")
                .1;
            assert_eq!(poignees.sous(centre), Some(poignee));
        }
        // Une fois le départ de chute déplacé hors du haut du talus, il se saisit sur le terrain
        // et son arrivée se saisit sur son trait vertical.
        let mut cas_chute = Cas::en_remblai();
        cas_chute.regler(Poignee::DepartDeChute(Cote::Droit), 4.5);
        let sujet_chute = cas_chute.sujet();
        let scene_chute =
            scene::composer(&sujet_chute, (1100.0, 360.0), &largeur_approchee).expect("place");
        let poignees_chute = Poignees {
            sujet: &sujet_chute,
            curseurs: &cas_chute.calcule.curseurs,
            cadre: &scene_chute.cadre,
            origine: Pos2::ZERO,
        };
        let pied_chute = |poignee| {
            let curseur = cas_chute
                .calcule
                .curseurs
                .iter()
                .find(|c| c.poignee == poignee);
            poignees_chute
                .pied(curseur.expect("curseur"))
                .expect("visible")
        };
        assert_eq!(
            poignees_chute.sous(pied_chute(Poignee::DepartDeChute(Cote::Droit))),
            Some(Poignee::DepartDeChute(Cote::Droit))
        );
        let arrivee = cas_chute
            .calcule
            .curseurs
            .iter()
            .find(|c| c.poignee == Poignee::ArriveeDeChute(Cote::Droit))
            .expect("arrivée de chute");
        let haut_arrivee = poignees_chute
            .haut_du_trait(arrivee)
            .expect("haut du trait");
        let milieu_y = f32::midpoint(
            haut_arrivee,
            pied_chute(Poignee::ArriveeDeChute(Cote::Droit)).1,
        );
        assert_eq!(
            poignees_chute.sous((pied_chute(Poignee::ArriveeDeChute(Cote::Droit)).0, milieu_y)),
            Some(Poignee::ArriveeDeChute(Cote::Droit))
        );
    }
}
