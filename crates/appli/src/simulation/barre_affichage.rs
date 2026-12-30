// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La barre à côté de la barre de lecture. « Repères » (bouton à bascule ou touche R) montre ou cache les bords et les
//! distances. Aux étapes « Retoucher » et « Aménager », « Voir l'avant » : tant que le bouton ou la touche est tenu, la
//! photo d'origine ; relâché, le projet. Rien n'est changé au projet.

use eframe::egui::{
    Align2, CursorIcon, Event, FontId, Id, Key, Popup, Rect, Response, Sense, Ui, pos2, vec2,
};

use crate::barre_sombre::{self, COTE_ICONE, ESPACE, REMBOURRAGE};
use crate::icones::Icone;
use crate::photo::commandes_photo::largeur_occupee;
use crate::simulation::Simulation;
use crate::simulation::etape::Etape;

const TOUCHE_AVANT: Key = Key::A;
const TOUCHE_REPERES: Key = Key::R;
const INFOBULLE_AVANT: &str = "Tenir enfoncé (ou la touche A) pour voir la photo d'origine";
const INFOBULLE_REPERES: &str = "Afficher ou cacher les bords et les distances (touche R)";
/// Largeurs (points) des boutons, texte et icône compris.
const LARGEUR_REPERES: f32 = 100.0;
const LARGEUR_AVANT: f32 = 128.0;

/// Place du fond de la barre, avec « Voir l'avant » ou non : à droite de la barre de lecture `barre`, sinon à sa gauche,
/// sinon au-dessus d'elle, sans sortir de la zone.
pub fn place(zone: Rect, barre: Rect, avec_l_avant: bool) -> Rect {
    let avant = if avec_l_avant {
        ESPACE + LARGEUR_AVANT
    } else {
        0.0
    };
    let taille = vec2(LARGEUR_REPERES + avant + 2.0 * REMBOURRAGE, barre.height());
    let a_droite = barre.right() + 3.0 * ESPACE;
    let a_gauche = barre.left() - 3.0 * ESPACE - taille.x;
    let limite = zone.right() - largeur_occupee();
    let coin = if a_droite + taille.x <= limite {
        pos2(a_droite, barre.top())
    } else if a_gauche >= zone.left() {
        pos2(a_gauche, barre.top())
    } else {
        let x = barre.left().min(limite - taille.x).max(zone.left());
        pos2(x, barre.top() - ESPACE - taille.y)
    };
    Rect::from_min_size(coin, taille)
}

impl Simulation {
    /// L'étape a de quoi comparer sans le volet.
    pub fn peut_voir_l_avant(&self) -> bool {
        matches!(self.etape(), Etape::Retoucher | Etape::Amenager)
    }

    pub fn avant_tenu(&self) -> bool {
        self.avant_tenu
    }

    /// Vrai si cela change ce qui se voit.
    pub fn tenir_l_avant(&mut self, tenu: bool) -> bool {
        std::mem::replace(&mut self.avant_tenu, tenu) != tenu
    }
}

/// La barre dans `fond` ; vrai tant que « Voir l'avant », ou sa touche, est tenu. `saisie` : un champ, un menu ou une
/// fenêtre a le clavier.
pub fn afficher(ui: &Ui, fond: Rect, simulation: &mut Simulation, saisie: bool) -> bool {
    barre_sombre::fond(ui.painter(), fond);
    let libre = !saisie
        && !simulation.catalogue_ouvert()
        && !ui.ctx().text_edit_focused()
        && !Popup::is_any_open(ui.ctx());
    let mut reste = fond.shrink(REMBOURRAGE);
    let reperes = Rect::from_min_size(reste.min, vec2(LARGEUR_REPERES, reste.height()));
    bouton_des_reperes(ui, reperes, simulation, libre);
    if !simulation.peut_voir_l_avant() {
        return false;
    }
    reste.min.x = reperes.right() + ESPACE;
    bouton_de_l_avant(ui, reste, libre)
}

