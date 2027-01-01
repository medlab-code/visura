// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vue partagée de la mesure de hauteur et du relevé d'objets : après la première visée du pied, la photo de départ reste à gauche et une
//! autre photo de la séquence s'affiche à droite, pour y viser le même pied : celle qui donnera la meilleure précision
//! (`coeur::choix_photo`). Le panneau de droite se ferme dès que la triangulation réussit.

use std::sync::Arc;

use coeur::hauteur::Direction;
use coeur::vue::normaliser_angle;
use eframe::egui::{
    Align, Align2, Button, Color32, Context, CursorIcon, FontId, Frame, Key, Layout, Modifiers,
    Popup, Rect, Sense, Ui, UiBuilder, pos2,
};
use services::panoramax::{Photo, Projection, distance_m};

use crate::Visura;
use crate::boite::fiche::filet;
use crate::fenetre::appui_de_fermeture::{self, Surface};
use crate::mesures::dessin_hauteur::Cadre;
use crate::mesures::etiquettes::Etiquettes;
use crate::mesures::mesure_hauteur::{Mesures, SessionHauteur};
use crate::mesures::panneau_releve;
use crate::photo::PhotoOuverte;
use crate::photo::capture::Capture;
use crate::photo::mouvement::{Dosage, Mouvement};
use crate::photo::reglage_image::ReglageImage;
use crate::photo::rendu_photo::{Parametres, RenduPhoto, SecondRendu};
use crate::photo::telechargement::{REGROUPEMENT, Telechargeur};
use crate::photo::visionneuse::{self, ActionVisionneuse, Interrupteurs};
use crate::photo::voisines::{self, ChargementPhoto, PhotoPrete, Sens, voisine_dans_le_sens};

/// Largeur laissée au filet entre les deux photos, en points.
const LARGEUR_FILET: f32 = 2.0;
/// Marge entre le bord de la photo de droite et sa barre, en points.
const MARGE_BARRE: f32 = 6.0;
/// Part de la largeur, de chaque côté de la photo de gauche, où le pied visé est trop près du bord (valeur de départ, à
/// ajuster à l'essai).
const BORD_DU_PIED: f32 = 0.1;
/// Distance à la photo de départ au-delà de laquelle une photo n'est pas proposée, en mètres : l'objet s'y reconnaîtrait mal
/// (valeur de départ, à ajuster à l'essai).
const PORTEE_CANDIDATES_M: f64 = 40.0;

/// Première visée de la mesure courante : sa photo et sa direction.
#[derive(Clone, Debug, PartialEq)]
struct PremiereVisee {
    photo: String,
    direction: Direction,
}

fn premiere_visee(mesures: &Mesures) -> Option<PremiereVisee> {
    let visee = mesures.courante()?.saisie.visees.first()?;
    Some(PremiereVisee {
        photo: visee.fiche.id.clone(),
        direction: visee.direction,
    })
}

/// Le second panneau est à montrer devant la photo `affichee` ; `ecartee` : la première visée pour laquelle
/// l'utilisateur l'a fermé.
fn est_voulue(
    hauteur: &SessionHauteur,
    affichee: Option<&Photo>,
    dans_la_colonne: bool,
    fiches_en_cours: bool,
    ecartee: Option<&PremiereVisee>,
) -> bool {
    let Some(pointage) = hauteur.pointage_en_cours() else {
        return false;
    };
    let (Some(affichee), Some(mesure), Some(premiere)) =
        (affichee, pointage.courante(), premiere_visee(pointage))
    else {
        return false;
    };
    let visee_de_plus = hauteur.visee_de_plus_demandee();
    mesure.saisie.sommets.is_empty()
        && (mesure.calcul.triangulation.is_err() || visee_de_plus)
        && premiere.photo == affichee.id
        && (affichee.suivante.is_some() || affichee.precedente.is_some())
        && !dans_la_colonne
        && !fiches_en_cours
        && (visee_de_plus || ecartee != Some(&premiere))
}

/// Photo à montrer à droite à une photo de `courante` dans le sens `sens`, en sautant la photo de départ ; `None` au
/// bout de la séquence.
fn cible(courante: &Photo, depart: &Photo, sens: Sens) -> Option<String> {
    let mut voisine = voisine_dans_le_sens(courante, sens)?;
    if voisine == depart.id {
        voisine = voisine_dans_le_sens(depart, sens)?;
    }
    Some(voisine.to_owned())
}

/// Photos de la séquence d'où viser une seconde fois, à [`PORTEE_CANDIDATES_M`] au plus de `depart` : celles devant, puis
/// celles derrière, tant que `chercher_fiche` les connaît.
fn photos_candidates(
    depart: &Photo,
    mut chercher_fiche: impl FnMut(&str) -> Option<Photo>,
) -> Vec<Photo> {
    let mut candidates: Vec<Photo> = Vec::new();
    for sens in [Sens::Avant, Sens::Arriere] {
        let mut courante = depart.clone();
        while let Some(voisine) =
            voisine_dans_le_sens(&courante, sens).and_then(&mut chercher_fiche)
        {
            let deja_vue =
                voisine.id == depart.id || candidates.iter().any(|vue| vue.id == voisine.id);
            if deja_vue || distance_m(depart.position, voisine.position) > PORTEE_CANDIDATES_M {
                break;
            }
            candidates.push(voisine.clone());
            courante = voisine;
        }
    }
    candidates.retain(|photo| {
        photo.projection == Projection::Equirectangulaire && photo.cap_de_mesure().is_some()
    });
    candidates
}

/// Photo à montrer à l'ouverture : celle de la séquence qui porte déjà une seconde visée, refusée, pour la corriger ;
/// sinon la photo `proposee` pour sa précision, la suivante de la photo de départ, ou la précédente au bout de la
/// séquence.
fn photo_a_l_ouverture(
    depart: &Photo,
    hauteur: &SessionHauteur,
    proposee: Option<&str>,
) -> Option<String> {
    let refusee = hauteur
        .pointage()
        .courante()
        .and_then(|mesure| mesure.saisie.visees.get(hauteur.visees_gardees()))
        .filter(|visee| visee.fiche.sequence == depart.sequence)
        .map(|visee| visee.fiche.id.clone());
    refusee
        .or_else(|| proposee.map(str::to_owned))
        .or_else(|| cible(depart, depart, Sens::Avant))
        .or_else(|| cible(depart, depart, Sens::Arriere))
}

/// Rotation (radians) qui ramène au centre de la vue le pied visé dans la direction `pied`, s'il est hors de `zone` ou
/// près de ses bords ; `None` s'il s'y voit bien.
fn rotation_vers_le_pied(photo: &PhotoOuverte, zone: Rect, pied: Direction) -> Option<f64> {
    let cadre = Cadre::de_la_photo(photo, zone, f64::from(zone.width() / zone.height()))?;
    let visible = zone.x_range().shrink(BORD_DU_PIED * zone.width());
    let bien_visible = cadre
        .vers_ecran(pied)
        .is_some_and(|point| visible.contains(point.x));
    let lacet = (pied.cap - cadre.cap_mesure).to_radians();
    (!bien_visible).then(|| normaliser_angle(lacet - photo.vue.lacet))
}

/// Les deux moitiés de la visionneuse.
struct Moities {
    gauche: Rect,
    droite: Rect,
    pointeur_a_droite: bool,
}

