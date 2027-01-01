// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Saisie à la souris. On glisse le tracé de contrôle parallèle pour l'écarter du bord de chaussée ou l'en rapprocher (un
//! tracé qui suit le bord opposé cliqué ne se glisse pas : ses points le commandent) ; en
//! pointant l'aménagement, on glisse aussi une ligne ou un aplat (décalage), la ligne d'une bande (largeur). Un panneau se saisit par sa silhouette (dessin ou mât), une marque par son dessin : au clic gauche l'objet avance ou recule, au clic droit il s'écarte de la chaussée ou s'en rapproche ; sa hauteur et sa rotation se règlent dans sa page. Échap pendant qu'on tient un objet défait le geste. Dans les pointages à points, on glisse aussi une pastille de la liste en cours, et le contour en tirets de la source d'un tampon. Pas de tracé pendant le
//! calage : les clics près de lui désignent alors des traits.

use coeur::hauteur::Direction;
use coeur::simulation::objets::{Appui, LARGEUR_LIGNE_DE_BANDE_U, Objet, largeur_de_ligne};
use coeur::simulation::panneau::Glissement;
use coeur::simulation::tampon::{DECALAGE_CAP_MAX, DECALAGE_ELEVATION_MAX, SourceDuTampon};
use eframe::egui::{CursorIcon, Key, Modifiers, Pos2, Ui};

use crate::mesures::dessin_hauteur::{Cadre, SAISIE_PX, projeter_sur_segment};
use crate::simulation::calcul::Calcul;
use crate::simulation::dessin::contour_de_la_source;
use crate::simulation::formes::forme;
use crate::simulation::signaux::{Importes, distance_du_pied};
use crate::simulation::toucher::{pres_du_bord, touche};
use crate::simulation::{DECALAGE_MAX, Pointage, Simulation};

/// Bornes (m) de la largeur d'une bande cyclable : choix de Visura.
pub const LARGEURS_DE_BANDE: [f64; 2] = [0.5, 4.0];
/// Rayon (points d'écran) de la prise d'une pastille : choix de Visura.
const PRISE_D_UN_POINT: f32 = 10.0;

/// Ce que la souris saisit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saisi {
    Controle,
    /// Rang de l'objet sur la photo.
    Objet(usize),
    /// Rang du point dans la liste en cours.
    Point(usize),
    /// Le contour de la source du tampon choisi.
    Source,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Prise {
    #[default]
    Aucune,
    /// Le pointeur est dessus.
    Survol(Saisi),
    /// Le bouton le tient : écart entre les valeurs et ce que montre le pointeur à la saisie, pour qu'il ne saute pas ;
    /// `depart` : l'objet tel qu'on l'a pris, que rend Échap ; `droit` : c'est le bouton droit.
    Tenue {
        saisi: Saisi,
        ecart: [f64; 2],
        depart: Option<Objet>,
        droit: bool,
    },
    /// Geste défait par Échap, le bouton encore enfoncé : la vue ne doit pas tourner.
    Abandonnee,
}

impl Prise {
    pub fn saisi(self) -> Option<Saisi> {
        match self {
            Self::Aucune | Self::Abandonnee => None,
            Self::Survol(saisi) | Self::Tenue { saisi, .. } => Some(saisi),
        }
    }
}

/// Lit le pointeur : saisit, glisse et lâche. Vrai si le pointeur sert ici pendant cette image (la visionneuse ne tourne
/// pas et n'ajoute pas de point). `sur_la_photo` : le pointeur est sur la photo, sans rien par-dessus.
pub fn saisir(
    ui: &Ui,
    cadre: Option<&Cadre>,
    sur_la_photo: bool,
    simulation: &mut Simulation,
) -> bool {
    let etait_tenue = matches!(simulation.prise, Prise::Tenue { .. } | Prise::Abandonnee);
    if defaire_si_echap(ui, simulation) {
        return true;
    }
    simulation.prise = cadre
        .zip(ui.input(|i| i.pointer.latest_pos()))
        .and_then(|(cadre, point)| nouvelle_prise(ui, cadre, point, sur_la_photo, simulation))
        .unwrap_or_default();
    if let Some(saisi) = simulation.prise.saisi() {
        ui.ctx().set_cursor_icon(curseur(simulation, saisi));
    }
    // L'image où le bouton est lâché sert encore au geste : elle ne doit pas ajouter de point.
    etait_tenue || simulation.prise != Prise::Aucune
}

