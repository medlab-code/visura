// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barre d'outils posée en haut de la photo, sans réserver de hauteur : à gauche les mesures de largeur et de hauteur,
//! la simulation, le profil en travers, la vue du dessus, puis annuler, refaire et tout effacer (avec diviseurs verticaux), au centre
//! un message d'une ligne (consigne de mesure), à droite le véhicule masqué, la luminosité et
//! le contraste, la capture et le plein écran. Même style que la colonne de commandes (`barre_sombre`).
//! Dessin et clics seulement : l'état est dans `visionneuse` et `mesure_hauteur`.

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, CursorIcon, FontId, Galley, Id, Key, Modifiers, Painter, Pos2, Rect, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::barre_sombre::{self, COTE, COTE_ICONE, ESPACE, MARGE, REMBOURRAGE};
use crate::carte::barre_outils_carte::bouton_de_barre;
use crate::icones::Icone;
use crate::photo::commandes_photo::{self, zone_assez_grande};

/// Place d'un diviseur vertical entre deux boutons.
const ECART_SEPARATEUR: f32 = 10.0;
/// Boutons du groupe de gauche.
const BOUTONS_GAUCHE: [Demande; 9] = [
    Demande::Largeur,
    Demande::Hauteur,
    Demande::Releve,
    Demande::Simulation,
    Demande::Profil,
    Demande::VueDuDessus,
    Demande::Annuler,
    Demande::Refaire,
    Demande::ToutEffacer,
];
/// Indices dans `BOUTONS_GAUCHE` suivis d'un diviseur vertical.
const SEPARATEURS_GAUCHE: [usize; 4] = [2, 3, 5, 7];
/// Boutons du groupe de droite.
const BOUTONS_DROITE: [Demande; 4] = [
    Demande::VehiculeMasque,
    Demande::Image,
    Demande::Capture,
    Demande::PleinEcran,
];
/// Écart minimal entre le message et les groupes de boutons (valeur de départ, à ajuster à l'essai).
const ECART_MESSAGE: f32 = 12.0;
/// Largeur du message sous laquelle on ne l'affiche pas (valeur de départ, à ajuster à l'essai).
const LARGEUR_MESSAGE_MIN: f32 = 120.0;
/// Ce que l'utilisateur demande par la barre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Demande {
    /// Active ou arrête la mesure de hauteur.
    Hauteur,
    /// Active ou arrête la mesure de largeur.
    Largeur,
    /// Active ou arrête le relevé d'objets.
    Releve,
    /// Active ou arrête la simulation d'aménagements.
    Simulation,
    Annuler,
    Refaire,
    ToutEffacer,
    /// Ouvre ou ferme le profil en travers.
    Profil,
    /// Allume ou éteint la vue du dessus.
    VueDuDessus,
    /// Masque ou montre le véhicule dans la photo.
    VehiculeMasque,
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
    /// Le relevé d'objets est possible (photo à 360° munie de son cap).
    pub releve_possible: bool,
    pub releve_actif: bool,
    /// La simulation est possible (photo à 360° munie de son cap).
    pub simulation_possible: bool,
    pub simulation_active: bool,
    pub peut_annuler: bool,
    pub peut_refaire: bool,
    pub peut_tout_effacer: bool,
    /// Une photo est affichée : son profil en travers peut être lu ; et la fenêtre du profil est ouverte.
    pub profil_possible: bool,
    pub profil_ouvert: bool,
    /// La vue du dessus est possible (photo à 360° munie de son cap), et allumée.
    pub dessus_possible: bool,
    pub dessus_allume: bool,
    /// Le véhicule peut être masqué (contour relevé, photo voisine utilisable), et le bouton est allumé.
    pub masque_possible: bool,
    pub masque_allume: bool,
    /// On pointe la photo (mesure de hauteur, relevé, recalage d'un objet SIG) : le véhicule reste visible.
    pub masque_suspendu: bool,
    /// La luminosité ou le contraste diffère de 100 %.
    pub image_modifiee: bool,
    /// Une photo est affichée : on peut la capturer.
    pub capture_possible: bool,
    pub plein_ecran: bool,
    /// Aucune photo ouverte : ni réglage de l'image, ni plein écran.
    pub sans_photo: bool,
    /// Message d'une ligne au centre, s'il y en a un.
    pub message: Option<&'a str>,
    /// Infobulle du message quand un clic dessus doit agir (ouvrir le dossier d'une capture).
    pub infobulle_message: Option<&'a str>,
}

