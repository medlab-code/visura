// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barre d'outils posée en haut de la photo, sans réserver de hauteur : à gauche les mesures de largeur et de hauteur,
//! le profil en travers, la vue du dessus, puis annuler, refaire et tout effacer (avec diviseurs verticaux), au centre
//! un message d'une ligne (consigne de mesure, haute définition en cours), à droite la luminosité et le contraste, la
//! capture et le plein écran. Même style que la grille de commandes ; les icônes sont dessinées au pinceau.
//! Dessin et clics seulement : l'état est dans `visionneuse` et `mesure_hauteur`.

use std::f32::consts::FRAC_PI_4;
use std::sync::Arc;

use eframe::egui::{
    Color32, Context, CursorIcon, FontId, Galley, Id, Key, Modifiers, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::commandes_photo::{RAYON_COINS, arc, dessiner_coins, pointe, zone_assez_grande};

/// Côté d'un bouton carré, en points.
const COTE: f32 = 32.0;
const ESPACE: f32 = 4.0;
const ECART_SEPARATEUR: f32 = 10.0;
const REMBOURRAGE: f32 = 6.0;
/// Marge entre la barre et le bord de la photo.
const MARGE: f32 = 12.0;
/// Boutons du groupe de gauche.
const BOUTONS_GAUCHE: [Demande; 7] = [
    Demande::Largeur,
    Demande::Hauteur,
    Demande::Profil,
    Demande::VueDuDessus,
    Demande::Annuler,
    Demande::Refaire,
    Demande::ToutEffacer,
];
/// Indices dans `BOUTONS_GAUCHE` suivis d'un diviseur vertical.
const SEPARATEURS_GAUCHE: [usize; 3] = [1, 3, 5];
/// Boutons du groupe de droite.
const BOUTONS_DROITE: [Demande; 3] = [Demande::Image, Demande::Capture, Demande::PleinEcran];
/// Écart minimal entre le message et les groupes de boutons (valeur de départ, à ajuster à l'essai).
const ECART_MESSAGE: f32 = 12.0;
/// Largeur du message sous laquelle on ne l'affiche pas (valeur de départ, à ajuster à l'essai).
const LARGEUR_MESSAGE_MIN: f32 = 120.0;
/// Fond de la pastille de la carte : celui de ses outils de mesure (`barre_outils_carte`).
const FOND_EN_LIGNE: Color32 = Color32::from_rgb(52, 53, 57);
const BLEU_ACTIF: Color32 = Color32::from_rgba_premultiplied(34, 76, 144, 150);

/// Ce que l'utilisateur demande par la barre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Demande {
    /// Active ou arrête la mesure de hauteur.
    Hauteur,
    /// Active ou arrête la mesure de largeur.
    Largeur,
    Annuler,
    Refaire,
    ToutEffacer,
    /// Ouvre ou ferme le profil en travers.
    Profil,
    /// Allume ou éteint la vue du dessus.
    VueDuDessus,
    /// Ouvre ou ferme le panneau de luminosité et de contraste.
    Image,
    /// Ouvre ou ferme le menu des captures.
    Capture,
    PleinEcran,
}

/// Ce que la barre a besoin de savoir.
#[derive(Default)]
pub struct Etat<'a> {
    /// La mesure de hauteur est possible (photo à 360° munie de son cap).
    pub hauteur_possible: bool,
    pub hauteur_active: bool,
    /// La mesure de largeur est possible (photo à 360° munie de son cap).
    pub largeur_possible: bool,
    pub largeur_active: bool,
    pub peut_annuler: bool,
    pub peut_refaire: bool,
    pub peut_tout_effacer: bool,
    /// Une photo est affichée : son profil en travers peut être lu ; et la fenêtre du profil est ouverte.
    pub profil_possible: bool,
    pub profil_ouvert: bool,
    /// La vue du dessus est possible (photo à 360° munie de son cap), et allumée.
    pub dessus_possible: bool,
    pub dessus_allume: bool,
    /// La luminosité ou le contraste diffère de 100 %.
    pub image_modifiee: bool,
    /// Une photo est affichée : on peut la capturer.
    pub capture_possible: bool,
    pub plein_ecran: bool,
    /// Message d'une ligne au centre, s'il y en a un.
    pub message: Option<&'a str>,
}