impl Moities {
    /// Coupe la place libre de `ui` en deux moitiés égales et dessine le filet entre elles.
    fn de(ui: &Ui) -> Self {
        let place = ui.available_rect_before_wrap();
        let [gauche, droite] = couper(place);
        ui.painter()
            .vline(place.center().x, place.y_range(), filet(ui.visuals()));
        let pointeur_a_droite = ui
            .input(|i| i.pointer.latest_pos())
            .is_some_and(|p| droite.contains(p));
        Self {
            gauche,
            droite,
            pointeur_a_droite,
        }
    }
}

/// Moitiés gauche et droite de `place`, de part et d'autre du filet.
fn couper(place: Rect) -> [Rect; 2] {
    let milieu = place.center().x;
    [
        Rect::from_min_max(
            place.min,
            pos2(milieu - LARGEUR_FILET / 2.0, place.bottom()),
        ),
        Rect::from_min_max(pos2(milieu + LARGEUR_FILET / 2.0, place.top()), place.max),
    ]
}

/// `Ui` d'une moitié, à l'identifiant propre et découpé à ses bords.
fn moitie(ui: &mut Ui, nom: &str, rect: Rect) -> Ui {
    let mut enfant = ui.new_child(UiBuilder::new().id_salt(nom).max_rect(rect));
    enfant.shrink_clip_rect(rect);
    enfant
}

/// Ce que demande la barre de la photo de droite.
enum DemandeDroite {
    Fermer,
    /// Montrer la photo de cet identifiant.
    Montrer(String),
    /// Placer l'objet relevé sans seconde photo.
    PlacerDepuisUnePhoto,
}

/// La photo de droite et son état d'affichage ; son téléchargeur vit dans [`VuePartagee`].
struct SecondePhoto {
    /// Identifiant de la photo de départ, celle de gauche.
    depart: String,
    /// Photo proposée à l'ouverture pour sa précision, et la première visée pour laquelle elle l'a été.
    proposee: Option<(String, PremiereVisee)>,
    photo: Option<PhotoOuverte>,
    mouvement: Mouvement,
    chargement: Option<ChargementPhoto>,
    erreur: Option<String>,
}

impl SecondePhoto {
    fn nouvelle(depart: String, proposee: Option<(String, PremiereVisee)>) -> Self {
        Self {
            depart,
            proposee,
            photo: None,
            mouvement: Mouvement::default(),
            chargement: None,
            erreur: None,
        }
    }

    /// Affiche la photo chargée, tournée une fois vers l'objet, avec le champ de la photo de gauche.
    fn montrer(
        &mut self,
        PhotoPrete { fiche, sd }: PhotoPrete,
        generation: u64,
        hauteur: &SessionHauteur,
        champ_vertical: f64,
        limite_texture: u32,
    ) {
        let mut photo =
            PhotoOuverte::ouvrir_dans_le_second_panneau(fiche, generation, limite_texture)
                .avec_sd(sd);
        photo.vue.champ_vertical = champ_vertical;
        if let (Some(direction), Some(cap)) = (
            hauteur.regard_sur(&photo.fiche),
            photo.fiche.cap_de_mesure(),
        ) {
            visionneuse::orienter_vers(&mut photo, direction, cap);
        }
        self.mouvement.arreter();
        self.photo = Some(photo);
        self.erreur = None;
    }

    /// Résultat du chargement en cours, une fois fini.
    fn relever(&mut self) -> Option<Result<PhotoPrete, String>> {
        let resultat = self.chargement.as_mut()?.relever_l_issue()?;
        self.chargement = None;
        Some(resultat)
    }

    /// Affiche la photo de droite et sa barre ; un clic sur la photo y vise le pied.
    fn afficher(
        &mut self,
        ui: &mut Ui,
        depart: &Photo,
        telechargeur: &Telechargeur,
        hauteur: &mut SessionHauteur,
        reglage: [f32; 2],
        interrupteurs: Interrupteurs,
    ) -> Option<DemandeDroite> {
        let (zone, reponse) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if self.photo.is_some() {
            self.afficher_la_photo(
                ui,
                (zone, &reponse),
                telechargeur,
                hauteur,
                reglage,
                interrupteurs,
            );
        } else {
            self.afficher_l_attente(ui, zone);
        }
        self.barre(ui, zone, depart, hauteur)
    }

    fn afficher_la_photo(
        &mut self,
        ui: &mut Ui,
        (zone, reponse): (Rect, &eframe::egui::Response),
        telechargeur: &Telechargeur,
        hauteur: &mut SessionHauteur,
        reglage: [f32; 2],
        interrupteurs: Interrupteurs,
    ) {
        let Some(photo) = &mut self.photo else {
            return;
        };
        // Panneau réduit à rien : son rapport n'a pas de sens.
        if !zone.is_positive() {
            return;
        }
        let rapport = f64::from(zone.width() / zone.height());
        photo.relever_les_images(telechargeur);
        photo.demander_les_images(telechargeur, rapport);
        let affichable = visionneuse::affichable(photo);
        if affichable && visionneuse::peut_mesurer(photo) && reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        visionneuse::piloter_la_seconde_photo(
            ui,
            photo,
            zone,
            reponse,
            &mut self.mouvement,
            interrupteurs,
        );
        let cadre = Cadre::de_la_photo(photo, zone, rapport).filter(|_| affichable);
        if visionneuse::clic_de_visee(reponse)
            && !appui_de_fermeture::en_cours(ui.ctx(), Surface::Photo)
            && let (Some(cadre), Some(point)) = (cadre, reponse.interact_pointer_pos())
        {
            self.erreur = None;
            hauteur.viser_une_autre_photo(&photo.fiche, cadre.depuis_ecran(point));
            ui.ctx().request_repaint();
        }
        let parametres = Parametres {
            reglage,
            ..photo.parametres(rapport, visionneuse::taille_en_pixels(ui, zone))
        };
        visionneuse::dessiner_photo(ui, photo, zone, parametres);
        if let Some(cadre) = cadre {
            let en_visee = reponse.hovered() && !reponse.dragged();
            visionneuse::dessiner_mesures(
                ui,
                photo,
                &cadre,
                None,
                hauteur,
                (reglage, en_visee),
                Etiquettes::default(),
            );
        }
        if self.mouvement.en_cours() {
            ui.ctx().request_repaint();
        } else if affichable && photo.envois_en_attente() {
            ui.ctx().request_repaint_after(REGROUPEMENT);
        }
    }

    fn afficher_l_attente(&self, ui: &Ui, zone: Rect) {
        let peintre = ui.painter_at(zone);
        peintre.rect_filled(zone, 0.0, Color32::from_gray(24));
        if self.chargement.is_some() {
            peintre.text(
                zone.center(),
                Align2::CENTER_CENTER,
                "Chargement de la photo…",
                FontId::proportional(15.0),
                Color32::LIGHT_GRAY,
            );
        }
    }