/// Ce que la barre renvoie après dessin : un éventuel clic sur un bouton d'outil ou sur le message central.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReponseBarre {
    pub demande: Option<Demande>,
    pub clic_message: bool,
    pub survol_message: bool,
}

impl Demande {
    /// Icône du bouton.
    fn icone(self, etat: &Etat) -> Icone {
        match self {
            Self::Hauteur => Icone::Hauteur,
            Self::Largeur => Icone::Largeur,
            Self::Releve => Icone::Lieu,
            Self::Simulation => Icone::Crayon,
            Self::Annuler => Icone::Annuler,
            Self::Refaire => Icone::Refaire,
            Self::ToutEffacer => Icone::Supprimer,
            Self::Profil => Icone::Profil,
            Self::VueDuDessus => Icone::Faucon,
            Self::VehiculeMasque if etat.allume(self) => Icone::VehiculeMasque,
            Self::VehiculeMasque => Icone::Vehicule,
            Self::Image => Icone::Luminosite,
            Self::Capture => Icone::Photo,
            Self::PleinEcran if etat.plein_ecran => Icone::QuitterPleinEcran,
            Self::PleinEcran => Icone::PleinEcran,
        }
    }
}

impl Etat<'_> {
    /// Le bouton est allumé : son outil est actif, ou sa fenêtre ouverte.
    fn allume(&self, demande: Demande) -> bool {
        match demande {
            Demande::Hauteur => self.hauteur_active && self.hauteur_possible,
            Demande::Largeur => self.largeur_active && self.largeur_possible,
            Demande::Releve => self.releve_actif && self.releve_possible,
            Demande::Simulation => self.simulation_active && self.simulation_possible,
            Demande::Profil => self.profil_ouvert && self.profil_possible,
            Demande::VueDuDessus => self.dessus_allume && self.dessus_possible,
            Demande::VehiculeMasque => self.masque_allume && !self.masque_suspendu,
            Demande::Image => self.image_modifiee,
            _ => false,
        }
    }

    /// Le bouton peut-il agir, et sinon, pourquoi ; sinon, son infobulle.
    fn aide(&self, demande: Demande) -> Result<&'static str, &'static str> {
        match demande {
            Demande::Hauteur if !self.hauteur_possible => {
                Err("La mesure de hauteur demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::Hauteur if self.hauteur_active => {
                Ok("Arrêter la mesure de hauteur (H — les mesures faites restent affichées)")
            }
            Demande::Hauteur => {
                Ok("Mesurer la hauteur d'un objet (H) : cliquez à son pied depuis deux photos")
            }
            Demande::Largeur if !self.largeur_possible => {
                Err("La mesure de largeur demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::Largeur if self.largeur_active => {
                Ok("Arrêter la mesure de largeur (L — les largeurs faites restent affichées)")
            }
            Demande::Largeur => Ok(
                "Mesurer la largeur de la route (L) : réglez les deux bords sur la droite posée au sol",
            ),
            Demande::Releve if !self.releve_possible => {
                Err("Le relevé d'objets demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::Releve if self.releve_actif => {
                Ok("Arrêter le relevé (les objets placés restent dans la couche SIG)")
            }
            Demande::Releve => Ok(
                "Relever un objet : cliquez à son pied depuis deux photos, il devient un point de la couche SIG",
            ),
            Demande::Simulation if !self.simulation_possible => {
                Err("La simulation demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::Simulation if self.simulation_active => {
                Ok("Arrêter la simulation (les points cliqués sont gardés)")
            }
            Demande::Simulation => Ok(
                "Simuler un aménagement : calez le sol sur des traits, puis cliquez le bord de chaussée",
            ),
            Demande::Annuler if !self.peut_annuler => Err("Rien à annuler"),
            Demande::Annuler => Ok("Annuler (Ctrl+Z)"),
            Demande::Refaire if !self.peut_refaire => Err("Rien à refaire"),
            Demande::Refaire => Ok("Refaire (Ctrl+Y)"),
            Demande::ToutEffacer if self.simulation_active => {
                Err("Arrêtez la simulation pour effacer les mesures")
            }
            Demande::ToutEffacer if !self.peut_tout_effacer => Err("Aucune mesure à effacer"),
            Demande::ToutEffacer => Ok("Tout effacer (annulable)"),
            Demande::Profil if !self.profil_possible => {
                Err("Le profil en travers demande une photo : ouvrez-en une")
            }
            Demande::Profil if self.profil_ouvert => Ok("Fermer le profil en travers (P)"),
            Demande::Profil => {
                Ok("Profil en travers (P) : chute, talus et dévers de la route sous la photo")
            }
            Demande::VueDuDessus if !self.dessus_possible => {
                Err("La vue du dessus demande une photo à 360° qui a son cap : ouvrez-en une")
            }
            Demande::VueDuDessus if self.dessus_allume => Ok("Éteindre la vue du dessus"),
            Demande::VueDuDessus => {
                Ok("Vue du dessus : le sol autour de la photo, posé sur la carte")
            }
            Demande::VehiculeMasque if self.masque_suspendu => Err(
                "Le véhicule reste visible pendant une mesure de hauteur, un relevé ou un recalage",
            ),
            Demande::VehiculeMasque if self.masque_allume => {
                Ok("Montrer le véhicule dans la photo (V)")
            }
            Demande::VehiculeMasque if !self.masque_possible => Err(
                "Masquer le véhicule demande une photo du Département de la Côte-d'Or, avec une photo précédente ou suivante à 15 m au plus",
            ),
            Demande::VehiculeMasque => Ok(
                "Masquer le véhicule dans la photo (V) : le sol qu'il cache vient des photos précédente et suivante. Tout est supposé au ras de la route, un objet en hauteur est déformé",
            ),
            Demande::Image if self.sans_photo => Err("Aucune photo à régler"),
            Demande::Image if self.image_modifiee => {
                Ok("Luminosité et contraste de la photo (modifiés)")
            }
            Demande::Image => Ok("Luminosité et contraste de la photo"),
            Demande::Capture if !self.capture_possible => Err("Aucune photo à capturer"),
            Demande::Capture => Ok("Capturer la photo (image PNG et presse-papiers)"),
            Demande::PleinEcran if self.sans_photo => {
                Err("Le plein écran demande une photo : ouvrez-en une")
            }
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

/// Mise en page du message : texte et rectangle du fond, centrés en haut entre les deux groupes de boutons, ou sous eux
/// s'ils ne lui laissent pas la place (moitié de la vue partagée, fenêtre étroite) ; `None` si la zone est trop étroite.
fn message(
    ui: &Ui,
    zone: Rect,
    disposition: &Disposition,
    texte: &str,
) -> Option<(Rect, Arc<Galley>)> {
    let largeur_entre = |reserve: f32| zone.width() - 2.0 * reserve - 2.0 * REMBOURRAGE;
    let entre_les_groupes = largeur_entre(disposition.reserve_message);
    let sous_les_boutons = entre_les_groupes < LARGEUR_MESSAGE_MIN;
    let largeur_max = if sous_les_boutons {
        largeur_entre(commandes_photo::largeur_occupee() + ECART_MESSAGE)
    } else {
        entre_les_groupes
    };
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
    let hauteur_barre = COTE + 2.0 * REMBOURRAGE;
    let decalage = if sous_les_boutons {
        hauteur_barre + REMBOURRAGE
    } else {
        // Une ligne : à mi-hauteur des boutons ; plusieurs : vers le bas, depuis le haut de la barre.
        ((hauteur_barre - taille.y) / 2.0).max(0.0)
    };
    let haut = zone.top() + MARGE + decalage;
    let fond = Rect::from_min_size(pos2(zone.center().x - taille.x / 2.0, haut), taille);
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

/// Barre préparée pour une image : disposition et message central déjà mis en page.
pub struct BarrePreparee {
    disposition: Option<Disposition>,
    message: Option<(Rect, Arc<Galley>)>,
}

/// Prépare la disposition et met en page le message central une seule fois par image.
pub fn preparer(ui: &Ui, zone: Rect, texte: Option<&str>) -> BarrePreparee {
    let disposition = disposition(zone);
    let message = disposition
        .as_ref()
        .and_then(|disposition| texte.and_then(|t| message(ui, zone, disposition, t)));
    BarrePreparee {
        disposition,
        message,
    }
}

impl BarrePreparee {
    /// Coin sous le groupe de gauche et sous le message : les panneaux flottants des mesures s'y posent, sans cacher le message.
    pub fn coin_sous_le_groupe_de_gauche(&self) -> Option<Pos2> {
        let groupe = *self.disposition.as_ref()?.groupes.first()?;
        let bas = self.message.as_ref().map_or(groupe.bottom(), |(fond, _)| {
            fond.bottom().max(groupe.bottom())
        });
        Some(pos2(groupe.left(), bas))
    }

    /// Vrai si le pointeur est sur un groupe de boutons ou sur le message.
    pub fn pointeur_dessus(&self, ui: &Ui) -> bool {
        let Some(position) = ui.input(|i| i.pointer.interact_pos()) else {
            return false;
        };
        let Some(disposition) = self.disposition.as_ref() else {
            return false;
        };
        let sur_message = self
            .message
            .as_ref()
            .is_some_and(|(fond, _)| fond.contains(position));
        sur_message || disposition.groupes.iter().any(|g| g.contains(position))
    }

    /// Dessine la barre ; retourne ce sur quoi l'utilisateur vient de cliquer.
    pub fn afficher(&self, ui: &Ui, zone: Rect, etat: &Etat) -> ReponseBarre {
        let Some(disposition) = self.disposition.as_ref() else {
            return ReponseBarre::default();
        };
        let peintre = ui.painter_at(zone);
        for (indice, fond) in disposition.groupes.iter().enumerate() {
            barre_sombre::fond(&peintre, *fond);
            // Sous les boutons : le fond garde clics et glissés, qui ne doivent jamais atteindre la photo dessous.
            ui.interact(
                *fond,
                Id::unique(("fond_barre_photo", indice)),
                Sense::click_and_drag(),
            );
        }
        let mut clic_message = false;
        let mut survol_message = false;
        if let Some((fond, galerie)) = self.message.as_ref() {
            let fond = *fond;
            let reponse = ui.interact(fond, Id::unique("message_photo"), Sense::click_and_drag());
            barre_sombre::fond(&peintre, fond);
            if let Some(infobulle) = etat.infobulle_message {
                let reponse = reponse.on_hover_text(infobulle);
                let survole = reponse.hovered();
                if survole {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                barre_sombre::fond_du_bouton(&peintre, fond, false, survole);
                peintre.rect_stroke(
                    fond,
                    8.0,
                    Stroke::new(
                        1.0,
                        Color32::from_white_alpha(if survole { 170 } else { 90 }),
                    ),
                    StrokeKind::Inside,
                );
                clic_message = reponse.clicked();
                survol_message = survole;
            }
            peintre.galley(
                fond.min + vec2(2.0 * REMBOURRAGE, REMBOURRAGE),
                Arc::clone(galerie),
                Color32::WHITE,
            );
        }
        separateurs(&peintre, disposition);
        let mut demande = None;
        for &(quoi, rect) in &disposition.boutons {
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
        ReponseBarre {
            demande,
            clic_message,
            survol_message,
        }
    }
}

/// Coin sous le groupe de gauche et sous le message : les panneaux flottants des mesures s'y posent, sans cacher le message.
#[cfg(test)]
pub fn coin_sous_le_groupe_de_gauche(ui: &Ui, zone: Rect, texte: Option<&str>) -> Option<Pos2> {
    preparer(ui, zone, texte).coin_sous_le_groupe_de_gauche()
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

/// Place libre en haut au centre de la photo, entre les deux groupes de boutons et à leur hauteur ; `None` faute de place.
pub fn place_du_centre(zone: Rect) -> Option<Rect> {
    let disposition = disposition(zone)?;
    let place = Rect::from_center_size(
        pos2(zone.center().x, disposition.groupes[0].center().y),
        vec2(
            zone.width() - 2.0 * disposition.reserve_message,
            COTE + 2.0 * REMBOURRAGE,
        ),
    );
    place.is_positive().then_some(place)
}

/// Dessine la barre ; retourne ce sur quoi l'utilisateur vient de cliquer.
pub fn afficher(ui: &Ui, zone: Rect, etat: &Etat) -> ReponseBarre {
    preparer(ui, zone, etat.message).afficher(ui, zone, etat)
}

/// Un bouton de la barre, dessiné et sensible dans `rect` ; vrai s'il peut agir et vient d'être cliqué.
fn bouton(ui: &Ui, peintre: &Painter, id: Id, quoi: Demande, rect: Rect, etat: &Etat) -> bool {
    let aide = etat.aide(quoi);
    let actif = aide.is_ok();
    let reponse = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_text(aide.unwrap_or_else(|raison| raison));
    let survole = reponse.hovered() && actif;
    if survole {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    barre_sombre::fond_du_bouton(peintre, rect, etat.allume(quoi), survole);
    let couleur = barre_sombre::encre(actif);
    quoi.icone(etat)
        .dessiner_a_la_taille(ui, rect, couleur, COTE_ICONE);
    reponse.clicked() && actif
}

/// Quelques boutons de la barre, repris à la suite des éléments de `ui` ; retourne celui sur lequel l'utilisateur vient
/// de cliquer.
pub fn afficher_en_ligne(ui: &mut Ui, etat: &Etat, demandes: &[Demande]) -> Option<Demande> {
    let mut demande = None;
    for &quoi in demandes {
        let icone = quoi.icone(etat);
        let aide = etat.aide(quoi);
        let clic = ui
            .add_enabled_ui(aide.is_ok(), |ui| {
                bouton_de_barre(ui, icone, None, etat.allume(quoi), aide.unwrap_or_default())
            })
            .inner
            .on_disabled_hover_text(aide.err().unwrap_or_default());
        if clic.clicked() {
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
            releve_possible: true,
            releve_actif: false,
            simulation_possible: true,
            simulation_active: false,
            peut_annuler: true,
            peut_refaire: true,
            peut_tout_effacer: true,
            profil_possible: true,
            profil_ouvert: false,
            dessus_possible: true,
            dessus_allume: false,
            masque_possible: true,
            masque_allume: false,
            masque_suspendu: false,
            image_modifiee: false,
            capture_possible: true,
            plein_ecran: false,
            sans_photo: false,
            message: None,
            infobulle_message: None,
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
        assert_eq!(disposition.separateurs.len(), 4);
        let largeur = rectangle_du_bouton(zone, Demande::Largeur).expect("bouton");
        let hauteur = rectangle_du_bouton(zone, Demande::Hauteur).expect("bouton");
        let profil = rectangle_du_bouton(zone, Demande::Profil).expect("bouton");
        let dessus = rectangle_du_bouton(zone, Demande::VueDuDessus).expect("bouton");
        let annuler = rectangle_du_bouton(zone, Demande::Annuler).expect("bouton");
        let refaire = rectangle_du_bouton(zone, Demande::Refaire).expect("bouton");
        let effacer = rectangle_du_bouton(zone, Demande::ToutEffacer).expect("bouton");
        assert!(largeur.right() < hauteur.left());
        let releve = rectangle_du_bouton(zone, Demande::Releve).expect("bouton");
        assert!(hauteur.right() < releve.left());
        let simulation = rectangle_du_bouton(zone, Demande::Simulation).expect("bouton");
        assert!(releve.right() < simulation.left() && simulation.right() < profil.left());
        assert!(
            releve.right() < disposition.separateurs[0]
                && disposition.separateurs[0] < simulation.left()
        );
        assert!(
            simulation.right() < disposition.separateurs[1]
                && disposition.separateurs[1] < profil.left()
        );
        assert!(
            dessus.right() < disposition.separateurs[2]
                && disposition.separateurs[2] < annuler.left()
        );
        assert!(
            refaire.right() < disposition.separateurs[3]
                && disposition.separateurs[3] < effacer.left()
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
    fn le_message_passe_sous_les_boutons_quand_ils_ne_lui_laissent_pas_la_place() {
        let texte = "Cliquez au pied, puis sur la photo voisine";
        // 718 : une moitié de la vue partagée, écran de 1920 points et colonne par défaut
        for (largeur, dessous) in [(400.0, true), (718.0, true), (1200.0, false)] {
            let zone = zone(largeur);
            let disposition = disposition(zone).expect("zone assez grande");
            let mut sortie = Context::default().run_ui(Default::default(), |ui| {
                let (fond, _) = message(ui, zone, &disposition, texte).expect("message affiché");
                assert!(zone.contains_rect(fond), "{largeur} : {fond:?}");
                assert!(disposition.groupes.iter().all(|g| !g.intersects(fond)));
                let bas_des_boutons = disposition.groupes[0].bottom();
                assert_eq!(fond.top() > bas_des_boutons, dessous, "{largeur}");
                let coin = |texte| {
                    coin_sous_le_groupe_de_gauche(ui, zone, texte).expect("groupe de gauche")
                };
                assert!(coin(Some(texte)).y >= fond.bottom(), "panneau flottant");
                assert_eq!(coin(None).y, bas_des_boutons);
            });
            sortie.textures_delta.clear();
        }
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
    fn le_vehicule_masque_s_eteint_toujours_sauf_pendant_une_mesure() {
        let impossible = Etat {
            masque_possible: false,
            masque_allume: true,
            ..etat()
        };
        assert!(impossible.aide(Demande::VehiculeMasque).is_ok());
        assert!(impossible.allume(Demande::VehiculeMasque));
        let mesure = Etat {
            masque_allume: true,
            masque_suspendu: true,
            ..etat()
        };
        assert!(mesure.aide(Demande::VehiculeMasque).is_err());
        assert!(!mesure.allume(Demande::VehiculeMasque));
    }

    #[test]
    fn pendant_la_simulation_les_mesures_ne_s_effacent_pas() {
        let simulation = Etat {
            simulation_active: true,
            peut_tout_effacer: true,
            ..Etat::default()
        };
        assert_eq!(
            simulation.aide(Demande::ToutEffacer),
            Err("Arrêtez la simulation pour effacer les mesures")
        );
    }

    #[test]
    fn l_icone_du_vehicule_n_est_barree_que_s_il_est_masque() {
        let icone = |masque_allume, masque_suspendu| {
            Demande::VehiculeMasque.icone(&Etat {
                masque_allume,
                masque_suspendu,
                ..etat()
            })
        };
        assert_eq!(icone(false, false), Icone::Vehicule);
        assert_eq!(icone(true, false), Icone::VehiculeMasque);
        assert_eq!(icone(true, true), Icone::Vehicule);
    }

    #[test]
    fn les_boutons_sont_grises_quand_ils_ne_peuvent_rien() {
        assert!(etat().aide(Demande::Annuler).is_ok());
        let rien = Etat {
            hauteur_possible: false,
            largeur_possible: false,
            releve_possible: false,
            peut_annuler: false,
            peut_refaire: false,
            peut_tout_effacer: false,
            capture_possible: false,
            profil_possible: false,
            dessus_possible: false,
            masque_possible: false,
            ..etat()
        };
        for demande in [
            Demande::Hauteur,
            Demande::Largeur,
            Demande::Releve,
            Demande::Profil,
            Demande::VueDuDessus,
            Demande::VehiculeMasque,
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

    #[test]
    fn le_clic_sur_le_message_ne_repond_que_s_il_a_une_action() {
        use eframe::egui::{Event, PointerButton, RawInput};
        let zone = zone(800.0);
        let disposition = disposition(zone).expect("disposition");
        let texte = "Capture enregistrée : vue.png · Ouvrir le dossier";
        for infobulle in [Some("Ouvrir le dossier"), None] {
            let contexte = Context::default();
            let centre = {
                let mut rect = Rect::NOTHING;
                let mut sortie = contexte.run_ui(
                    RawInput {
                        screen_rect: Some(zone),
                        ..RawInput::default()
                    },
                    |ui| {
                        let etat = Etat {
                            message: Some(texte),
                            infobulle_message: infobulle,
                            ..etat()
                        };
                        afficher(ui, zone, &etat);
                        rect = message(ui, zone, &disposition, texte).expect("message").0;
                    },
                );
                sortie.textures_delta.clear();
                rect.center()
            };
            let mut reponse = ReponseBarre::default();
            for events in [
                vec![Event::PointerMoved(centre)],
                vec![
                    Event::PointerMoved(centre),
                    Event::PointerButton {
                        pos: centre,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
                vec![
                    Event::PointerMoved(centre),
                    Event::PointerButton {
                        pos: centre,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
            ] {
                let mut sortie = contexte.run_ui(
                    RawInput {
                        screen_rect: Some(zone),
                        events,
                        ..RawInput::default()
                    },
                    |ui| {
                        let etat = Etat {
                            message: Some(texte),
                            infobulle_message: infobulle,
                            ..etat()
                        };
                        reponse = afficher(ui, zone, &etat);
                    },
                );
                sortie.textures_delta.clear();
            }
            assert_eq!(reponse.clic_message, infobulle.is_some());
        }
    }

    #[test]
    fn le_message_cliquable_garde_son_fond_sombre() {
        use eframe::egui::{RawInput, Shape};

        fn contient_fond_sombre(forme: &Shape, cible: Rect) -> bool {
            match forme {
                Shape::Rect(r) => {
                    r.rect == cible
                        && r.fill.a() >= 150
                        && r.fill.r() == 0
                        && r.fill.g() == 0
                        && r.fill.b() == 0
                }
                Shape::Vec(formes) => formes.iter().any(|f| contient_fond_sombre(f, cible)),
                _ => false,
            }
        }

        let zone = zone(800.0);
        let disposition = disposition(zone).expect("disposition");
        let texte = "Capture enregistrée : vue.png · Ouvrir le dossier";
        let contexte = Context::default();
        let mut rect = Rect::NOTHING;
        let mut sortie = contexte.run_ui(
            RawInput {
                screen_rect: Some(zone),
                ..RawInput::default()
            },
            |ui| {
                let etat = Etat {
                    message: Some(texte),
                    infobulle_message: Some("Ouvrir le dossier /tmp"),
                    ..etat()
                };
                afficher(ui, zone, &etat);
                rect = message(ui, zone, &disposition, texte).expect("message").0;
            },
        );
        sortie.textures_delta.clear();
        assert!(
            sortie
                .shapes
                .iter()
                .any(|c| contient_fond_sombre(&c.shape, rect)),
            "le message cliquable doit conserver un fond sombre lisible hors survol"
        );
    }
}