impl Etat<'_> {
    /// Le bouton peut-il agir, et sinon, pourquoi ; sinon, son infobulle.
    fn aide(&self, demande: Demande) -> Result<&'static str, &'static str> {
        match demande {
            Demande::Hauteur if !self.hauteur_possible => {
                Err("La mesure de hauteur demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::Hauteur if self.hauteur_active => {
                Ok("Arrêter la mesure de hauteur (les mesures faites restent affichées)")
            }
            Demande::Hauteur => {
                Ok("Mesurer la hauteur d'un objet : cliquez à son pied depuis deux photos")
            }
            Demande::Largeur if !self.largeur_possible => {
                Err("La mesure de largeur demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::Largeur if self.largeur_active => {
                Ok("Arrêter la mesure de largeur (les largeurs faites restent affichées)")
            }
            Demande::Largeur => Ok(
                "Mesurer la largeur de la route : réglez les deux bords sur la droite posée au sol",
            ),
            Demande::Annuler if !self.peut_annuler => Err("Rien à annuler"),
            Demande::Annuler => Ok("Annuler (Ctrl+Z)"),
            Demande::Refaire if !self.peut_refaire => Err("Rien à refaire"),
            Demande::Refaire => Ok("Refaire (Ctrl+Y)"),
            Demande::ToutEffacer if !self.peut_tout_effacer => Err("Aucune mesure à effacer"),
            Demande::ToutEffacer => Ok("Tout effacer (annulable)"),
            Demande::Profil if !self.profil_possible => {
                Err("Le profil en travers demande une photo : ouvrez-en une")
            }
            Demande::Profil if self.profil_ouvert => Ok("Fermer le profil en travers"),
            Demande::Profil => {
                Ok("Profil en travers : chute, talus et dévers de la route sous la photo")
            }
            Demande::VueDuDessus if !self.dessus_possible => {
                Err("La vue du dessus demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::VueDuDessus if self.dessus_allume => Ok("Éteindre la vue du dessus"),
            Demande::VueDuDessus => {
                Ok("Vue du dessus : le sol autour de la photo, posé sur la carte")
            }
            Demande::Image if self.image_modifiee => {
                Ok("Luminosité et contraste de la photo (modifiés)")
            }
            Demande::Image => Ok("Luminosité et contraste de la photo"),
            Demande::Capture if !self.capture_possible => Err("Aucune photo à capturer"),
            Demande::Capture => Ok("Capturer la photo (image PNG et presse-papiers)"),
            Demande::PleinEcran if self.plein_ecran => Ok("Quitter le plein écran (Échap)"),
            Demande::PleinEcran => Ok("Plein écran (F11)"),
        }
    }
}

/// Emplacement des groupes (fonds), de chaque bouton et des diviseurs verticaux.
struct Disposition {
    groupes: Vec<Rect>,
    boutons: Vec<(Demande, Rect)>,
    separateurs: Vec<f32>,
    /// Largeur à laisser de chaque côté du centre pour le message, mesurée depuis le bord de la zone.
    reserve_message: f32,
}

/// Rectangle du fond d'un groupe dont les boutons ont les largeurs `largeurs`, posé en `origine` (coin haut gauche).
fn groupe(origine: Pos2, largeurs: &[f32]) -> Rect {
    let somme: f32 = largeurs.iter().sum();
    let ecarts = ESPACE * (largeurs.len() as f32 - 1.0);
    Rect::from_min_size(
        origine,
        vec2(somme + ecarts + 2.0 * REMBOURRAGE, COTE + 2.0 * REMBOURRAGE),
    )
}

/// Emplacement de la barre dans la zone de la photo ; `None` si la zone est trop petite. Le groupe de droite est
/// omis quand il ne tient pas à côté de celui de gauche.
fn disposition(zone: Rect) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let haut_gauche = zone.min + vec2(MARGE, MARGE);
    let y = haut_gauche.y + REMBOURRAGE;
    let case = |x: f32| Rect::from_min_size(pos2(x, y), Vec2::splat(COTE));
    let mut x = haut_gauche.x + REMBOURRAGE;
    let mut boutons = Vec::with_capacity(BOUTONS_GAUCHE.len() + BOUTONS_DROITE.len());
    let mut separateurs = Vec::with_capacity(SEPARATEURS_GAUCHE.len());
    for (rang, demande) in BOUTONS_GAUCHE.into_iter().enumerate() {
        boutons.push((demande, case(x)));
        x += COTE;
        if rang + 1 < BOUTONS_GAUCHE.len() {
            if SEPARATEURS_GAUCHE.contains(&rang) {
                separateurs.push(x + ECART_SEPARATEUR / 2.0);
                x += ECART_SEPARATEUR;
            } else {
                x += ESPACE;
            }
        }
    }
    let gauche = Rect::from_min_size(
        haut_gauche,
        vec2(x - haut_gauche.x + REMBOURRAGE, COTE + 2.0 * REMBOURRAGE),
    );
    let mut groupes = vec![gauche];
    let pas = COTE + ESPACE;
    let largeur_droite = groupe(Pos2::ZERO, &[COTE; BOUTONS_DROITE.len()]).width();
    let droite = Rect::from_min_size(
        pos2(zone.right() - MARGE - largeur_droite, zone.top() + MARGE),
        vec2(largeur_droite, COTE + 2.0 * REMBOURRAGE),
    );
    let place = droite.left() - gauche.right();
    if place >= MARGE {
        groupes.push(droite);
        for (rang, demande) in BOUTONS_DROITE.into_iter().enumerate() {
            let x = droite.left() + REMBOURRAGE + rang as f32 * pas;
            boutons.push((demande, case(x)));
        }
    }
    let a_gauche = gauche.right() - zone.left();
    let a_droite = MARGE + largeur_droite;
    Some(Disposition {
        groupes,
        boutons,
        separateurs,
        reserve_message: a_gauche.max(a_droite) + ECART_MESSAGE,
    })
}

/// Mise en page du message : texte et rectangle du fond, centrés en haut ; `None` sans message ou sans place.
fn message(
    ui: &Ui,
    zone: Rect,
    disposition: &Disposition,
    texte: &str,
) -> Option<(Rect, Arc<Galley>)> {
    let largeur_max = zone.width() - 2.0 * disposition.reserve_message - 2.0 * REMBOURRAGE;
    if largeur_max < LARGEUR_MESSAGE_MIN {
        return None;
    }
    let galerie = ui.painter().layout(
        texte.to_owned(),
        FontId::proportional(14.0),
        Color32::from_white_alpha(235),
        largeur_max,
    );
    let taille = galerie.size() + vec2(4.0 * REMBOURRAGE, 2.0 * REMBOURRAGE);
    let fond = Rect::from_min_size(
        pos2(zone.center().x - taille.x / 2.0, zone.top() + MARGE),
        taille,
    );
    Some((fond, galerie))
}

/// Rectangle du bouton d'une demande ; `None` si la barre ou ce bouton ne tient pas dans la zone.
pub fn rectangle_du_bouton(zone: Rect, demande: Demande) -> Option<Rect> {
    disposition(zone)?
        .boutons
        .iter()
        .find(|(autre, _)| *autre == demande)
        .map(|(_, rect)| *rect)
}

/// Rectangle du groupe qui contient le bouton d'une demande.
pub fn rectangle_du_groupe(zone: Rect, demande: Demande) -> Option<Rect> {
    let disposition = disposition(zone)?;
    let (_, bouton) = disposition
        .boutons
        .iter()
        .find(|(autre, _)| *autre == demande)?;
    disposition
        .groupes
        .iter()
        .find(|groupe| groupe.contains_rect(*bouton))
        .copied()
}

/// Coin bas droit du groupe qui contient le bouton d'une demande : les panneaux qui s'ouvrent sous ce groupe s'y
/// alignent, bord droit contre bord droit.
pub fn coin_bas_droit_du_groupe(zone: Rect, demande: Demande) -> Option<Pos2> {
    rectangle_du_groupe(zone, demande).map(|groupe| groupe.right_bottom())
}

/// Centre du bouton d'une demande, pour les essais.
#[cfg(test)]
pub fn centre_du_bouton(zone: Rect, demande: Demande) -> Option<Pos2> {
    rectangle_du_bouton(zone, demande).map(|rect| rect.center())
}

/// Un panneau ouvert sous un bouton de la barre doit se fermer : Échap, ou un appui ailleurs que sur lui et sur son
/// bouton (celui-ci le referme lui-même).
pub fn doit_se_fermer(ctx: &Context, panneau: Rect, bouton: Rect) -> bool {
    let appui_ailleurs = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !panneau.contains(p) && !bouton.contains(p))
    });
    let echap = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    appui_ailleurs || echap
}