/// Échap pendant qu'on tient un objet le remet comme on l'a pris ; la touche est consommée. Vrai tant que le bouton
/// reste enfoncé ensuite.
fn defaire_si_echap(ui: &Ui, simulation: &mut Simulation) -> bool {
    let tenu = ui.input(|i| i.pointer.primary_down() || i.pointer.secondary_down());
    if simulation.prise == Prise::Abandonnee {
        return tenu;
    }
    let Prise::Tenue {
        saisi: Saisi::Objet(rang),
        depart: Some(depart),
        ..
    } = simulation.prise
    else {
        return false;
    };
    if !ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        return false;
    }
    simulation.changer(rang, depart);
    simulation.prise = Prise::Abandonnee;
    ui.ctx().request_repaint();
    true
}

fn curseur(simulation: &Simulation, saisi: Saisi) -> CursorIcon {
    let pose = se_pose(simulation, saisi);
    match (simulation.prise, pose) {
        (Prise::Tenue { droit: false, .. }, true) => return CursorIcon::ResizeVertical,
        (Prise::Tenue { droit: true, .. }, true) => return CursorIcon::ResizeHorizontal,
        _ => {}
    }
    match saisi {
        Saisi::Point(_) | Saisi::Source => CursorIcon::Move,
        Saisi::Objet(rang)
            if matches!(
                objet(simulation, rang),
                Some(Objet::Marque(_) | Objet::Panneau(_))
            ) =>
        {
            CursorIcon::Move
        }
        _ => CursorIcon::ResizeHorizontal,
    }
}

fn nouvelle_prise(
    ui: &Ui,
    cadre: &Cadre,
    point: Pos2,
    sur_la_photo: bool,
    simulation: &mut Simulation,
) -> Option<Prise> {
    let (appuis, tenus, glisse) = ui.input(|i| {
        (
            [i.pointer.primary_pressed(), i.pointer.secondary_pressed()],
            [i.pointer.primary_down(), i.pointer.secondary_down()],
            i.pointer.is_decidedly_dragging(),
        )
    });
    let appui = appuis[0] || appuis[1];
    // En attente du pied, rien ne se saisit : le clic est pour lui
    if simulation.attend_le_pied().is_some() {
        return None;
    }
    let direction = cadre.depuis_ecran(point);
    if let Prise::Tenue {
        saisi,
        ecart,
        droit,
        ..
    } = simulation.prise
        && tenus[usize::from(droit)]
    {
        // Au-dessus de l'horizon, rien ne bouge.
        if glisse && let Some([a, b]) = vu(simulation, saisi, direction) {
            regler(simulation, saisi, [a + ecart[0], b + ecart[1]], droit);
            ui.ctx().request_repaint();
        }
        return Some(simulation.prise);
    }
    if !sur_la_photo {
        return None;
    }
    // Un geste vif a déjà quitté l'objet à l'image de l'appui : on saisit ce qui était sous l'appui
    let origine = ui
        .input(|i| i.pointer.press_origin())
        .filter(|_| appui)
        .unwrap_or(point);
    let direction = cadre.depuis_ecran(origine);
    let saisi = sous_le_pointeur(cadre, simulation, origine)?;
    if !appui {
        return (!tenus[0] && !tenus[1]).then_some(Prise::Survol(saisi));
    }
    // Le bouton droit ne sert qu'aux panneaux et aux marques
    let droit = !appuis[0];
    let pose = se_pose(simulation, saisi);
    if droit && !pose {
        return None;
    }
    let depart = match saisi {
        Saisi::Objet(rang) => {
            simulation.choisir(rang);
            objet(simulation, rang)
        }
        _ => None,
    };
    let [a, b] = vu(simulation, saisi, direction)?;
    let [x, y] = valeur(simulation, saisi)?;
    Some(Prise::Tenue {
        saisi,
        ecart: [x - a, y - b],
        depart,
        droit,
    })
}

fn objet(simulation: &Simulation, rang: usize) -> Option<Objet> {
    simulation.objets().get(rang).map(|pose| pose.objet)
}