    /// Message de la barre : chargement en échec, photo inutilisable, visée de cette photo refusée, sinon la consigne.
    fn message(&self, hauteur: &SessionHauteur) -> String {
        let pointage = hauteur.pointage();
        if let Some(erreur) = &self.erreur {
            return erreur.clone();
        }
        if let Some(photo) = &self.photo {
            if !visionneuse::peut_mesurer(photo) {
                return "La mesure demande une photo à 360° qui a son cap : essayez une autre photo"
                    .to_owned();
            }
            let visees = pointage.courante().map(|mesure| &mesure.saisie.visees);
            let gardee = visees
                .and_then(|visees| visees.iter().position(|v| v.fiche.id == photo.fiche.id))
                .is_some_and(|rang| rang < hauteur.visees_gardees());
            if gardee {
                return "L'objet est déjà visé sur cette photo : essayez-en une autre".to_owned();
            }
            if let Some(mesure) = pointage.courante()
                && mesure.visee(&photo.fiche.id).is_some()
                && let Err(erreur) = &mesure.calcul.triangulation
            {
                return format!("{erreur} Corrigez la visée ou essayez une autre photo.");
            }
            if let Some((proposee, visee)) = &self.proposee
                && *proposee == photo.fiche.id
                && Some(visee) == premiere_visee(pointage).as_ref()
            {
                return "Photo proposée pour sa précision : cliquez-y au même pied".to_owned();
            }
        }
        "Cliquez au même pied sur cette photo".to_owned()
    }

    /// Barre en haut de la photo de droite : photo précédente ou suivante, fermeture, puis le message, dessous pour que
    /// sa longueur ne déplace pas les boutons. Elle prend les clics et les glissers : rien ne vise à travers elle.
    fn barre(
        &self,
        ui: &mut Ui,
        zone: Rect,
        depart: &Photo,
        hauteur: &SessionHauteur,
    ) -> Option<DemandeDroite> {
        let courante = self.photo.as_ref().map_or(depart, |photo| &photo.fiche);
        let mut barre = ui.new_child(
            UiBuilder::new()
                .id_salt("barre_de_la_seconde_photo")
                .max_rect(zone.shrink(MARGE_BARRE))
                .layout(Layout::top_down(Align::Min))
                .sense(Sense::click_and_drag()),
        );
        let mut demande = None;
        Frame::popup(barre.style()).show(&mut barre, |ui| {
            ui.horizontal(|ui| {
                for (texte, sens) in [("◀ Précédente", Sens::Arriere), ("Suivante ▶", Sens::Avant)]
                {
                    let cible = cible(courante, depart, sens);
                    let en_chargement = self.chargement.is_some();
                    let bouton = ui
                        .add_enabled(cible.is_some() && !en_chargement, Button::new(texte))
                        .on_disabled_hover_text(if en_chargement {
                            "Chargement de la photo…"
                        } else {
                            "Bout de la séquence"
                        });
                    #[cfg(test)]
                    tests::noter_le_bouton(ui, texte, bouton.rect);
                    if bouton.clicked() {
                        demande = cible.map(DemandeDroite::Montrer);
                    }
                }
                let fermer = ui.button("×").on_hover_text("Fermer (Échap)");
                #[cfg(test)]
                tests::noter_le_bouton(ui, "×", fermer.rect);
                if fermer.clicked() {
                    demande = Some(DemandeDroite::Fermer);
                }
            });
            ui.label(self.message(hauteur));
            if panneau_releve::bouton_une_seule_photo(ui, hauteur) {
                demande = Some(DemandeDroite::PlacerDepuisUnePhoto);
            }
        });
        demande
    }
}

/// La vue partagée : la photo de droite quand elle est ouverte, la fermeture demandée par l'utilisateur et le
/// téléchargeur conservé entre deux ouvertures (avec ses fils et son cache).
#[derive(Default)]
pub struct VuePartagee {
    ecartee: Option<PremiereVisee>,
    seconde: Option<SecondePhoto>,
    telechargeur: Option<Telechargeur>,
    /// Numéro monotone des photos montrées à droite, pour ignorer tout résultat en vol d'une ouverture précédente.
    generation: u64,
}

impl VuePartagee {
    pub fn ouverte(&self) -> bool {
        self.seconde.is_some()
    }

    fn assurer_telechargeur(&mut self, client: &Arc<services::ClientWeb>, contexte: &Context) {
        self.telechargeur
            .get_or_insert_with(|| Telechargeur::new(Arc::clone(client), contexte.clone()));
    }

    /// Ferme le panneau en abandonnant les téléchargements en cours, mais conserve le téléchargeur et son cache.
    fn fermer(&mut self) -> bool {
        let etait_ouverte = self.seconde.take().is_some();
        if etait_ouverte {
            self.generation += 1;
            if let Some(telechargeur) = &self.telechargeur {
                telechargeur.demander(self.generation, Vec::new());
                let _ = telechargeur.relever();
            }
        }
        etait_ouverte
    }

    /// Ne plus montrer le panneau tant que la première visée ne change pas, et ne pas garder de visée refusée.
    fn ecarter(&mut self, hauteur: &mut SessionHauteur) {
        hauteur.renoncer_a_la_seconde_photo();
        self.ecartee = premiere_visee(hauteur.pointage());
    }

    /// Écarte le panneau si Échap est enfoncée dans la fenêtre de `contexte`, et prend la touche. Un champ de texte, un menu,
    /// ou un panneau ouvert sous la barre de la photo passent avant : la touche leur est laissée.
    fn ecarter_si_echap(
        &mut self,
        contexte: &Context,
        hauteur: &mut SessionHauteur,
        capture: &Capture,
        reglage: &ReglageImage,
    ) {
        let touche_prise = capture.menu_ouvert
            || reglage.ouvert
            || contexte.text_edit_focused()
            || Popup::is_any_open(contexte);
        if self.ouverte()
            && !touche_prise
            && contexte.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.ecarter(hauteur);
        }
    }

    fn oublier_l_ecart_perime(&mut self, mesures: &Mesures) {
        if premiere_visee(mesures).is_none() {
            self.ecartee = None;
        }
    }
}

impl Visura {
    /// Échap ferme le panneau de droite, et rien d'autre (il ne quitte pas le plein écran). `contexte` : celui de la fenêtre
    /// dont on lit les touches, la principale ou celle de la carte détachée.
    pub(crate) fn fermer_la_vue_partagee_si_echap(&mut self, contexte: &Context) {
        if !self.clavier_photo_bloque {
            self.vue_partagee.ecarter_si_echap(
                contexte,
                &mut self.hauteur,
                &self.capture,
                &self.reglage,
            );
        }
    }

    fn vue_partagee_voulue(&self) -> bool {
        est_voulue(
            &self.hauteur,
            self.photo.as_ref().map(|photo| &photo.fiche),
            self.affichage.vues_echangees(),
            self.fiches_sig.est_occupee(),
            self.vue_partagee.ecartee.as_ref(),
        )
    }

    /// Avant le dessin : ouvre ou ferme le panneau de droite d'après l'état de la mesure, et charge sa photo.
    pub(crate) fn avancer_la_vue_partagee(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        self.vue_partagee
            .oublier_l_ecart_perime(self.hauteur.pointage());
        let voulue = self.vue_partagee_voulue();
        let affichee = self.photo.as_ref().map(|photo| photo.fiche.id.as_str());
        let a_garder = voulue
            && self
                .vue_partagee
                .seconde
                .as_ref()
                .is_some_and(|seconde| Some(seconde.depart.as_str()) == affichee);
        if !a_garder {
            if self.vue_partagee.fermer() {
                liberer_le_rendu(cadre);
            }
            if voulue {
                creer_le_rendu(cadre);
                self.ouvrir_la_vue_partagee(contexte);
            }
        }
        self.relever_la_seconde_photo();
        self.preparer_la_seconde_photo(contexte);
    }