/// Vrai si le pointeur est sur un groupe de boutons ou sur le message.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, texte: Option<&str>) -> bool {
    let Some(position) = ui.input(|i| i.pointer.interact_pos()) else {
        return false;
    };
    let Some(disposition) = disposition(zone) else {
        return false;
    };
    let sur_message = texte
        .and_then(|t| message(ui, zone, &disposition, t))
        .is_some_and(|(fond, _)| fond.contains(position));
    sur_message || disposition.groupes.iter().any(|g| g.contains(position))
}

/// Dessine la barre ; retourne ce sur quoi l'utilisateur vient de cliquer.
pub fn afficher(ui: &Ui, zone: Rect, etat: &Etat) -> Option<Demande> {
    let disposition = disposition(zone)?;
    let peintre = ui.painter_at(zone);
    for (indice, fond) in disposition.groupes.iter().enumerate() {
        peintre.rect_filled(*fond, RAYON_COINS, Color32::from_black_alpha(150));
        // Sous les boutons : le fond garde clics et glissés, qui ne doivent jamais atteindre la photo dessous.
        ui.interact(
            *fond,
            Id::unique(("fond_barre_photo", indice)),
            Sense::click_and_drag(),
        );
    }
    if let Some((fond, galerie)) = etat
        .message
        .and_then(|texte| message(ui, zone, &disposition, texte))
    {
        peintre.rect_filled(fond, RAYON_COINS, Color32::from_black_alpha(150));
        ui.interact(fond, Id::unique("message_photo"), Sense::click_and_drag());
        peintre.galley(
            fond.min + vec2(2.0 * REMBOURRAGE, REMBOURRAGE),
            galerie,
            Color32::WHITE,
        );
    }
    separateurs(&peintre, &disposition);
    let mut demande = None;
    for (quoi, rect) in disposition.boutons {
        if bouton(
            ui,
            &peintre,
            Id::unique(("barre_photo", quoi)),
            quoi,
            rect,
            etat,
        ) {
            demande = Some(quoi);
        }
    }
    demande
}