/// Les valeurs de ce qui est saisi : cap et élévation (ou leurs décalages), décalage ou largeur.
fn valeur(simulation: &Simulation, saisi: Saisi) -> Option<[f64; 2]> {
    let rang = match saisi {
        Saisi::Point(rang) => {
            let point = *simulation.points_en_cours().get(rang)?;
            return Some([point.cap, point.elevation]);
        }
        Saisi::Controle => return Some([simulation.calcul()?.traces.decalage, 0.0]),
        Saisi::Source => {
            let tamponne = simulation.calcul()?.tamponne(simulation.tampon_choisi()?)?;
            return tamponne.decalage;
        }
        Saisi::Objet(rang) => rang,
    };
    Some(match objet(simulation, rang)? {
        Objet::Bande(bande) => [bande.largeur, 0.0],
        Objet::Ligne(ligne) => [ligne.decalage, 0.0],
        Objet::Aplat(aplat) => [aplat.decalage, 0.0],
        Objet::Marque(marque) => {
            let centre = simulation.direction_de_la_marque(&marque)?;
            [centre.cap, centre.elevation]
        }
        // La direction du pied : la souris saisit la silhouette, le pied suit
        Objet::Panneau(_) => {
            let pied = simulation.pied_du_panneau(rang)?;
            [pied.cap, pied.elevation]
        }
    })
}

/// Les mêmes valeurs, lues sous le pointeur : dans la direction qu'il montre ou au point du sol qu'on y voit.
fn vu(simulation: &Simulation, saisi: Saisi, direction: Direction) -> Option<[f64; 2]> {
    let en_direction = match saisi {
        Saisi::Point(_) | Saisi::Source => true,
        Saisi::Objet(_) => se_pose(simulation, saisi),
        Saisi::Controle => false,
    };
    if en_direction {
        return Some([direction.cap, direction.elevation]);
    }
    let calcul = simulation.calcul()?;
    let (abscisse, decalage) = calcul.place_vue(direction)?;
    let Saisi::Objet(rang) = saisi else {
        return Some([decalage, 0.0]);
    };
    Some(match objet(simulation, rang)? {
        Objet::Bande(_) => {
            let ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, simulation.affichage().u_cm);
            [calcul.cote() * decalage - ligne / 2.0, 0.0]
        }
        Objet::Ligne(ligne) if ligne.appui == Appui::Milieu => {
            let milieu = calcul.milieu(simulation.objets(), simulation.affichage().u_cm)?;
            [decalage - milieu.a(abscisse), 0.0]
        }
        Objet::Ligne(_) | Objet::Aplat(_) => [decalage, 0.0],
        Objet::Marque(_) | Objet::Panneau(_) => return None,
    })
}

fn au_centimetre(valeur: f64) -> f64 {
    (valeur * 100.0).round() / 100.0
}

fn regler(simulation: &mut Simulation, saisi: Saisi, valeurs: [f64; 2], droit: bool) {
    if let Saisi::Point(rang) = saisi {
        let [cap, elevation] = valeurs;
        let cap = cap.rem_euclid(360.0);
        simulation.deplacer_le_point(rang, Direction { cap, elevation });
        return;
    }
    if saisi == Saisi::Source {
        deplacer_la_source(simulation, valeurs);
        return;
    }
    if let Saisi::Objet(rang) = saisi
        && se_pose(simulation, saisi)
    {
        deplacer_l_objet_pose(simulation, rang, valeurs, droit);
        return;
    }
    let valeur = au_centimetre(valeurs[0]);
    let Saisi::Objet(rang) = saisi else {
        simulation.regler_le_decalage(valeur);
        return;
    };
    let Some(mut objet) = objet(simulation, rang) else {
        return;
    };
    let decalage = valeur.clamp(-DECALAGE_MAX, DECALAGE_MAX);
    match &mut objet {
        Objet::Bande(bande) => {
            bande.largeur = valeur.clamp(LARGEURS_DE_BANDE[0], LARGEURS_DE_BANDE[1]);
        }
        Objet::Ligne(ligne) => ligne.decalage = decalage,
        Objet::Aplat(aplat) => aplat.decalage = decalage,
        Objet::Panneau(_) | Objet::Marque(_) => return,
    }
    simulation.changer(rang, objet);
}

/// Impose au tampon choisi ce décalage (cap, élévation) : le glissement peut franchir le nord.
fn deplacer_la_source(simulation: &mut Simulation, [cap, elevation]: [f64; 2]) {
    let Some(rang) = simulation.tampon_choisi() else {
        return;
    };
    let cap = (cap + 180.0).rem_euclid(360.0) - 180.0;
    let source = SourceDuTampon::Decalage {
        cap: au_centimetre(cap.clamp(-DECALAGE_CAP_MAX, DECALAGE_CAP_MAX)),
        elevation: au_centimetre(elevation.clamp(-DECALAGE_ELEVATION_MAX, DECALAGE_ELEVATION_MAX)),
    };
    simulation.regler_la_source(rang, source);
}