fn bouton_des_reperes(ui: &Ui, place: Rect, simulation: &mut Simulation, libre: bool) {
    let reponse = interaction(ui, place, "simulation : repères", INFOBULLE_REPERES);
    // Un appui, une bascule : la répétition d'une touche tenue ne compte pas
    let appuyee = libre
        && ui.input(|i| {
            i.events.iter().any(|evenement| {
                matches!(evenement, Event::Key { key: TOUCHE_REPERES, pressed: true, repeat: false, modifiers, .. }
                    if !modifiers.any())
            })
        });
    if appuyee || reponse.clicked() {
        simulation.basculer_les_reperes();
        ui.ctx().request_repaint();
    }
    let allume = simulation.reperes_de_la_route();
    dessiner_le_bouton(ui, place, &reponse, allume, Icone::Mesures, "Repères");
}

fn bouton_de_l_avant(ui: &Ui, place: Rect, libre: bool) -> bool {
    let reponse = interaction(ui, place, "simulation : voir l'avant", INFOBULLE_AVANT);
    let touche = libre && ui.input(|i| !i.modifiers.any() && i.key_down(TOUCHE_AVANT));
    let tenu = touche || reponse.is_pointer_button_down_on();
    dessiner_le_bouton(ui, place, &reponse, tenu, Icone::Oeil, "Voir l'avant");
    tenu
}

fn interaction(ui: &Ui, place: Rect, nom: &str, infobulle: &str) -> Response {
    let reponse = ui
        .interact(place, Id::unique(nom), Sense::click_and_drag())
        .on_hover_text(infobulle);
    if reponse.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    reponse
}

fn dessiner_le_bouton(
    ui: &Ui,
    place: Rect,
    reponse: &Response,
    allume: bool,
    icone: Icone,
    libelle: &str,
) {
    let peintre = ui.painter();
    barre_sombre::fond_du_bouton(peintre, place, allume, reponse.hovered());
    let blanc = barre_sombre::encre(true);
    let cote = Rect::from_min_size(place.min, vec2(COTE_ICONE + 10.0, place.height()));
    icone.dessiner_a_la_taille(ui, cote, blanc, COTE_ICONE);
    peintre.text(
        pos2(cote.right() + 2.0, place.center().y),
        Align2::LEFT_CENTER,
        libelle,
        FontId::proportional(14.0),
        blanc,
    );
}

#[cfg(test)]
mod tests {
    use coeur::simulation::objets::{BandeCyclable, Objet};

    use super::*;
    use crate::simulation::essais::scene;

    #[test]
    fn tenu_il_montre_la_photo_d_origine_sans_changer_le_projet() {
        let (mut simulation, photo) = scene();
        simulation.ajouter(Objet::Bande(BandeCyclable::default()));
        simulation.partir_de_l_etat_present();
        assert!(simulation.peint(&photo.id));
        assert!(simulation.tenir_l_avant(true));
        assert!(!simulation.peint(&photo.id));
        assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
        assert!(simulation.affichage().projet_visible && simulation.objet_reglable().is_none());
        assert!(simulation.tenir_l_avant(false));
        assert!(simulation.peint(&photo.id));
    }

    #[test]
    fn la_barre_se_range_a_cote_de_la_barre_de_lecture() {
        let zone = Rect::from_min_size(pos2(0.0, 0.0), vec2(1366.0, 700.0));
        let barre = Rect::from_min_size(pos2(600.0, 640.0), vec2(160.0, 44.0));
        assert!(place(zone, barre, true).left() > barre.right());
        let etroite = Rect::from_min_size(pos2(0.0, 0.0), vec2(880.0, 700.0));
        assert!(place(etroite, barre, true).right() < barre.left());
        // Ni à droite ni à gauche : au-dessus, sans sortir de la zone
        let tres_etroite = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 700.0));
        let centree = Rect::from_min_size(pos2(70.0, 640.0), vec2(160.0, 44.0));
        let au_dessus = place(tres_etroite, centree, true);
        assert!(au_dessus.bottom() < centree.top());
        assert!(au_dessus.left() >= tres_etroite.left());
    }

    #[test]
    fn a_caler_la_barre_n_a_pas_voir_l_avant() {
        let (mut simulation, _) = scene();
        simulation.aller_a(Etape::Caler);
        assert!(!simulation.peut_voir_l_avant());
        let zone = Rect::from_min_size(pos2(0.0, 0.0), vec2(1366.0, 700.0));
        let barre = Rect::from_min_size(pos2(600.0, 640.0), vec2(160.0, 44.0));
        let seule = place(zone, barre, false);
        assert_eq!(seule.width(), LARGEUR_REPERES + 2.0 * REMBOURRAGE);
        assert!(seule.width() < place(zone, barre, true).width());
    }
}