/// Un bouton de la barre, dessiné et sensible dans `rect` ; vrai s'il peut agir et vient d'être cliqué.
fn bouton(ui: &Ui, peintre: &Painter, id: Id, quoi: Demande, rect: Rect, etat: &Etat) -> bool {
    let aide = etat.aide(quoi);
    let actif = aide.is_ok();
    let reponse = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_text(aide.unwrap_or_else(|raison| raison));
    let allume = match quoi {
        Demande::Hauteur => etat.hauteur_active && etat.hauteur_possible,
        Demande::Largeur => etat.largeur_active && etat.largeur_possible,
        Demande::Profil => etat.profil_ouvert && etat.profil_possible,
        Demande::VueDuDessus => etat.dessus_allume && etat.dessus_possible,
        Demande::Image => etat.image_modifiee,
        _ => false,
    };
    if allume {
        peintre.rect_filled(rect, 6.0, BLEU_ACTIF);
    }
    if reponse.hovered() && actif {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        peintre.rect_filled(rect, 6.0, Color32::from_white_alpha(45));
    }
    let couleur = Color32::from_white_alpha(if actif { 235 } else { 80 });
    dessiner_icone(peintre, quoi, rect, couleur, etat);
    reponse.clicked() && actif
}

/// Quelques boutons de la barre, dans une pastille posée à la suite des éléments de `ui` ; retourne celui sur lequel
/// l'utilisateur vient de cliquer.
pub fn afficher_en_ligne(ui: &mut Ui, etat: &Etat, demandes: &[Demande]) -> Option<Demande> {
    let hauteur = ui.spacing().interact_size.y.max(24.0);
    let largeur_case = 28.0_f32.max(hauteur);
    let taille = vec2(largeur_case * demandes.len() as f32, hauteur);
    let (fond, _) = ui.allocate_exact_size(taille, Sense::hover());
    let peintre = ui.painter();
    peintre.rect_filled(fond, RAYON_COINS, FOND_EN_LIGNE);
    let mut demande = None;
    for (rang, &quoi) in demandes.iter().enumerate() {
        let coin = fond.min + vec2(rang as f32 * largeur_case, 0.0);
        let rect = Rect::from_min_size(coin, vec2(largeur_case, hauteur)).shrink(1.0);
        if bouton(
            ui,
            peintre,
            Id::unique(("barre_carte", quoi)),
            quoi,
            rect,
            etat,
        ) {
            demande = Some(quoi);
        }
    }
    demande
}