    /// Ouvre le panneau sur la photo de [`photo_a_l_ouverture`].
    fn ouvrir_la_vue_partagee(&mut self, contexte: &Context) {
        let Some(depart) = self.photo.as_ref().map(|photo| photo.fiche.clone()) else {
            return;
        };
        self.lecture.arreter();
        self.garder_le_pied_a_l_ecran();
        self.vue_partagee
            .assurer_telechargeur(&self.client, contexte);
        let proposee = self.seconde_photo_proposee(&depart);
        let premiere = photo_a_l_ouverture(&depart, &self.hauteur, proposee.as_deref());
        let proposee = proposee.zip(premiere_visee(self.hauteur.pointage()));
        self.vue_partagee.seconde = Some(SecondePhoto::nouvelle(depart.id, proposee));
        if let Some(id) = premiere {
            self.demander_la_seconde_photo(contexte, &id);
        }
    }

    /// Photo d'où la seconde visée sera la plus précise, parmi celles de la séquence déjà en mémoire.
    fn seconde_photo_proposee(&mut self, depart: &Photo) -> Option<String> {
        let mut candidates = photos_candidates(depart, |id| self.fiche_en_memoire(id));
        candidates.retain(|photo| self.territoire.contient(photo.position));
        self.hauteur
            .pointage()
            .meilleure_photo_suivante(&self.hauteur.preparations, &candidates)
            .map(|photo| photo.id.clone())
    }

    /// La moitié de gauche montre un champ plus étroit que la photo seule : la vue tourne vers le pied visé s'il en sort.
    fn garder_le_pied_a_l_ecran(&mut self) {
        if let (Some(photo), Some(zone), Some(premiere)) = (
            &self.photo,
            self.derniere_zone_photo,
            premiere_visee(self.hauteur.pointage()),
        ) && let Some(angle) = rotation_vers_le_pied(photo, couper(zone)[0], premiere.direction)
        {
            self.mouvement
                .tourner_de(photo.vue, angle, &Dosage::default());
        }
    }

    /// Montre à droite la photo `id` : tout de suite si elle est déjà préparée, sinon après son chargement.
    fn demander_la_seconde_photo(&mut self, contexte: &Context, id: &str) {
        let prete = self.voisines.prete(id).map(|prete| PhotoPrete {
            fiche: prete.fiche.clone(),
            sd: prete.sd.clone(),
        });
        if let Some(prete) = prete {
            self.montrer_la_seconde_photo(prete);
            return;
        }
        let connue = self.fiches_connues.trouver(id);
        let chargement = voisines::charger(contexte, &self.client, &self.filtres.api(), id, connue);
        if let Some(seconde) = &mut self.vue_partagee.seconde {
            seconde.chargement = Some(chargement);
            seconde.erreur = None;
        }
    }

    fn montrer_la_seconde_photo(&mut self, prete: PhotoPrete) {
        let (Some(seconde), Some(photo)) = (&mut self.vue_partagee.seconde, &self.photo) else {
            return;
        };
        if !self.territoire.contient(prete.fiche.position) {
            seconde.erreur = Some(self.territoire.message_hors_territoire("Cette photo"));
            return;
        }
        let champ_vertical = photo.vue.champ_vertical;
        self.vue_partagee.generation += 1;
        seconde.montrer(
            prete,
            self.vue_partagee.generation,
            &self.hauteur,
            champ_vertical,
            self.limite_texture,
        );
    }

    fn relever_la_seconde_photo(&mut self) {
        let resultat = self
            .vue_partagee
            .seconde
            .as_mut()
            .and_then(SecondePhoto::relever);
        match resultat {
            Some(Ok(prete)) => self.montrer_la_seconde_photo(prete),
            Some(Err(raison)) => {
                if let Some(seconde) = &mut self.vue_partagee.seconde {
                    seconde.erreur = Some(format!("Photo indisponible : {raison}."));
                }
            }
            None => {}
        }
    }

    /// La photo de droite est préparée comme les photos visées, dès qu'elle est affichée.
    fn preparer_la_seconde_photo(&mut self, contexte: &Context) {
        if let Some(seconde) = &self.vue_partagee.seconde
            && let Some(photo) = &seconde.photo
            && !photo.en_chargement()
        {
            self.hauteur
                .preparations
                .preparer(contexte, &self.client, &photo.fiche);
        }
    }

    /// Photo de départ à gauche, seconde photo à droite.
    pub(crate) fn afficher_les_deux_photos(
        &mut self,
        ui: &mut Ui,
        interrupteurs: Interrupteurs,
    ) -> Option<ActionVisionneuse> {
        let moities = Moities::de(ui);
        let interrupteurs = Interrupteurs {
            clavier_a_droite: moities.pointeur_a_droite,
            ..interrupteurs
        };
        let mut gauche = moitie(ui, "photo_de_gauche", moities.gauche);
        let action = self.photo_ou_consigne(&mut gauche, interrupteurs);
        let depart = self.photo.as_ref().map(|photo| photo.fiche.clone());
        let mut droite = moitie(ui, "photo_de_droite", moities.droite);
        let (Some(depart), Some(seconde), Some(telechargeur)) = (
            depart,
            &mut self.vue_partagee.seconde,
            self.vue_partagee.telechargeur.as_ref(),
        ) else {
            return action;
        };
        let reglage = self.reglage.facteurs();
        let demande = seconde.afficher(
            &mut droite,
            &depart,
            telechargeur,
            &mut self.hauteur,
            reglage,
            interrupteurs,
        );
        match demande {
            Some(DemandeDroite::Fermer) => {
                self.vue_partagee.ecarter(&mut self.hauteur);
                ui.ctx().request_repaint();
            }
            Some(DemandeDroite::Montrer(id)) => {
                self.demander_la_seconde_photo(ui.ctx(), &id);
                ui.ctx().request_repaint();
            }
            Some(DemandeDroite::PlacerDepuisUnePhoto) => {
                self.hauteur.placer_depuis_une_photo();
                ui.ctx().request_repaint();
            }
            None => {}
        }
        action
    }

    /// Après le dessin : un geste de cette image (visée, Ctrl+Z…) peut ouvrir ou fermer le panneau à la suivante.
    pub(crate) fn redessiner_si_la_vue_partagee_change(&mut self, contexte: &Context) {
        self.hauteur.actualiser();
        if self.vue_partagee_voulue() != self.vue_partagee.ouverte() {
            contexte.request_repaint();
        }
    }
}

fn creer_le_rendu(cadre: &eframe::Frame) {
    if let Some(rendu) = cadre.wgpu_render_state() {
        let second = SecondRendu(RenduPhoto::new(&rendu.device, rendu.target_format));
        rendu.renderer.write().callback_resources.insert(second);
    }
}