/// Un panneau ou une marque au sol : le bouton gauche le glisse le long de la route, le droit en travers.
fn se_pose(simulation: &Simulation, saisi: Saisi) -> bool {
    matches!(saisi, Saisi::Objet(rang)
        if matches!(objet(simulation, rang), Some(Objet::Panneau(_) | Objet::Marque(_))))
}

/// Mène le panneau ou la marque au plus près de la direction (cap, élévation) : le long de la route, ou en travers d'elle
/// si `droit`.
fn deplacer_l_objet_pose(
    simulation: &mut Simulation,
    rang: usize,
    [cap, elevation]: [f64; 2],
    droit: bool,
) {
    let direction = Direction {
        cap: cap.rem_euclid(360.0),
        elevation,
    };
    let glissement = if droit {
        Glissement::EnTravers
    } else {
        Glissement::EnLong
    };
    if let Some(objet) = simulation.place_glissee(rang, direction, glissement) {
        simulation.changer(rang, objet);
    }
}

/// Ce qui est à portée de saisie de `point` : les pastilles et les objets d'abord, puis le tracé de contrôle.
fn sous_le_pointeur(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> Option<Saisi> {
    if let Some(rang) = point_sous(cadre, simulation, point) {
        return Some(Saisi::Point(rang));
    }
    if simulation.pointage() == Pointage::Traits {
        return None;
    }
    if simulation.pointage() == Pointage::Objets
        && let Some(rang) = objet_sous(cadre, simulation, point)
    {
        return Some(Saisi::Objet(rang));
    }
    let calcul = simulation.calcul()?;
    if simulation.pointage() == Pointage::Tampons && sur_la_source(cadre, simulation, point) {
        return Some(Saisi::Source);
    }
    (trace_glissable(simulation) && sur_le_trace(cadre, calcul, point)).then_some(Saisi::Controle)
}

/// `point` est à portée de saisie du contour en tirets ; son intérieur reste libre pour les clics.
fn sur_la_source(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> bool {
    let contour = simulation
        .calcul()
        .filter(|_| simulation.outils_montres())
        .and_then(|calcul| contour_de_la_source(simulation, calcul));
    contour.is_some_and(|contour| {
        let points: Vec<Pos2> = contour
            .iter()
            .filter_map(|&d| cadre.vers_ecran(d))
            .collect();
        pres_du_bord(&points, point)
    })
}

/// La pastille de la liste en cours la plus proche de `point`, à portée de saisie ; repères montrés seulement.
fn point_sous(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> Option<usize> {
    if !simulation.outils_montres() {
        return None;
    }
    simulation
        .points_en_cours()
        .iter()
        .enumerate()
        .filter_map(|(rang, &d)| Some((rang, cadre.vers_ecran(d)?.distance(point))))
        .filter(|&(_, distance)| distance <= PRISE_D_UN_POINT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(rang, _)| rang)
}

/// Le tracé de contrôle se glisse : montré, parallèle, et pas en train de pointer le bord opposé (on clique dessus).
fn trace_glissable(simulation: &Simulation) -> bool {
    simulation.reperes_de_la_route()
        && simulation.pointage() != Pointage::BordOppose
        && !simulation.bord_oppose_clique()
}

/// L'objet visible sous `point` : celui qui est choisi, sinon les panneaux du plus proche au plus loin, puis les
/// marques avant les lignes et les bandes, les derniers posés d'abord. Les aplats, dessous, viennent en dernier, même
/// choisis.
fn objet_sous(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> Option<usize> {
    let affichage = simulation.affichage();
    let calcul = simulation.calcul()?;
    if !affichage.projet_visible {
        return None;
    }
    let objets = simulation.objets();
    let milieu = calcul.milieu(objets, affichage.u_cm);
    let marque = |rang: &usize| matches!(objets[*rang].objet, Objet::Marque(_));
    let rangs = (0..objets.len()).rev();
    let mut panneaux: Vec<(f64, usize)> = objets
        .iter()
        .enumerate()
        .filter_map(|(rang, pose)| match pose.objet {
            Objet::Panneau(p) => Some((distance_du_pied(calcul, &p), rang)),
            _ => None,
        })
        .collect();
    panneaux.sort_by(|a, b| a.0.total_cmp(&b.0));
    let panneau = |rang: &usize| matches!(objets[*rang].objet, Objet::Panneau(_));
    let dimensions = simulation.dimensions_importees();
    let cartouches = simulation.cartouches_importes();
    let supports = simulation.supports_importes();
    let importes = Importes {
        dimensions: &dimensions,
        cartouches: &cartouches,
        supports: &supports,
    };
    let aplat = |rang: &usize| matches!(objets[*rang].objet, Objet::Aplat(_));
    let choisi = simulation.choisi();
    let ordre = choisi
        .into_iter()
        .filter(|rang| !aplat(rang))
        .chain(panneaux.into_iter().map(|(_, rang)| rang))
        .chain(rangs.clone().filter(marque))
        .chain(
            rangs
                .clone()
                .filter(|rang| !marque(rang) && !panneau(rang) && !aplat(rang)),
        )
        .chain(choisi.into_iter().filter(aplat))
        .chain(rangs.filter(aplat));
    ordre.into_iter().find(|&rang| {
        objets[rang].visible
            && forme(
                calcul,
                &objets[rang].objet,
                milieu.as_ref(),
                affichage.u_cm,
                importes,
            )
            .is_some_and(|forme| touche(cadre, &forme, point))
    })
}

/// Le tracé de contrôle est à portée de saisie de `point`.
fn sur_le_trace(cadre: &Cadre, calcul: &Calcul, point: Pos2) -> bool {
    let a_l_ecran = |rang: usize| cadre.vers_ecran(calcul.traces.controle[rang].direction?);
    (1..calcul.traces.controle.len()).any(|i| {
        a_l_ecran(i - 1)
            .zip(a_l_ecran(i))
            .is_some_and(|(a, b)| projeter_sur_segment(point, a, b).1 <= SAISIE_PX)
    })
}

#[cfg(test)]
mod tests {
    use coeur::simulation::objets::{Marque, Panneau};
    use coeur::vue::Vue;
    use eframe::egui::{Context, Event, PointerButton, RawInput, Rect, Vec2, pos2, vec2};

    use super::*;
    use crate::simulation::essais::scene;
    use crate::simulation::etape::Etape;

    /// Un cadre centré sur `direction`.
    fn cadre_sur(direction: Direction) -> Cadre {
        Cadre {
            cap_mesure: direction.cap,
            vue: Vue {
                lacet: 0.0,
                tangage: direction.elevation.to_radians(),
                champ_vertical: 0.9,
                roulis: 0.0,
            },
            zone: Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0)),
            rapport: 800.0 / 600.0,
        }
    }

    fn saisi_au_droit_de(simulation: &Simulation, direction: Direction) -> Option<Saisi> {
        let cadre = cadre_sur(direction);
        let point = cadre.vers_ecran(direction).expect("à l'écran");
        sous_le_pointeur(&cadre, simulation, point)
    }

    #[test]
    fn reperes_caches_un_point_se_saisit_et_le_trace_non() {
        let (mut simulation, photo) = scene();
        let controle = simulation.calcul().expect("calcul").traces.controle.clone();
        let sur_le_controle = controle[controle.len() / 2].direction.expect("visible");
        let point = Direction {
            cap: 40.0,
            elevation: -20.0,
        };
        simulation.aller_a(Etape::Retoucher);
        simulation.choisir_le_pointage(Pointage::Effacements);
        simulation.pointer(&photo.id, point);
        assert!(!simulation.reperes_de_la_route());
        assert_eq!(saisi_au_droit_de(&simulation, point), Some(Saisi::Point(0)));
        assert_eq!(saisi_au_droit_de(&simulation, sur_le_controle), None);
        simulation.basculer_les_reperes();
        assert_eq!(
            saisi_au_droit_de(&simulation, sur_le_controle),
            Some(Saisi::Controle)
        );
    }

    /// Une image où le pointeur est en `point`, un bouton changé si `bouton` le dit.
    fn image(
        contexte: &Context,
        simulation: &mut Simulation,
        cadre: &Cadre,
        point: Pos2,
        bouton: Option<(PointerButton, bool)>,
    ) {
        let mut events = vec![Event::PointerMoved(point)];
        events.extend(bouton.map(|(button, pressed)| Event::PointerButton {
            pos: point,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }));
        let entree = RawInput {
            events,
            screen_rect: Some(cadre.zone),
            ..RawInput::default()
        };
        contexte
            .run_ui(entree, |ui| {
                saisir(ui, Some(cadre), true, simulation);
            })
            .textures_delta
            .clear();
    }

    /// L'objet avant et après un glissement de `trajet` points, pris `au_dessus` de son point au sol.
    fn glisser(pose: Objet, au_dessus: f32, bouton: PointerButton, trajet: Vec2) -> [Objet; 2] {
        let (mut simulation, _) = scene();
        simulation.ajouter(pose);
        let [cap, elevation] = valeur(&simulation, Saisi::Objet(0)).expect("visible");
        let cadre = cadre_sur(Direction { cap, elevation });
        let prise = cadre.zone.center() - vec2(0.0, au_dessus);
        assert_eq!(
            sous_le_pointeur(&cadre, &simulation, prise),
            Some(Saisi::Objet(0))
        );
        let depart = objet(&simulation, 0).expect("objet");
        let contexte = Context::default();
        let mut image = |point, change| image(&contexte, &mut simulation, &cadre, point, change);
        image(prise, None);
        image(prise, Some((bouton, true)));
        image(prise + trajet, None);
        image(prise + trajet, Some((bouton, false)));
        [depart, objet(&simulation, 0).expect("objet")]
    }

    /// Le même objet à cette place : (abscisse, décalage).
    fn place(objet: &mut Objet) -> (&mut f64, &mut f64) {
        match objet {
            Objet::Panneau(p) => (&mut p.abscisse, &mut p.decalage),
            Objet::Marque(m) => (&mut m.abscisse, &mut m.decalage),
            autre => panic!("{autre:?}"),
        }
    }

    /// Un panneau pris par son mât, une marque par son dessin.
    fn a_glisser() -> [(Objet, f32); 2] {
        [
            (Objet::Panneau(Panneau::default()), 12.0),
            (Objet::Marque(Marque::default()), 0.0),
        ]
    }

    #[test]
    fn au_clic_gauche_un_objet_pose_ne_bouge_que_le_long_de_la_route() {
        for (pose, au_dessus) in a_glisser() {
            for (trajet, sens) in [(vec2(0.0, -15.0), 1.0), (vec2(0.0, 40.0), -1.0)] {
                let [mut depart, mut fin] =
                    glisser(pose, au_dessus, PointerButton::Primary, trajet);
                let arrivee = *place(&mut fin).0;
                let trajet = arrivee - *place(&mut depart).0;
                assert!(trajet * sens > 0.3, "{pose:?} : {trajet}");
                *place(&mut depart).0 = arrivee;
                assert_eq!(fin, depart);
            }
        }
    }

    #[test]
    fn au_clic_droit_un_objet_pose_ne_bouge_qu_en_travers() {
        for (pose, au_dessus) in a_glisser() {
            for (trajet, sens) in [(vec2(60.0, 5.0), 1.0), (vec2(-20.0, -5.0), -1.0)] {
                let [mut depart, mut fin] =
                    glisser(pose, au_dessus, PointerButton::Secondary, trajet);
                let arrivee = *place(&mut fin).1;
                let trajet = arrivee - *place(&mut depart).1;
                assert!(trajet * sens > 0.1, "{pose:?} : {trajet}");
                *place(&mut depart).1 = arrivee;
                assert_eq!(fin, depart);
            }
        }
    }

    #[test]
    fn supprimer_l_objet_tenu_ne_deplace_pas_celui_qui_prend_son_rang() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Marque(Marque::default()));
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        let suivant = objet(&simulation, 1).expect("objet");
        let [cap, elevation] = valeur(&simulation, Saisi::Objet(0)).expect("visible");
        let cadre = cadre_sur(Direction { cap, elevation });
        let prise = cadre.zone.center();
        let contexte = Context::default();
        let enfonce = Some((PointerButton::Primary, true));
        image(&contexte, &mut simulation, &cadre, prise, None);
        image(&contexte, &mut simulation, &cadre, prise, enfonce);
        assert!(matches!(simulation.prise, Prise::Tenue { .. }));
        simulation.supprimer(0);
        let plus_loin = prise - vec2(0.0, 15.0);
        image(&contexte, &mut simulation, &cadre, plus_loin, None);
        assert_eq!(objet(&simulation, 0), Some(suivant));
        // Le bouton lâché, les gestes reprennent
        let lache = Some((PointerButton::Primary, false));
        image(&contexte, &mut simulation, &cadre, plus_loin, lache);
        assert_ne!(simulation.prise, Prise::Abandonnee);
    }
}