/// Traits verticaux entre les sous-groupes de boutons de la barre de gauche.
fn separateurs(peintre: &Painter, disposition: &Disposition) {
    let Some(gauche) = disposition.groupes.first() else {
        return;
    };
    let y = (gauche.top() + REMBOURRAGE + 4.0)..=(gauche.bottom() - REMBOURRAGE - 4.0);
    for &x in &disposition.separateurs {
        peintre.vline(
            x,
            y.clone(),
            Stroke::new(1.0, Color32::from_white_alpha(70)),
        );
    }
}

fn dessiner_icone(peintre: &Painter, demande: Demande, rect: Rect, couleur: Color32, etat: &Etat) {
    let centre = rect.center();
    let trait_ = Stroke::new(2.0, couleur);
    match demande {
        Demande::Hauteur => dessiner_hauteur(peintre, centre, trait_),
        Demande::Largeur => dessiner_largeur(peintre, centre, trait_),
        Demande::Annuler => dessiner_retour(peintre, centre, 1.0, trait_),
        Demande::Refaire => dessiner_retour(peintre, centre, -1.0, trait_),
        Demande::ToutEffacer => dessiner_corbeille(peintre, centre, trait_),
        Demande::Profil => dessiner_profil(peintre, centre, trait_),
        Demande::VueDuDessus => dessiner_faucon(peintre, centre, couleur),
        Demande::Image => dessiner_soleil(peintre, centre, trait_),
        Demande::Capture => dessiner_appareil(peintre, centre, trait_),
        Demande::PleinEcran => dessiner_coins(peintre, centre, trait_, etat.plein_ecran),
    }
}

/// Double flèche verticale.
fn dessiner_hauteur(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    for sens in [-1.0, 1.0] {
        let bout = centre + vec2(0.0, sens * 10.0);
        peintre.line_segment([centre, bout], trait_);
        pointe(peintre, bout, vec2(0.0, sens), trait_);
    }
}

/// Double flèche horizontale.
fn dessiner_largeur(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    for sens in [-1.0, 1.0] {
        let bout = centre + vec2(sens * 10.0, 0.0);
        peintre.line_segment([centre, bout], trait_);
        pointe(peintre, bout, vec2(sens, 0.0), trait_);
    }
}

/// Flèche courbe qui revient en arrière ; `sens` vaut +1 pour annuler (pointe à gauche), -1 pour refaire (pointe à
/// droite).
fn dessiner_retour(peintre: &Painter, centre: Pos2, sens: f32, trait_: Stroke) {
    let points: Vec<Pos2> = arc(
        Pos2::ZERO,
        7.0,
        80.0_f32.to_radians(),
        -170.0_f32.to_radians(),
    )
    .into_iter()
    .map(|p| centre + vec2(sens * p.x, p.y + 2.0))
    .collect();
    let [.., avant_bout, bout] = points[..] else {
        return;
    };
    peintre.add(Shape::line(points, trait_));
    pointe(peintre, bout, bout - avant_bout, trait_);
}

/// Corbeille : couvercle avec sa poignée, seau trapézoïdal, deux rainures.
fn dessiner_corbeille(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    let point = |x: f32, y: f32| centre + vec2(x, y);
    peintre.hline(centre.x - 8.0..=centre.x + 8.0, centre.y - 6.0, trait_);
    peintre.hline(centre.x - 3.0..=centre.x + 3.0, centre.y - 9.0, trait_);
    peintre.add(Shape::line(
        vec![
            point(-6.0, -6.0),
            point(-5.0, 8.0),
            point(5.0, 8.0),
            point(6.0, -6.0),
        ],
        trait_,
    ));
    for x in [-2.0, 2.0] {
        peintre.vline(
            centre.x + x,
            centre.y - 3.0..=centre.y + 5.0,
            Stroke::new(1.5, trait_.color),
        );
    }
}