/// Retire le rendu de la photo de droite : sa mémoire graphique est rendue.
fn liberer_le_rendu(cadre: &eframe::Frame) {
    if let Some(rendu) = cadre.wgpu_render_state() {
        rendu
            .renderer
            .write()
            .callback_resources
            .remove::<SecondRendu>();
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Event, Id, PointerButton, Pos2, RawInput, vec2};
    use eframe::egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor, wgpu};
    use geo::geodesie::LonLat;
    use services::panoramax::Voisine;

    use super::*;
    use crate::photo::carte_dates::Legende;
    use crate::photo::essais::{fiche_a_360, photo_prete_pour_essai};
    use crate::photo::rendu_photo::hors_ecran::{image, lire_image, peripherique};
    use crate::photo::rendu_photo::{Cible, Panneau, RappelPhoto};
    use crate::photo::vignettes::Vignettes;
    use crate::photo::visionneuse::Outils;

    pub(super) fn noter_le_bouton(ui: &Ui, nom: &str, rect: Rect) {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::NULL.with(("bouton_de_droite", nom)), rect));
    }

    fn voisine(id: &str) -> Option<Voisine> {
        Some(Voisine {
            id: id.to_owned(),
            position: fiche_a_360(None).position,
        })
    }

    /// Fiche `id`, entre `precedente` et `suivante`, à `est_en_degres` de longitude de la photo de départ.
    fn fiche(id: &str, precedente: &str, suivante: &str, est_en_degres: f64) -> Photo {
        let base = fiche_a_360(Some(0.0));
        Photo {
            id: id.to_owned(),
            precedente: voisine(precedente).filter(|v| !v.id.is_empty()),
            suivante: voisine(suivante).filter(|v| !v.id.is_empty()),
            position: LonLat {
                lon: base.position.lon + est_en_degres,
                lat: base.position.lat,
            },
            ..base
        }
    }

    fn depart() -> Photo {
        fiche("depart", "avant", "apres", 0.0)
    }

    fn apres() -> Photo {
        fiche("apres", "depart", "plus_loin", 0.0002)
    }

    fn direction(cap: f64) -> Direction {
        Direction {
            cap,
            elevation: -5.0,
        }
    }

    /// Mesure active avec la première visée depuis la photo de départ, vers le nord-est.
    fn hauteur_avec_une_visee() -> SessionHauteur {
        let mut hauteur = SessionHauteur::default();
        hauteur.mesures.definir_active(true);
        hauteur.mesures.poser_visee(&depart(), direction(20.0));
        hauteur.mesures.actualiser(&hauteur.preparations);
        hauteur
    }

    fn voulue(hauteur: &SessionHauteur, affichee: &Photo, vue: &VuePartagee) -> bool {
        est_voulue(hauteur, Some(affichee), false, false, vue.ecartee.as_ref())
    }

    #[test]
    fn le_panneau_n_est_voulu_que_si_tout_s_y_prete() {
        let mut hauteur = hauteur_avec_une_visee();
        let vue = VuePartagee::default();
        assert!(voulue(&hauteur, &depart(), &vue));
        assert!(
            !est_voulue(&hauteur, None, false, false, None),
            "sans photo"
        );
        let photo = depart();
        assert!(
            !est_voulue(&hauteur, Some(&photo), true, false, None),
            "photo dans la colonne"
        );
        assert!(
            !est_voulue(&hauteur, Some(&photo), false, true, None),
            "fiches en cours"
        );
        assert!(!voulue(&hauteur, &apres(), &vue), "autre photo");
        let seule = fiche("depart", "", "", 0.0);
        assert!(!voulue(&hauteur, &seule, &vue), "photo sans voisine");
        hauteur.mesures.definir_active(false);
        assert!(!voulue(&hauteur, &depart(), &vue), "mesure arrêtée");
    }

    #[test]
    fn la_triangulation_ferme_le_panneau_et_annuler_le_rouvre() {
        let mut hauteur = hauteur_avec_une_visee();
        let vue = VuePartagee::default();
        hauteur
            .mesures
            .poser_visee_de_droite(&apres(), direction(340.0), 1);
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert!(!voulue(&hauteur, &depart(), &vue), "triangulation réussie");
        hauteur
            .mesures
            .poser_sommet(hauteur.preparations.calage(), "depart", 0, 3.0);
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert!(!voulue(&hauteur, &depart(), &vue), "sommet posé");
        hauteur.mesures.annuler();
        hauteur.mesures.annuler();
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert!(voulue(&hauteur, &depart(), &vue), "seconde visée annulée");
        hauteur.mesures.annuler();
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert!(!voulue(&hauteur, &depart(), &vue), "première visée annulée");
    }

    #[test]
    fn le_panneau_ecarte_revient_quand_on_revise_a_gauche() {
        let mut hauteur = hauteur_avec_une_visee();
        let mut vue = VuePartagee::default();
        vue.ecarter(&mut hauteur);
        vue.oublier_l_ecart_perime(&hauteur.mesures);
        assert!(!voulue(&hauteur, &depart(), &vue));
        hauteur.mesures.poser_visee(&depart(), direction(25.0));
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert!(voulue(&hauteur, &depart(), &vue));
        hauteur.mesures.tout_effacer();
        vue.oublier_l_ecart_perime(&hauteur.mesures);
        assert!(vue.ecartee.is_none(), "plus de première visée");
    }

    #[test]
    fn fermer_le_panneau_retire_la_visee_refusee() {
        let mut hauteur = hauteur_avec_une_visee();
        // Visée parallèle à la première : refusée.
        hauteur
            .mesures
            .poser_visee_de_droite(&apres(), direction(20.0), 1);
        hauteur.mesures.actualiser(&hauteur.preparations);
        let visees = |hauteur: &SessionHauteur| {
            let mesure = hauteur.mesures.courante().expect("une mesure");
            mesure.saisie.visees.len()
        };
        assert_eq!(visees(&hauteur), 2);
        let mut vue = VuePartagee::default();
        vue.ecarter(&mut hauteur);
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert_eq!(visees(&hauteur), 1);
        assert!(!voulue(&hauteur, &depart(), &vue), "le panneau reste fermé");
        // Une première visée qui croiserait la visée refusée rouvre le panneau au lieu de trianguler.
        hauteur.mesures.poser_visee(&depart(), direction(45.0));
        hauteur.mesures.actualiser(&hauteur.preparations);
        assert!(voulue(&hauteur, &depart(), &vue));
        hauteur.mesures.annuler();
        hauteur.mesures.annuler();
        assert_eq!(visees(&hauteur), 2, "annulable");
    }

    #[test]
    fn le_panneau_s_ouvre_sur_la_suivante_sinon_sur_la_precedente() {
        let mut hauteur = hauteur_avec_une_visee();
        let ouverte = |hauteur: &SessionHauteur, depart: &Photo| {
            photo_a_l_ouverture(depart, hauteur, None).expect("une voisine")
        };
        assert_eq!(ouverte(&hauteur, &depart()), "apres");
        let derniere = fiche("depart", "avant", "", 0.0);
        assert_eq!(ouverte(&hauteur, &derniere), "avant", "fin de séquence");
        // Visée refusée après coup sur une photo plus éloignée : c'est elle qu'il faut corriger.
        let plus_loin = fiche("plus_loin", "apres", "", 0.0004);
        hauteur
            .mesures
            .poser_visee_de_droite(&plus_loin, direction(20.0), 1);
        assert_eq!(ouverte(&hauteur, &depart()), "plus_loin", "visée refusée");
        let proposee =
            |hauteur: &SessionHauteur| photo_a_l_ouverture(&depart(), hauteur, Some("proposee"));
        assert_eq!(
            proposee(&hauteur).as_deref(),
            Some("plus_loin"),
            "à corriger"
        );
        hauteur.mesures.annuler();
        assert_eq!(ouverte(&hauteur, &depart()), "apres", "visée annulée");
        assert_eq!(proposee(&hauteur).as_deref(), Some("proposee"));
    }

    /// Séquence de photos `p0` à `p12`, tous les 4,9 m vers le nord ; `p4` n'a pas de cap.
    fn sequence() -> Vec<Photo> {
        (0..=12)
            .map(|n: i32| {
                let mut photo = fiche(
                    &format!("p{n}"),
                    &format!("p{}", n - 1),
                    &format!("p{}", n + 1),
                    0.0,
                );
                photo.position.lat += f64::from(n) * 4.9 / 111_200.0;
                if n == 4 {
                    photo.cap = None;
                }
                photo
            })
            .collect()
    }

    #[test]
    fn les_photos_candidates_sont_celles_connues_et_proches_de_la_sequence() {
        let sequence = sequence();
        let candidates = |depart: usize, connues: &[usize]| -> Vec<String> {
            let chercher = |id: &str| {
                let connue = connues.iter().find(|&&n| sequence[n].id == id)?;
                Some(sequence[*connue].clone())
            };
            let trouvees = photos_candidates(&sequence[depart], chercher);
            trouvees.into_iter().map(|photo| photo.id).collect()
        };
        assert_eq!(
            candidates(2, &[0, 1, 3, 4, 5, 6]),
            ["p3", "p5", "p6", "p1", "p0"]
        );
        assert_eq!(
            candidates(2, &[3, 5]),
            ["p3"],
            "la chaîne s'arrête à p4, inconnue"
        );
        let toutes: Vec<usize> = (0..=12).collect();
        assert_eq!(candidates(0, &toutes).last().unwrap(), "p8", "40 m au plus");
    }

    #[test]
    fn la_photo_proposee_n_est_pas_toujours_la_suivante() {
        let sequence = sequence();
        let proposee = |elevation: f64| {
            let mut hauteur = SessionHauteur::default();
            hauteur.mesures.definir_active(true);
            let vers = Direction {
                cap: 31.0,
                elevation,
            };
            hauteur.mesures.poser_visee(&sequence[0], vers);
            hauteur.mesures.actualiser(&hauteur.preparations);
            let candidates = &sequence[1..];
            let photo = hauteur
                .mesures
                .meilleure_photo_suivante(&hauteur.preparations, candidates);
            photo.map(|photo| photo.id.clone())
        };
        // Pied à 11,7 m : 10 m devant et 6 m à droite. Vu de `p3`, 5 m après lui, il croise la première visée à angle droit.
        assert_eq!(proposee(-9.7).as_deref(), Some("p3"));
        assert_eq!(
            proposee(5.0),
            None,
            "au-dessus de l'horizon : distance inconnue"
        );
    }

    #[test]
    fn les_boutons_sautent_la_photo_de_depart_et_s_arretent_aux_bouts() {
        let depart = depart();
        let choisir = |courante: &Photo, sens| cible(courante, &depart, sens);
        assert_eq!(choisir(&depart, Sens::Avant).as_deref(), Some("apres"));
        assert_eq!(choisir(&depart, Sens::Arriere).as_deref(), Some("avant"));
        assert_eq!(choisir(&apres(), Sens::Avant).as_deref(), Some("plus_loin"));
        assert_eq!(choisir(&apres(), Sens::Arriere).as_deref(), Some("avant"));
        let avant = fiche("avant", "", "depart", 0.0);
        assert_eq!(choisir(&avant, Sens::Avant).as_deref(), Some("apres"));
        assert_eq!(choisir(&avant, Sens::Arriere), None, "début de séquence");
        let premiere = fiche("depart", "", "apres", 0.0);
        assert_eq!(cible(&apres(), &premiere, Sens::Arriere), None);
    }

    fn client() -> Arc<services::ClientWeb> {
        let application = services::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        Arc::new(services::ClientWeb::new(application, None))
    }

    /// La vue partagée dessinée image après image, sans application : la photo de départ à gauche, la suivante à droite.
    struct Banc {
        contexte: Context,
        gauche: PhotoOuverte,
        droite: SecondePhoto,
        telechargeur: Telechargeur,
        hauteur: SessionHauteur,
        mouvement: Mouvement,
        vignettes: Vignettes,
        temps: f64,
        /// Rotation demandée par les touches de la carte détachée.
        rotation_de_la_carte: f64,
        /// Moitiés de la dernière image.
        zones: [Rect; 2],
    }

    impl Banc {
        fn nouveau(hauteur: SessionHauteur) -> Self {
            let contexte = Context::default();
            let mut gauche = photo_prete_pour_essai(Some(0.0));
            gauche.fiche = depart();
            let telechargeur = Telechargeur::new(client(), contexte.clone());
            let mut droite = SecondePhoto::nouvelle("depart".to_owned(), None);
            let prete = PhotoPrete {
                fiche: apres(),
                sd: Some(image(64, 32, |_, _| [0, 0, 0])),
            };
            droite.montrer(prete, 1, &hauteur, 1.2, 2048);
            let mut banc = Self {
                contexte,
                gauche,
                droite,
                telechargeur,
                hauteur,
                mouvement: Mouvement::default(),
                vignettes: Vignettes::new(client()),
                temps: 0.0,
                rotation_de_la_carte: 0.0,
                zones: [Rect::NOTHING; 2],
            };
            for _ in 0..3 {
                banc.image(Vec::new());
            }
            banc
        }

        fn image(&mut self, evenements: Vec<Event>) -> Option<DemandeDroite> {
            self.temps += 0.05;
            let entree = RawInput {
                events: evenements,
                time: Some(self.temps),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 600.0))),
                ..RawInput::default()
            };
            let telechargeur = &self.telechargeur;
            let (gauche, droite, hauteur) = (&mut self.gauche, &mut self.droite, &mut self.hauteur);
            let (mouvement, vignettes, zones) =
                (&mut self.mouvement, &mut self.vignettes, &mut self.zones);
            let rotation_de_la_carte = self.rotation_de_la_carte;
            let mut demande = None;
            let mut sortie = self.contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    let moities = Moities::de(ui);
                    *zones = [moities.gauche, moities.droite];
                    let interrupteurs = Interrupteurs {
                        vue_partagee: true,
                        clavier_a_droite: moities.pointeur_a_droite,
                        rotation_de_la_carte,
                        ..Interrupteurs::default()
                    };
                    let action = visionneuse::afficher(
                        &mut moitie(ui, "photo_de_gauche", moities.gauche),
                        gauche,
                        Outils {
                            telechargeur,
                            vignettes,
                            legende: Legende::default(),
                            instance: None,
                            nom_du_lieu: None,
                            reglage: &mut ReglageImage::default(),
                            capture: &mut Capture::default(),
                            sig: &mut crate::sig::SessionSig::default(),
                            masque_fiche: false,
                            zone_photo: &mut None,
                            parcelle: None,
                        },
                        hauteur,
                        mouvement,
                        Dosage::default(),
                        interrupteurs,
                    );
                    assert!(
                        !matches!(action, Some(ActionVisionneuse::Aller(_))),
                        "la photo de départ ne change pas"
                    );
                    demande = droite.afficher(
                        &mut moitie(ui, "photo_de_droite", moities.droite),
                        &depart(),
                        telechargeur,
                        hauteur,
                        [1.0, 1.0],
                        interrupteurs,
                    );
                });
            });
            sortie.textures_delta.clear();
            demande
        }

        fn cliquer(&mut self, p: Pos2) -> Option<DemandeDroite> {
            self.image(pointeur(p, None));
            self.image(pointeur(p, Some(true)));
            self.image(pointeur(p, Some(false)))
        }

        fn lacets(&self) -> [f64; 2] {
            let droite = self.droite.photo.as_ref().expect("photo de droite");
            [self.gauche.vue.lacet, droite.vue.lacet]
        }

        fn visees(&self) -> Vec<String> {
            let mesure = self.hauteur.mesures.courante().expect("une mesure");
            let visees = mesure.saisie.visees.iter();
            visees.map(|v| v.fiche.id.clone()).collect()
        }

        fn bouton(&self, nom: &str) -> Pos2 {
            let id = Id::NULL.with(("bouton_de_droite", nom));
            self.contexte
                .data(|d| d.get_temp::<Rect>(id))
                .expect("bouton affiché")
                .center()
        }
    }

    fn pointeur(p: Pos2, bouton: Option<bool>) -> Vec<Event> {
        let mut evenements = vec![Event::PointerMoved(p)];
        if let Some(appuye) = bouton {
            evenements.push(Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed: appuye,
                modifiers: Modifiers::NONE,
            });
        }
        evenements
    }

    fn touche(key: Key) -> Vec<Event> {
        vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    }

    /// Point sous l'horizon d'une moitié.
    fn au_sol(zone: Rect) -> Pos2 {
        zone.center() + vec2(0.0, 80.0)
    }

    #[test]
    fn chaque_panneau_vise_avec_sa_propre_photo() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        let [gauche, droite] = banc.zones;
        banc.cliquer(au_sol(droite));
        assert_eq!(banc.visees(), ["depart", "apres"], "clic à droite");
        banc.hauteur.mesures.annuler();
        let avant = premiere_visee(&banc.hauteur.mesures);
        banc.cliquer(au_sol(gauche));
        assert_eq!(banc.visees(), ["depart"], "clic à gauche");
        assert_ne!(premiere_visee(&banc.hauteur.mesures), avant, "corrigée");
    }

    #[test]
    fn un_clic_sur_la_barre_de_droite_ne_vise_pas() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        for (bouton, attendue) in [("Suivante ▶", "plus_loin"), ("◀ Précédente", "avant")] {
            let demande = banc.cliquer(banc.bouton(bouton));
            assert!(matches!(demande, Some(DemandeDroite::Montrer(id)) if id == attendue));
        }
        let fermer = banc.bouton("×");
        assert!(matches!(banc.cliquer(fermer), Some(DemandeDroite::Fermer)));
        assert_eq!(banc.visees(), ["depart"]);
    }

    #[test]
    fn les_fleches_ne_tournent_que_le_panneau_survole() {
        for survole in [0, 1] {
            let mut banc = Banc::nouveau(hauteur_avec_une_visee());
            banc.image(pointeur(banc.zones[survole].center(), None));
            let avant = banc.lacets();
            banc.image(touche(Key::ArrowRight));
            for _ in 0..5 {
                banc.image(Vec::new());
            }
            let apres = banc.lacets();
            assert_ne!(apres[survole], avant[survole], "panneau {survole}");
            assert_eq!(apres[1 - survole], avant[1 - survole], "panneau {survole}");
        }
    }

    #[test]
    fn haut_bas_et_espace_ne_changent_pas_la_photo_de_depart() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        for key in [Key::ArrowUp, Key::ArrowDown, Key::Space] {
            // Le banc refuse toute action « Aller ».
            banc.image(touche(key));
        }
        let interrupteurs = Interrupteurs {
            vue_partagee: true,
            ..Interrupteurs::default()
        };
        let entree = RawInput {
            events: touche(Key::ArrowUp),
            ..RawInput::default()
        };
        let mut sortie = Context::default().run_ui(entree, |ui| {
            let clavier = visionneuse::clavier_de_la_carte(
                ui,
                &banc.gauche,
                (
                    &mut SessionHauteur::default(),
                    &mut crate::sig::SessionSig::default(),
                ),
                &mut Mouvement::default(),
                Dosage::default(),
                interrupteurs,
            );
            assert!(clavier.action.is_none(), "depuis la carte détachée");
        });
        sortie.textures_delta.clear();
    }

    /// Échap dans une fenêtre, vue partagée ouverte et photo en plein écran. Rend vrai si le panneau de droite est écarté,
    /// et vrai si la touche reste pour les autres.
    fn echap(capture: &Capture, reglage: &ReglageImage) -> [bool; 2] {
        let contexte = Context::default();
        let telechargeur = Telechargeur::new(client(), contexte.clone());
        let mut vue = VuePartagee {
            ecartee: None,
            seconde: Some(SecondePhoto::nouvelle("depart".to_owned(), None)),
            telechargeur: Some(telechargeur),
            generation: 0,
        };
        let mut hauteur = hauteur_avec_une_visee();
        let entree = RawInput {
            events: touche(Key::Escape),
            ..RawInput::default()
        };
        let mut reste = false;
        let mut sortie = contexte.run_ui(entree, |ui| {
            vue.ecarter_si_echap(ui.ctx(), &mut hauteur, capture, reglage);
            let interrupteurs = Interrupteurs {
                vue_partagee: true,
                plein_ecran: true,
                ..Interrupteurs::default()
            };
            let clavier = visionneuse::clavier_de_la_carte(
                ui,
                &photo_prete_pour_essai(Some(0.0)),
                (&mut hauteur, &mut crate::sig::SessionSig::default()),
                &mut Mouvement::default(),
                Dosage::default(),
                interrupteurs,
            );
            reste = clavier.action.is_some();
        });
        sortie.textures_delta.clear();
        [vue.ecartee.is_some(), reste]
    }

    #[test]
    fn echap_ferme_le_panneau_de_droite_sans_quitter_le_plein_ecran() {
        let ferme = echap(&Capture::default(), &ReglageImage::default());
        assert_eq!(ferme, [true, false]);
    }

    #[test]
    fn echap_est_laissee_au_menu_ou_au_panneau_ouvert_sous_la_barre() {
        let mut capture = Capture::default();
        capture.menu_ouvert = true;
        assert_eq!(echap(&capture, &ReglageImage::default()), [false, true]);
        let reglage = ReglageImage {
            ouvert: true,
            ..ReglageImage::default()
        };
        assert_eq!(echap(&Capture::default(), &reglage), [false, true]);
    }

    #[test]
    fn la_photo_de_droite_est_tournee_vers_l_objet_sans_toucher_la_gauche() {
        let mut hauteur = hauteur_avec_une_visee();
        assert!(hauteur.regard_a_l_arrivee(&depart()).is_some());
        let banc = Banc::nouveau(hauteur);
        let [gauche, droite] = banc.lacets();
        // L'objet, au nord-est du départ, est au nord-ouest de la photo suivante, plus à l'est.
        assert!(droite < -0.1, "{droite}");
        assert_eq!(gauche, 0.0, "la vue de gauche ne bouge pas");
        let champ = banc.droite.photo.as_ref().unwrap().vue.champ_vertical;
        assert_eq!(champ, 1.2);
    }

    #[test]
    fn les_fleches_de_la_carte_detachee_ne_tournent_que_la_photo_de_depart() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        let avant = banc.lacets();
        banc.rotation_de_la_carte = 1.0;
        for _ in 0..5 {
            banc.image(Vec::new());
        }
        let apres = banc.lacets();
        assert_ne!(apres[0], avant[0], "photo de départ");
        assert_eq!(apres[1], avant[1], "photo de droite");
    }

    #[test]
    fn le_second_clic_d_un_double_clic_ne_vise_pas() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        let point = au_sol(banc.zones[1]);
        // Le premier clic a visé à gauche, avant que le panneau s'ouvre sous le pointeur.
        for appuye in [true, false] {
            let entree = RawInput {
                events: pointeur(point, Some(appuye)),
                time: Some(banc.temps),
                ..RawInput::default()
            };
            let _sortie = banc.contexte.run_ui(entree, |_| {});
        }
        banc.cliquer(point);
        assert_eq!(banc.visees(), ["depart"]);
    }

    #[test]
    fn un_clic_sur_le_message_ou_le_fond_de_la_barre_ne_vise_pas() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        let boutons = banc.bouton("◀ Précédente");
        // Le message est sous les boutons, le fond de la barre à leur gauche.
        for point in [
            boutons + vec2(0.0, 24.0),
            pos2(banc.zones[1].left() + MARGE_BARRE + 2.0, boutons.y),
        ] {
            banc.cliquer(point);
            assert_eq!(banc.visees(), ["depart"], "{point:?}");
        }
    }

    #[test]
    fn le_pied_vise_reste_a_l_ecran_dans_la_moitie_de_gauche() {
        let photo = photo_prete_pour_essai(Some(0.0));
        let seule = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 600.0));
        let moitie = couper(seule)[0];
        let au_centre = direction(2.0);
        assert_eq!(rotation_vers_le_pied(&photo, moitie, au_centre), None);
        // Visé vers le bord de la photo seule, le pied sort de la moitié : il revient au centre.
        let au_bord = direction(0.7 * photo.vue.champ_vertical.to_degrees());
        let cadre = Cadre::de_la_photo(&photo, seule, 2.0).unwrap();
        assert!(seule.contains(cadre.vers_ecran(au_bord).unwrap()));
        let angle = rotation_vers_le_pied(&photo, moitie, au_bord).expect("pied hors de vue");
        assert!((angle.to_degrees() - au_bord.cap).abs() < 1e-9, "{angle}");
        // Derrière la caméra : par le plus court chemin.
        let derriere = rotation_vers_le_pied(&photo, moitie, direction(200.0)).unwrap();
        assert!((derriere.to_degrees() + 160.0).abs() < 1e-9, "{derriere}");
    }

    #[test]
    fn le_message_suit_la_photo_de_droite() {
        let mut banc = Banc::nouveau(hauteur_avec_une_visee());
        let consigne = "Cliquez au même pied sur cette photo";
        assert_eq!(banc.droite.message(&banc.hauteur), consigne);
        let visee = premiere_visee(&banc.hauteur.mesures).unwrap();
        banc.droite.proposee = Some(("apres".to_owned(), visee));
        let proposition = banc.droite.message(&banc.hauteur);
        assert!(proposition.starts_with("Photo proposée"), "{proposition}");
        banc.hauteur.mesures.poser_visee(&depart(), direction(30.0));
        let message = banc.droite.message(&banc.hauteur);
        assert_eq!(message, consigne, "autre première visée");
        banc.hauteur.mesures.annuler();
        // Visée parallèle à la première : refusée.
        banc.hauteur
            .mesures
            .poser_visee_de_droite(&apres(), direction(20.0), 1);
        banc.hauteur.mesures.actualiser(&banc.hauteur.preparations);
        let refus = banc.droite.message(&banc.hauteur);
        assert!(refus.contains("essayez une autre photo"), "{refus}");
        // Une autre photo n'a pas été visée : le refus ne la concerne pas.
        let mut montrer = |fiche: Photo| {
            let prete = PhotoPrete { fiche, sd: None };
            banc.droite.montrer(prete, 2, &banc.hauteur, 1.2, 2048);
            banc.droite.message(&banc.hauteur)
        };
        assert_eq!(montrer(fiche("plus_loin", "apres", "", 0.0004)), consigne);
        let sans_cap = Photo {
            cap: None,
            ..fiche("sans_cap", "apres", "", 0.0004)
        };
        let message = montrer(sans_cap);
        assert!(message.contains("360°"), "{message}");
    }

    #[test]
    fn les_deux_rendus_gardent_chacun_leur_photo() {
        let Some((device, queue)) = peripherique() else {
            eprintln!("aucune carte graphique : essai ignoré");
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut ressources = CallbackResources::default();
        ressources.insert(RenduPhoto::new(&device, format));
        ressources.insert(SecondRendu(RenduPhoto::new(&device, format)));
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(64.0, 64.0));
        let ecran = ScreenDescriptor {
            size_in_pixels: [64, 64],
            pixels_per_point: 1.0,
        };
        let rouge = [255, 0, 0];
        let bleu = [0, 0, 255];
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (panneau, couleur) in [(Panneau::Principal, rouge), (Panneau::Second, bleu)] {
            let mut photo = match panneau {
                Panneau::Principal => photo_prete_pour_essai(Some(0.0)),
                Panneau::Second => PhotoOuverte::ouvrir_dans_le_second_panneau(apres(), 1, 2048),
            };
            photo = photo.avec_sd(Some(image(64, 32, |_, _| couleur)));
            let telechargeur = Telechargeur::new(client(), Context::default());
            photo.demander_les_images(&telechargeur, 1.0);
            assert_eq!(photo.panneau(), panneau);
            let rappel = RappelPhoto {
                panneau,
                cible: Cible::Principale,
                zone,
                parametres: photo.parametres(1.0, [64.0, 64.0]),
                table: photo.table(),
                envois: photo.envois(),
            };
            rappel.prepare(&device, &queue, &ecran, &mut encodeur, &mut ressources);
        }
        let principal = ressources.get::<RenduPhoto>().unwrap();
        let second = &ressources.get::<SecondRendu>().unwrap().0;
        for (rendu, couleur) in [(principal, rouge), (second, bleu)] {
            let pixels = lire_image(&device, &queue, [64, 64], |passe| {
                rendu.dessiner(passe, Cible::Principale);
            });
            assert_eq!(pixels[32 * 64 + 32][..3], couleur);
        }
    }

    #[test]
    fn fermer_conserve_le_telechargeur_et_avance_la_generation() {
        let mut vue = VuePartagee::default();
        assert!(!vue.fermer());
        assert_eq!(vue.generation, 0);
        assert!(vue.telechargeur.is_none());

        vue.assurer_telechargeur(&client(), &Context::default());
        vue.seconde = Some(SecondePhoto::nouvelle("depart".to_owned(), None));
        assert!(vue.fermer());
        assert!(vue.seconde.is_none());
        assert_eq!(vue.generation, 1);
        assert!(vue.telechargeur.is_some());
    }
}
