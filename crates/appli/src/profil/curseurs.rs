// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Curseurs des bords et des accotements sur la carte : un trait en travers de la coupe, glissé le long d'elle.

use eframe::egui::{Align2, Color32, Painter, Pos2, Ui, vec2};
use walkers::Projector;

use super::recalage::{Curseur, Poignee};
use super::saisie::{Geste, Saisie, Vue};
use super::trace::{SurLaCarte, Trace};
use crate::carte::projeter;
use crate::mesures::dessin_hauteur::{
    EPAISSEUR_CURSEUR, EPAISSEUR_CURSEUR_SURVOL, LONGUEUR_CURSEUR, POLICE_ETIQUETTE, SAISIE_PX,
    projeter_sur_segment, trait_de_curseur,
};
use crate::mesures::etiquettes::Etiquettes;

/// Couleurs communes à la carte et au graphique. Bord : celle du site (`src/style.css`).
pub const BORD: Color32 = Color32::from_rgb(0x00, 0xb8, 0xd4);
/// Jaune or, pour ne pas confondre les accotements avec la végétation.
const ACCOTEMENT: Color32 = Color32::from_rgb(0xff, 0xd7, 0x00);
/// Un clic à cette distance (points) d'un curseur est un clic raté : il ne change pas de photo.
const CLIC_RATE: f32 = 40.0;

/// Travers de la photo à l'écran.
struct Droite {
    origine: Pos2,
    /// Déplacement à l'écran pour un mètre vers la droite du profil.
    par_metre: eframe::egui::Vec2,
}

impl Droite {
    fn new(trace: &Trace, projector: &Projector) -> Option<Self> {
        /// Base assez longue pour la précision des coordonnées d'écran (m).
        const BASE: f32 = 10.0;
        let [origine, bout] = [0.0, f64::from(BASE)].map(|x| projeter(projector, trace.lieu(x)));
        let par_metre = (bout - origine) / BASE;
        (par_metre.length() > 1e-3).then_some(Self { origine, par_metre })
    }

    fn point(&self, abscisse: f64) -> Pos2 {
        self.origine + self.par_metre * abscisse as f32
    }

    fn abscisse(&self, point: Pos2) -> f64 {
        f64::from((point - self.origine).dot(self.par_metre) / self.par_metre.length_sq())
    }

    fn bouts(&self, curseur: &Curseur) -> [Pos2; 2] {
        let centre = self.point(curseur.abscisse);
        let normale = self.par_metre.rot90().normalized() * LONGUEUR_CURSEUR / 2.0;
        [centre - normale, centre + normale]
    }

    /// Curseur à portée du pointeur, le plus proche ; un bord prime sur l'accotement qui le touche.
    fn sous(&self, curseurs: &[Curseur], pointeur: Pos2, portee: f32) -> Option<Poignee> {
        curseurs
            .iter()
            .filter(|c| c.poignee.sur_la_carte())
            .map(|c| {
                let [a, b] = self.bouts(c);
                (projeter_sur_segment(pointeur, a, b).1, c.poignee)
            })
            .filter(|(distance, _)| *distance <= portee)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, poignee)| poignee)
    }
}

impl SurLaCarte<'_> {
    /// Geste sur les curseurs, à lire avant ceux de la carte. `pointeur` : sa position si la carte est dessous.
    pub fn regler(
        &self,
        ui: &Ui,
        projector: &Projector,
        pointeur: Option<Pos2>,
        saisie: &mut Saisie,
    ) -> Option<Geste> {
        let droite = Droite::new(self.trace, projector)?;
        let partout = ui.input(|i| i.pointer.latest_pos());
        saisie.avancer(
            ui,
            &Vue {
                curseurs: self.curseurs,
                dessous: pointeur.and_then(|p| droite.sous(self.curseurs, p, SAISIE_PX)),
                pointeur: partout.map(|p| droite.abscisse(p)),
                sens: f64::from(droite.par_metre.x.signum()),
            },
        )
    }

    pub fn clic_rate(&self, projector: &Projector, pointeur: Pos2) -> bool {
        Droite::new(self.trace, projector)
            .is_some_and(|d| d.sous(self.curseurs, pointeur, CLIC_RATE).is_some())
    }

    pub fn dessiner_les_curseurs(
        &self,
        peintre: &Painter,
        projector: &Projector,
        active: Option<Poignee>,
    ) {
        let Some(droite) = Droite::new(self.trace, projector) else {
            return;
        };
        for curseur in self.curseurs {
            let (couleur, finesse) = match curseur.poignee {
                Poignee::Bord(_) => (BORD, 1.0),
                Poignee::Accotement(_) => (ACCOTEMENT, 0.7),
                Poignee::DepartDeChute(_)
                | Poignee::ArriveeDeChute(_)
                | Poignee::HautDuTalus(_)
                | Poignee::PiedDuTalus(_) => continue,
            };
            let en_evidence = active == Some(curseur.poignee);
            let epaisseur = if en_evidence {
                EPAISSEUR_CURSEUR_SURVOL
            } else {
                EPAISSEUR_CURSEUR
            };
            let bouts = droite.bouts(curseur);
            trait_de_curseur(peintre, bouts, finesse * epaisseur, couleur);
            if en_evidence {
                let haut = bouts[0].y.min(bouts[1].y) - 8.0;
                let place = droite.point(curseur.abscisse);
                let place = vec2(place.x, haut).to_pos2();
                Etiquettes::default().ecrire(
                    peintre,
                    &curseur.texte,
                    POLICE_ETIQUETTE,
                    place,
                    |taille| vec![Align2::CENTER_BOTTOM.anchor_size(place, taille)],
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use coeur::profil::Cote;
    use eframe::egui::{Rect, pos2};
    use walkers::{MapMemory, MercatorProjection, lon_lat};

    use super::*;
    use crate::profil::essais::Cas;

    #[test]
    fn le_pointeur_trouve_le_curseur_et_son_abscisse() {
        let cas = Cas::en_remblai();
        let photo = cas.releve.photo.position;
        let mut memoire = MapMemory::default();
        memoire.set_zoom(20.0).expect("zoom");
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let depart = lon_lat(photo.lon, photo.lat);
        let projector = Projector::new(zone, &MercatorProjection, &memoire, depart);
        let droite = Droite::new(&cas.calcule.trace, &projector).expect("droite");
        let curseurs = &cas.calcule.curseurs;
        for curseur in curseurs.iter().filter(|c| c.poignee.sur_la_carte()) {
            let centre = droite.point(curseur.abscisse);
            assert!((droite.abscisse(centre) - curseur.abscisse).abs() < 1e-3);
            assert_eq!(
                droite.sous(curseurs, centre, SAISIE_PX),
                Some(curseur.poignee)
            );
        }
        // Route vers le nord : la droite du profil est à l'est, donc à droite de l'écran
        assert!(droite.par_metre.x > 0.0 && droite.par_metre.y.abs() < 1e-2);
        let bord = cas
            .reperes()
            .abscisse(Poignee::Bord(Cote::Droit))
            .expect("bord");
        let sur_carte = SurLaCarte {
            trace: &cas.calcule.trace,
            survol: None,
            curseurs,
        };
        let a_cote = droite.point(bord) + vec2(0.0, 45.0);
        assert!(sur_carte.clic_rate(&projector, a_cote));
        assert!(!sur_carte.clic_rate(&projector, pos2(5.0, 5.0)));
    }
}