/// Route en travers : talus qui monte à gauche, chaussée épaisse, talus qui descend à droite.
fn dessiner_profil(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    let terrain = [(-11.0, -6.0), (-6.0, 0.0), (5.0, 0.0), (11.0, 7.0)];
    let terrain = terrain.map(|(x, y)| centre + vec2(x, y));
    peintre.add(Shape::line(terrain.to_vec(), trait_));
    let chaussee = Stroke::new(2.0 * trait_.width, trait_.color);
    peintre.line_segment([terrain[1], terrain[2]], chaussee);
}

/// Faucon vu de dessous, penché à 45°, comme le bouton de la vue du dessus du site (`Attente.icones.faucon`,
/// `src/attente.js`). Coordonnées du dessin du site (carré de 24), en morceaux convexes : tête, corps, queue, ailes.
fn dessiner_faucon(peintre: &Painter, centre: Pos2, couleur: Color32) {
    const TETE: [[f32; 2]; 5] = [
        [10.7, 6.2],
        [11.0, 4.9],
        [12.0, 4.0],
        [13.0, 4.9],
        [13.3, 6.2],
    ];
    const CORPS: [[f32; 2]; 4] = [[10.7, 6.2], [13.3, 6.2], [13.3, 16.0], [10.7, 16.0]];
    const QUEUE: [[f32; 2]; 4] = [[10.7, 16.0], [13.3, 16.0], [15.3, 19.5], [8.7, 19.5]];
    const AILE: [[f32; 2]; 7] = [
        [13.3, 9.0],
        [16.0, 8.7],
        [19.0, 9.1],
        [22.0, 10.5],
        [19.0, 10.9],
        [16.0, 12.0],
        [13.3, 13.2],
    ];
    // Un point du dessin du site, centré, agrandi et tourné de 45° dans le sens horaire.
    let placer = |[x, y]: [f32; 2]| centre + tourner(vec2(x - 12.0, y - 12.0));
    let remplir = |points: &[[f32; 2]]| {
        let points = points.iter().map(|&p| placer(p)).collect();
        peintre.add(Shape::convex_polygon(points, couleur, Stroke::NONE));
    };
    remplir(&TETE);
    remplir(&CORPS);
    remplir(&QUEUE);
    remplir(&AILE);
    let aile_gauche: Vec<[f32; 2]> = AILE.iter().rev().map(|&[x, y]| [24.0 - x, y]).collect();
    remplir(&aile_gauche);
}

/// Rotation de 45° dans le sens horaire à l'écran (y vers le bas) et agrandissement du dessin du site à l'icône.
fn tourner(v: Vec2) -> Vec2 {
    const ECHELLE: f32 = 0.95;
    let (s, c) = FRAC_PI_4.sin_cos();
    vec2(c * v.x - s * v.y, s * v.x + c * v.y) * ECHELLE
}

/// Soleil : un disque et huit rayons.
fn dessiner_soleil(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    peintre.circle_stroke(centre, 4.0, trait_);
    for rang in 0..8 {
        let direction = Vec2::angled(rang as f32 * FRAC_PI_4);
        peintre.line_segment(
            [centre + direction * 7.0, centre + direction * 10.0],
            Stroke::new(1.5, trait_.color),
        );
    }
}

