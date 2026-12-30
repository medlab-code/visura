// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La cote de l'objet de la page, au sol : du bord de la route à lui, et la distance que conseille l'alerte de recul.
//! Seulement quand la souris est sur l'objet ou le glisse ; jamais dans les images enregistrées.

use coeur::simulation::alertes::{Correction, Regle};
use coeur::simulation::manipulation::cote_au_bord;
use coeur::simulation::objets::{Appui, Objet};
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Shape, Stroke, Ui, vec2};
use interface::theme::{self, COULEUR_VIGILANCE, nombre};

use crate::mesures::dessin_hauteur::Cadre;
use crate::simulation::Simulation;
use crate::simulation::calcul::Calcul;
use crate::simulation::gestes::Saisi;
use crate::simulation::panneau_objet::correction_possible;

/// Abscisse (m) où l'on cote ce qui a une étendue : assez près pour se lire.
const ABSCISSE_DE_LA_COTE: f64 = 10.0;
/// Points de la cote, qui suit la courbure de la photo.
const POINTS: usize = 9;
const DEMI_BOUT: f32 = 8.0;
const HAUTEUR_DU_REPERE: f32 = 40.0;
const LISERE: Color32 = Color32::from_black_alpha(180);

/// Ce qui est coté : à cette abscisse, du décalage `bord` au décalage `objet`.
#[derive(Debug, PartialEq)]
struct Cote {
    abscisse: f64,
    bord: f64,
    objet: f64,
    texte: String,
}

fn metres(distance: f64) -> String {
    format!("{} m", nombre(distance.abs(), 2))
}

/// La cote de l'objet `rang` ; rien pour une ligne placée depuis le milieu.
fn cote(simulation: &Simulation, calcul: &Calcul, rang: usize) -> Option<Cote> {
    let objet = simulation.objets().get(rang)?.objet;
    let (premier, dernier) = calcul.etendue()?;
    let dans = |debut: Option<f64>, fin: Option<f64>| {
        ABSCISSE_DE_LA_COTE
            .min(fin.unwrap_or(dernier))
            .max(debut.unwrap_or(premier))
    };
    let (abscisse, place) = match objet {
        // Au carrefour, pas de bord auquel se coter
        Objet::Panneau(p) if p.carrefour.is_some() => return None,
        Objet::Panneau(p) => (p.abscisse, p.decalage),
        Objet::Marque(m) => (m.abscisse, m.decalage),
        Objet::Bande(b) => (dans(b.debut, b.fin), calcul.cote() * b.largeur),
        Objet::Ligne(l) if l.appui == Appui::Bord => (dans(l.debut, l.fin), l.decalage),
        Objet::Aplat(a) => (dans(a.debut, a.fin), a.decalage),
        Objet::Ligne(_) => return None,
    };
    let (bord, texte) = if let Objet::Panneau(_) = objet {
        let affichage = simulation.affichage();
        let milieu = calcul.milieu(simulation.objets(), affichage.u_cm)?;
        let (bord, distance) = cote_au_bord(place, milieu.oppose(abscisse));
        let ou = if distance < 0.0 {
            "sur la chaussée"
        } else {
            "du bord"
        };
        (bord, format!("{} {ou}", metres(distance)))
    } else {
        (0.0, format!("{} du bord", metres(place)))
    };
    Some(Cote {
        abscisse,
        bord,
        objet: place,
        texte,
    })
}

/// (décalage, texte) du repère de la distance que conseille l'alerte de recul, si elle n'est pas gardée.
fn distance_conseillee(simulation: &Simulation, rang: usize) -> Option<(f64, String)> {
    let alerte = simulation
        .alertes_a_voir(rang)
        .into_iter()
        .find(|a| matches!(a.regle, Regle::PanneauTropPres | Regle::SupportTropPres))?;
    let (Correction::Distance(distance), corrige) = correction_possible(simulation, rang, &alerte)?
    else {
        return None;
    };
    let decimales = if distance.fract() == 0.0 { 0 } else { 2 };
    let texte = format!("{} m conseillés", nombre(distance, decimales));
    Some((corrige.decalage, texte))
}

/// Les points au sol, à l'écran, à `abscisse`, du décalage `de` au décalage `a`.
fn au_sol(cadre: &Cadre, calcul: &Calcul, abscisse: f64, [de, a]: [f64; 2]) -> Option<Vec<Pos2>> {
    let decalages = |_| {
        std::array::from_fn::<f64, POINTS, _>(|i| de + (a - de) * i as f64 / (POINTS - 1) as f64)
    };
    let station = *calcul.stations(abscisse, abscisse, decalages).first()?;
    station
        .iter()
        .map(|sommet| cadre.vers_ecran(sommet.direction?))
        .collect()
}

/// L'objet à coter : celui de la page, tant que la souris est dessus ou le glisse.
fn objet_cote(simulation: &Simulation) -> Option<usize> {
    simulation
        .objet_reglable()
        .filter(|&rang| simulation.prise.saisi() == Some(Saisi::Objet(rang)))
}