/// Appareil photo : boîtier avec sa bosse de visée, et l'objectif.
fn dessiner_appareil(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    let boitier = Rect::from_center_size(centre + vec2(0.0, 1.0), vec2(20.0, 13.0));
    peintre.rect_stroke(boitier, 3.0, trait_, StrokeKind::Middle);
    peintre.add(Shape::line(
        vec![
            pos2(centre.x - 4.0, boitier.top()),
            pos2(centre.x - 2.5, boitier.top() - 3.0),
            pos2(centre.x + 2.5, boitier.top() - 3.0),
            pos2(centre.x + 4.0, boitier.top()),
        ],
        Stroke::new(1.5, trait_.color),
    ));
    peintre.circle_stroke(boitier.center(), 3.5, trait_);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(largeur: f32) -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(largeur, 500.0))
    }

    fn etat() -> Etat<'static> {
        Etat {
            hauteur_possible: true,
            hauteur_active: false,
            largeur_possible: true,
            largeur_active: false,
            peut_annuler: true,
            peut_refaire: true,
            peut_tout_effacer: true,
            profil_possible: true,
            profil_ouvert: false,
            dessus_possible: true,
            dessus_allume: false,
            image_modifiee: false,
            capture_possible: true,
            plein_ecran: false,
            message: None,
        }
    }

    #[test]
    fn la_barre_tient_dans_la_zone_sans_chevaucher() {
        let zone = zone(800.0);
        let disposition = disposition(zone).expect("zone assez grande");
        assert_eq!(
            disposition.boutons.len(),
            BOUTONS_GAUCHE.len() + BOUTONS_DROITE.len()
        );
        assert_eq!(disposition.separateurs.len(), 3);
        let largeur = rectangle_du_bouton(zone, Demande::Largeur).expect("bouton");
        let hauteur = rectangle_du_bouton(zone, Demande::Hauteur).expect("bouton");
        let profil = rectangle_du_bouton(zone, Demande::Profil).expect("bouton");
        let dessus = rectangle_du_bouton(zone, Demande::VueDuDessus).expect("bouton");
        let annuler = rectangle_du_bouton(zone, Demande::Annuler).expect("bouton");
        let refaire = rectangle_du_bouton(zone, Demande::Refaire).expect("bouton");
        let effacer = rectangle_du_bouton(zone, Demande::ToutEffacer).expect("bouton");
        assert!(largeur.right() < hauteur.left());
        assert!(
            hauteur.right() < disposition.separateurs[0]
                && disposition.separateurs[0] < profil.left()
        );
        assert!(
            dessus.right() < disposition.separateurs[1]
                && disposition.separateurs[1] < annuler.left()
        );
        assert!(
            refaire.right() < disposition.separateurs[2]
                && disposition.separateurs[2] < effacer.left()
        );
        for fond in &disposition.groupes {
            assert!(zone.contains_rect(*fond));
            assert!((fond.top() - zone.top() - MARGE).abs() < 1e-3);
        }
        for (i, (_, a)) in disposition.boutons.iter().enumerate() {
            assert!(disposition.groupes.iter().any(|g| g.contains_rect(*a)));
            for (_, b) in &disposition.boutons[i + 1..] {
                assert!(!a.intersects(*b));
            }
        }
        let plein_ecran = disposition.groupes[1];
        assert!((zone.right() - plein_ecran.right() - MARGE).abs() < 1e-3);
    }

    #[test]
    fn le_message_laisse_la_place_du_groupe_de_droite() {
        let disposition = disposition(zone(800.0)).expect("zone assez grande");
        assert!(
            disposition.reserve_message
                >= MARGE + BOUTONS_DROITE.len() as f32 * COTE + 2.0 * ESPACE
        );
    }

    #[test]
    fn le_plein_ecran_est_le_dernier_bouton_a_droite() {
        let zone = zone(800.0);
        let image = rectangle_du_bouton(zone, Demande::Image).expect("bouton");
        let capture = rectangle_du_bouton(zone, Demande::Capture).expect("bouton");
        let plein = rectangle_du_bouton(zone, Demande::PleinEcran).expect("bouton");
        assert!(image.right() < capture.left() && capture.right() < plein.left());
    }

    #[test]
    fn le_groupe_de_droite_est_omis_quand_il_ne_tient_pas() {
        let etroite = disposition(zone(210.0)).expect("zone assez grande");
        assert_eq!(etroite.groupes.len(), 1);
        assert!(
            etroite
                .boutons
                .iter()
                .all(|(d, _)| *d != Demande::PleinEcran)
        );
    }

    #[test]
    fn la_barre_est_masquee_dans_une_zone_trop_petite() {
        assert!(disposition(zone(150.0)).is_none());
    }

    #[test]
    fn les_boutons_sont_grises_quand_ils_ne_peuvent_rien() {
        assert!(etat().aide(Demande::Annuler).is_ok());
        let rien = Etat {
            hauteur_possible: false,
            largeur_possible: false,
            peut_annuler: false,
            peut_refaire: false,
            peut_tout_effacer: false,
            capture_possible: false,
            profil_possible: false,
            dessus_possible: false,
            ..etat()
        };
        for demande in [
            Demande::Hauteur,
            Demande::Largeur,
            Demande::Profil,
            Demande::VueDuDessus,
            Demande::Annuler,
            Demande::Refaire,
            Demande::ToutEffacer,
            Demande::Capture,
        ] {
            assert!(rien.aide(demande).is_err(), "{demande:?}");
        }
        assert!(rien.aide(Demande::PleinEcran).is_ok());
        assert!(rien.aide(Demande::Image).is_ok());
    }
}