pub fn dessiner(ui: &Ui, cadre: &Cadre, simulation: &Simulation, photo: &str) {
    let Some(rang) = objet_cote(simulation) else {
        return;
    };
    let Some(calcul) = simulation.calcul().filter(|c| c.entrees.photo == photo) else {
        return;
    };
    let Some(cote) = cote(simulation, calcul, rang) else {
        return;
    };
    let peintre = ui.painter_at(cadre.zone);
    if let Some(points) = au_sol(cadre, calcul, cote.abscisse, [cote.bord, cote.objet]) {
        trait_a_bouts(&peintre, &points);
        let milieu = points[POINTS / 2] - vec2(0.0, 7.0);
        etiquette(
            &peintre,
            (milieu, Align2::CENTER_BOTTOM),
            cote.texte,
            Color32::WHITE,
        );
    }
    let Some((decalage, texte)) = distance_conseillee(simulation, rang) else {
        return;
    };
    let Some(points) = au_sol(cadre, calcul, cote.abscisse, [cote.objet, decalage]) else {
        return;
    };
    let repere = points[POINTS - 1];
    let haut = repere - vec2(0.0, HAUTEUR_DU_REPERE);
    for (couleur, epaisseur) in [(LISERE, 4.0), (COULEUR_VIGILANCE, 2.5)] {
        let trait_ = Stroke::new(epaisseur, couleur);
        peintre.extend(Shape::dashed_line(&[haut, repere], trait_, 6.0, 4.0));
    }
    etiquette(
        &peintre,
        (repere + vec2(0.0, 5.0), Align2::CENTER_TOP),
        texte,
        COULEUR_VIGILANCE,
    );
}

/// Trait blanc liseré, fermé à chaque bout par un trait en travers.
fn trait_a_bouts(peintre: &Painter, points: &[Pos2]) {
    let bout = |a: Pos2, b: Pos2| {
        let travers = (b - a).normalized().rot90() * DEMI_BOUT;
        [a - travers, a + travers]
    };
    let dernier = points.len() - 1;
    let bouts = [
        bout(points[0], points[1]),
        bout(points[dernier], points[dernier - 1]),
    ];
    for (couleur, epaisseur) in [(LISERE, 5.0), (Color32::WHITE, 2.5)] {
        let trait_ = Stroke::new(epaisseur, couleur);
        peintre.add(Shape::line(points.to_vec(), trait_));
        for segment in bouts {
            peintre.line_segment(segment, trait_);
        }
    }
}

/// Texte liseré de sombre, lisible sur toute photo.
fn etiquette(
    peintre: &Painter,
    (position, ancre): (Pos2, Align2),
    texte: String,
    couleur: Color32,
) {
    let police = FontId::new(15.0, theme::famille_grasse());
    let lisere = peintre.layout_no_wrap(texte.clone(), police.clone(), LISERE);
    let texte = peintre.layout_no_wrap(texte, police, couleur);
    let zone = ancre.anchor_size(position, texte.size());
    for dx in [-1.5, 0.0, 1.5] {
        for dy in [-1.5, 0.0, 1.5] {
            peintre.galley(zone.min + vec2(dx, dy), lisere.clone(), LISERE);
        }
    }
    peintre.galley(zone.min, texte, couleur);
}

#[cfg(test)]
mod tests {
    use coeur::simulation::objets::{Ligne, Panneau};

    use coeur::simulation::direction::PanneauCompose;

    use super::*;
    use crate::simulation::dessin::objet_entoure;
    use crate::simulation::essais::scene;
    use crate::simulation::etape::Etape;
    use crate::simulation::gestes::Prise;

    #[test]
    fn la_cote_va_du_bord_a_l_objet_et_le_conseil_a_2_m() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        let Objet::Panneau(mut panneau) = simulation.objets()[0].objet else {
            panic!("un panneau");
        };
        assert_eq!(distance_conseillee(&simulation, 0), None);
        // Le bord cliqué est à droite : l'accotement est à sa droite
        panneau.decalage = 1.27;
        simulation.changer(0, Objet::Panneau(panneau));
        let calcul = simulation.calcul().expect("calcul");
        let mesuree = cote(&simulation, calcul, 0).expect("cote");
        assert_eq!((mesuree.bord, mesuree.objet), (0.0, 1.27));
        assert_eq!(mesuree.texte, "1,27 m du bord");
        let conseil = distance_conseillee(&simulation, 0);
        assert_eq!(conseil, Some((2.0, "2 m conseillés".to_owned())));
        simulation.garder(0, Regle::SupportTropPres);
        assert_eq!(distance_conseillee(&simulation, 0), None);
    }

    #[test]
    fn sans_survol_ni_cote_ni_contour_sur_l_objet_choisi() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        assert_eq!(simulation.objet_en_page(), Some(0));
        assert_eq!(
            (objet_cote(&simulation), objet_entoure(&simulation)),
            (None, None)
        );
        simulation.prise = Prise::Survol(Saisi::Objet(0));
        assert_eq!(objet_cote(&simulation), Some(0));
        assert_eq!(objet_entoure(&simulation), Some(0));
        simulation.aller_a(Etape::Presenter);
        assert_eq!(objet_entoure(&simulation), None);
    }

    #[test]
    fn un_grand_panneau_est_pose_sans_alerte() {
        let (mut simulation, _) = scene();
        simulation.ajouter_un_panneau_a_texte(&PanneauCompose::giratoire());
        let Objet::Panneau(panneau) = simulation.objets()[0].objet else {
            panic!("un panneau");
        };
        assert!(panneau.decalage.abs() > 2.0, "{}", panneau.decalage);
        assert_eq!(simulation.alertes_a_voir(0), []);
    }

    #[test]
    fn une_ligne_se_cote_depuis_le_bord() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Ligne(Ligne::default()));
        let calcul = simulation.calcul().expect("calcul");
        let mesuree = cote(&simulation, calcul, 0).expect("cote");
        assert_eq!((mesuree.abscisse, mesuree.bord), (10.0, 0.0));
        assert_eq!(mesuree.texte, "0,30 m du bord");
    }
}
