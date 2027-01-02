// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visionneuse de photo : gestes, commandes sur la photo, navigation au sol, touches.

use std::f64::consts::{FRAC_PI_2, PI};
use std::time::Instant;

use coeur::cadastre::Camera;
use coeur::hauteur::Direction;
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{
    Align2, Area, Color32, Context, CursorIcon, Event, FontId, Frame, Id, Key, Order, Pos2, Rect,
    Sense, Ui, ViewportId, vec2,
};
use eframe::egui_wgpu::Callback;

use crate::carte::parcelle_visee::{self, ParcelleVisee};
use crate::dessus::vue_dessus;
use crate::fenetre::appui_de_fermeture::{self, Surface};
use crate::historique;
use crate::mesures::dessin_hauteur::{self, Cadre, DroiteFixe};
use crate::mesures::dessin_largeur::{self, LoupeLargeur, TraceLargeur};
use crate::mesures::etiquettes::Etiquettes;
use crate::mesures::loupe::{Loupe, LoupeHauteur, Place, Traits, Visee};
use crate::mesures::mesure_hauteur::{SessionHauteur, hauteur_camera};
use crate::mesures::panneau_hauteur;
use crate::mesures::panneau_largeur;
use crate::mesures::panneau_releve;
use crate::mesures::releve::OutilPhoto;
use crate::photo::PhotoOuverte;
use crate::photo::barre_lecture;
use crate::photo::barre_photo::{self, Demande};
use crate::photo::capture::{self, Capture, Mode};
use crate::photo::carte_dates::{self, Legende};
use crate::photo::commandes_photo::{self, Ordre};
use crate::photo::dates;
use crate::photo::etiquette_instance;
use crate::photo::lecteur::{Commande, Lecteur};
use crate::photo::mouvement::{Dosage, FACTEUR_ZOOM_APPUI, Mouvement};
use crate::photo::navigation_sol::{self, Projection};
use crate::photo::reglage_image::{self, ReglageImage};
use crate::photo::rendu_photo::{Cible, Parametres, RappelPhoto};
use crate::photo::telechargement::{REGROUPEMENT, Telechargeur};
use crate::photo::vignettes::Vignettes;
use crate::photo::voisines::{Sens, voisine_dans_le_sens};
use crate::sig::{SessionSig, VueSig};
use crate::simulation::volet::Trait;
use crate::simulation::{self, Simulation};

/// Zoom par point de molette (facteur = exp(point × ce coefficient)).
const ZOOM_PAR_POINT: f32 = 0.0025;

/// Largeur de photo à partir de laquelle tout ce qui est posé dessus s'affiche : les deux groupes de boutons du haut, la
/// colonne de commandes, et la barre de lecture à côté de la carte des dates ; l'étiquette de l'instance demande plus (essai
/// `tout_s_affiche_sur_la_plus_petite_photo`). La vue partagée, coupée en deux, en demande davantage.
pub const LARGEUR_MIN: f32 = 540.0;

/// Gris posé sur la photo de départ de la vue partagée (composantes prémultipliées ; valeur de départ, à ajuster à
/// l'essai).
const VOILE_DU_DEPART: Color32 = Color32::from_rgba_premultiplied(25, 25, 25, 155);

/// Ce que l'utilisateur demande à l'application.
pub enum ActionVisionneuse {
    /// Ouvrir la photo d'identifiant donné (UUID entier).
    Aller(String),
    /// Au bout de la séquence, continuer sur cette photo d'une autre séquence (UUID entier).
    ChangerDeSequence(String),
    /// Touche tenue : défiler dans ce sens, sans attendre une photo qui tarde.
    Defiler(Sens),
    /// La touche ne peut plus rien ouvrir : la séquence s'arrête là dans ce sens.
    BoutDeSequence(Sens),
    /// Passer en plein écran ou en sortir.
    PleinEcran,
    /// Basculer l'interrupteur « Suivre le cap ».
    SuivreLeCap,
    /// Ouvrir ou fermer le profil en travers.
    Profil,
    /// Allumer ou éteindre la vue du dessus.
    VueDuDessus,
    /// Masquer ou montrer le véhicule dans la photo.
    VehiculeMasque,
    /// Commande du lecteur de séquence (la barre de lecture).
    Lecteur(Commande),
}

/// Interrupteurs de l'application que la visionneuse affiche.
#[derive(Clone, Copy, Default)]
pub struct Interrupteurs {
    pub plein_ecran: bool,
    pub suivre_le_cap: bool,
    /// La vue du dessus est allumée.
    pub vue_du_dessus: bool,
    /// Bouton « Masquer le véhicule » allumé.
    pub masque_allume: bool,
    /// Le véhicule de cette photo peut être masqué.
    pub masque_possible: bool,
    /// Le bouton est allumé et les photos voisines sont prêtes à masquer le véhicule.
    pub vehicule_masque: bool,
    /// La fenêtre du profil en travers est ouverte.
    pub profil: bool,
    /// Lecture de la séquence, en cours ou en pause ; `None` si elle est arrêtée.
    pub lecteur: Option<Lecteur>,
    /// Vitesse de lecture choisie, en photos par seconde.
    pub vitesse_lecture: u32,
    /// Sens dans lequel la barre d'espace change de photo.
    pub sens_espace: Sens,
    /// Photo dans la colonne, la carte étant en grand : ni outils, ni curseurs, ni visée ; la navigation reste.
    pub reduite: bool,
    /// Rotation des touches ← et → tenues dans la fenêtre de la carte détachée (voir [`ClavierDeLaCarte`]).
    pub rotation_de_la_carte: f64,
    /// Vrai lorsqu'une saisie de texte ou une fenêtre modale/menu bloque les raccourcis clavier de la photo.
    pub saisie_texte: bool,
    /// La visionneuse est coupée en deux pour viser le même pied : la photo de départ ne change pas.
    pub vue_partagee: bool,
    /// Vue partagée, pointeur sur la photo de droite : les touches qui tournent et zooment sont pour elle.
    pub clavier_a_droite: bool,
}

/// Ce que la visionneuse emprunte à l'application pour charger des images.
pub struct Outils<'a> {
    pub telechargeur: &'a Telechargeur,
    pub vignettes: &'a mut Vignettes,
    /// Lieu de la photo et pont sous elle, une fois trouvés.
    pub legende: Legende<'a>,
    /// Nom de l'instance Panoramax qui publie la photo, si sa fiche la donne.
    pub instance: Option<&'a str>,
    /// Luminosité et contraste de la photo.
    pub reglage: &'a mut ReglageImage,
    /// Captures de la photo.
    /// Nom donné à la capture, tiré du lieu de la photo s'il est connu.
    pub nom_du_lieu: Option<&'a str>,
    pub capture: &'a mut Capture,
    /// Couche SIG affichée et recalée dans la photo.
    pub sig: &'a mut crate::sig::SessionSig,
    /// Capture pour fiche PDF en cours : masque les barres, le disque au sol, la carte des dates et les halos de recalage.
    pub masque_fiche: bool,
    /// Rectangle occupé par la photo dans la fenêtre principale, mis à jour à chaque image.
    pub zone_photo: &'a mut Option<Rect>,
    /// Parcelle cadastrale visée, si son numéro est à afficher dans la photo.
    pub parcelle: Option<&'a ParcelleVisee>,
}

/// Mouvement de la vue, son dosage et l'état de la fenêtre, pour les gestes, les touches et les commandes.
struct Navigation<'a> {
    mouvement: &'a mut Mouvement,
    dosage: Dosage,
    mesure_active: bool,
    plein_ecran: bool,
    suivre_le_cap: bool,
    rotation_de_la_carte: f64,
    saisie_texte: bool,
    /// Un objet SIG est en cours de recalage : les flèches le déplacent au lieu de tourner la vue.
    recalage_sig: bool,
    vue_partagee: bool,
    sens_espace: Sens,
    /// Les touches qui tournent et zooment sont pour cette photo.
    clavier: bool,
}

impl<'a> Navigation<'a> {
    fn nouvelle(
        mouvement: &'a mut Mouvement,
        dosage: Dosage,
        interrupteurs: Interrupteurs,
        mesure_active: bool,
    ) -> Self {
        Self {
            mouvement,
            dosage,
            mesure_active,
            plein_ecran: interrupteurs.plein_ecran,
            suivre_le_cap: interrupteurs.suivre_le_cap,
            rotation_de_la_carte: interrupteurs.rotation_de_la_carte,
            saisie_texte: interrupteurs.saisie_texte,
            recalage_sig: false,
            vue_partagee: interrupteurs.vue_partagee,
            sens_espace: interrupteurs.sens_espace,
            clavier: !interrupteurs.clavier_a_droite,
        }
    }
}

/// Vrai si le panneau « Luminosité / Contraste » ou le menu « Capture » retient les touches de la fenêtre de `contexte` :
/// seulement dans la fenêtre principale, qui le montre, et tant qu'une photo y est ouverte.
pub fn panneau_retient_le_clavier(
    contexte: &Context,
    photo_ouverte: bool,
    reglage: &ReglageImage,
    capture: &Capture,
) -> bool {
    photo_ouverte
        && contexte.viewport_id() == ViewportId::ROOT
        && (reglage.ouvert || capture.menu_ouvert)
}

/// Ce que demandent les touches de la photo pressées dans la fenêtre de la carte détachée.
#[derive(Default)]
pub struct ClavierDeLaCarte {
    pub action: Option<ActionVisionneuse>,
    /// Rotation demandée (-1, 0 ou +1), à donner à la visionneuse par [`Interrupteurs`].
    pub rotation: f64,
}

/// Lit dans la fenêtre de la carte (celle de `ui`) les mêmes touches que la visionneuse dans la sienne.
pub fn clavier_de_la_carte(
    ui: &Ui,
    photo: &PhotoOuverte,
    (hauteur, sig): (&mut SessionHauteur, &mut SessionSig),
    mouvement: &mut Mouvement,
    dosage: Dosage,
    interrupteurs: Interrupteurs,
) -> ClavierDeLaCarte {
    let mesure_active = hauteur.outil().is_some();
    let mut navigation = Navigation::nouvelle(mouvement, dosage, interrupteurs, mesure_active);
    if hauteur.outil() == Some(OutilPhoto::Simulation) {
        // Avant la rotation, que les mêmes flèches commandent
        hauteur
            .simulation
            .prendre_les_fleches(ui, navigation.saisie_texte);
    }
    ClavierDeLaCarte {
        rotation: rotation_demandee(ui, &navigation),
        action: touches(ui, photo, hauteur, sig, &mut navigation),
    }
}

/// Affiche la photo et ses commandes ; retourne la navigation demandée.
pub fn afficher(
    ui: &mut Ui,
    photo: &mut PhotoOuverte,
    outils: Outils,
    hauteur: &mut SessionHauteur,
    mouvement: &mut Mouvement,
    dosage: Dosage,
    interrupteurs: Interrupteurs,
) -> Option<ActionVisionneuse> {
    let panneau_ouvert = outils.reglage.ouvert || outils.capture.menu_ouvert;
    appui_de_fermeture::suivre(ui.ctx(), Surface::Photo, panneau_ouvert);
    if orienter_a_l_arrivee(photo, hauteur) {
        mouvement.arreter();
    }
    let reduite = interrupteurs.reduite;
    let mut action = None;
    let taille = vec2(ui.available_width(), ui.available_height().max(80.0));
    let (zone, reponse) = ui.allocate_exact_size(taille, Sense::click_and_drag());
    *outils.zone_photo = Some(zone);
    #[cfg(test)]
    tests::noter_la_zone(ui, zone);
    let rapport = f64::from(zone.width() / zone.height());
    photo.demander_les_images(outils.telechargeur, rapport);
    if let Some(reste) = photo.reste_avant_une_demande(Instant::now()) {
        ui.ctx().request_repaint_after(reste);
    }
    let (cadre, trace, trace_largeur) = cadre_et_traces(photo, zone, rapport, hauteur, !reduite);
    // Avant les mesures : au survol d'un curseur ou d'une droite, leur flèche remplace la main.
    if affichable(photo) && reponse.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    let curseur_de_hauteur = dessin_hauteur::saisir(
        ui,
        trace.as_ref(),
        reponse.contains_pointer(),
        &mut hauteur.mesures,
        hauteur.preparations.calage(),
    );
    let curseur_de_largeur = dessin_largeur::saisir(
        ui,
        trace_largeur.as_ref(),
        cadre.as_ref(),
        reponse.contains_pointer(),
        &mut hauteur.mesures,
    );
    let outil_simulation = hauteur.outil() == Some(OutilPhoto::Simulation);
    let masque = outils
        .capture
        .masque()
        .or_else(|| outils.masque_fiche.then_some(Mode::Fiche));
    let volet_montre = outil_simulation
        && !reduite
        && masque.is_none()
        && affichable(photo)
        && hauteur.simulation.volet_voulu();
    let mut volet = volet_montre.then(|| {
        let couvert = bord_du_panneau(ui.ctx(), interrupteurs.plein_ecran);
        Trait::nouveau(&hauteur.simulation, zone, couvert)
    });
    let sur_le_volet = volet
        .as_mut()
        .is_some_and(|volet| volet.saisir(ui, &mut hauteur.simulation));
    hauteur.simulation.volet.coupe = volet.as_ref().map(Trait::part);
    // À gauche du volet, les objets ne se voient pas : ils ne se saisissent pas
    let du_cote_du_projet = volet.as_ref().is_none_or(|volet| {
        ui.input(|i| i.pointer.interact_pos())
            .is_none_or(|p| p.x >= volet.x)
    });
    let trace_de_controle = outil_simulation
        && !reduite
        && simulation::gestes::saisir(
            ui,
            cadre.as_ref(),
            // Survolée, et non seulement sous le pointeur : une barre posée dessus garde ses appuis
            reponse.hovered() && du_cote_du_projet,
            &mut hauteur.simulation,
        );
    let curseurs = curseur_de_hauteur || curseur_de_largeur || trace_de_controle || sur_le_volet;
    let mut navigation =
        Navigation::nouvelle(mouvement, dosage, interrupteurs, hauteur.outil().is_some());
    if navigation.mesure_active || reduite {
        outils.sig.terminer_recalage();
    }
    navigation.recalage_sig = outils.sig.recalage_en_cours();
    navigation.saisie_texte |= panneau_ouvert;
    if outil_simulation && !reduite {
        // Avant la vue, que les mêmes flèches tournent
        hauteur
            .simulation
            .prendre_les_fleches(ui, navigation.saisie_texte);
    }
    // Sur un curseur de mesure, la molette le règle ; sur un objet de la simulation ou le volet, elle zoome, sauf tenus
    let molette_prise = curseur_de_hauteur
        || curseur_de_largeur
        || (curseurs && ui.input(|i| i.pointer.any_down()));
    let pris = GestesPris {
        glisser: curseurs,
        molette: molette_prise,
    };
    gerer_gestes(ui, photo, zone, &reponse, pris, &mut navigation);
    let dates = (affichable(photo) && !interrupteurs.vue_partagee)
        .then(|| dates::dates(photo))
        .flatten();
    let encart = dates
        .as_ref()
        .map(|dates| carte_dates::preparer(ui, zone, dates, outils.legende));
    let sur_carte = dates
        .as_ref()
        .zip(encart.as_ref())
        .is_some_and(|(dates, encart)| encart.pointeur_dessus(ui, zone, dates.passages.len()));
    let largeur_encart = encart.as_ref().map_or(0.0, carte_dates::Encart::largeur);
    let message = outils
        .capture
        .message()
        .map(str::to_owned)
        .or_else(|| outils.sig.consigne_recalage().map(str::to_owned))
        .or_else(|| message_du_haut(photo, hauteur).filter(|_| !interrupteurs.vue_partagee));
    // L'instance occupe la place du message quand il n'y en a pas. En vue partagée, la photo de départ reste muette : c'est
    // sur celle de droite que l'on vise.
    let instance = outils
        .instance
        .filter(|_| message.is_none() && !interrupteurs.vue_partagee);
    let place_de_la_barre = (outil_simulation
        && !reduite
        && masque.is_none()
        && !interrupteurs.vue_partagee
        && affichable(photo)
        && hauteur.simulation.outils_montres())
    .then(|| barre_lecture::rectangle(zone, largeur_encart))
    .flatten()
    .map(|barre| {
        let avec_l_avant = hauteur.simulation.peut_voir_l_avant();
        simulation::barre_affichage::place(zone, barre, avec_l_avant)
    });
    let sur_barre = !interrupteurs.vue_partagee
        && barre_lecture::pointeur_dessus(ui, zone, largeur_encart)
        || place_de_la_barre
            .zip(ui.input(|i| i.pointer.interact_pos()))
            .is_some_and(|(place, p)| place.contains(p))
        || instance.is_some_and(|instance| {
            etiquette_instance::pointeur_dessus(
                ui,
                zone,
                instance,
                photo.fiche.producteur.as_deref(),
            )
        });
    let barre_preparee = (!reduite).then(|| barre_photo::preparer(ui, zone, message.as_deref()));
    let sur_outils = commandes_photo::pointeur_dessus(ui, zone)
        || barre_preparee
            .as_ref()
            .is_some_and(|b| b.pointeur_dessus(ui))
        || sur_barre;
    let sur_commandes = sur_carte
        || (sur_outils && !reduite)
        || appui_de_fermeture::en_cours(ui.ctx(), Surface::Photo);
    let avait_triangulation = hauteur
        .mesures
        .courante()
        .is_some_and(|m| m.calcul.triangulation.is_ok());
    let a_vise = viser_au_clic(
        ui,
        photo,
        &reponse,
        cadre,
        curseurs || sur_commandes || reduite,
        hauteur,
    );
    if outil_simulation && masque.is_none() && !(curseurs || sur_commandes || reduite) {
        pointer_au_clic(ui, photo, &reponse, cadre, &mut hauteur.simulation);
    }
    // Les gestes ont pu changer la vue ou la mesure : le dessin suit dans la même image.
    hauteur.actualiser();
    if a_vise
        && !hauteur.releve.actif()
        && !avait_triangulation
        && let Some(mesure) = hauteur.mesures.courante()
        && mesure.calcul.triangulation.is_ok()
        && let Some(premiere) = mesure.saisie.visees.first()
        && premiere.fiche.id != photo.fiche.id
    {
        action = Some(ActionVisionneuse::Aller(premiere.fiche.id.clone()));
    }
    let (cadre, trace, trace_largeur) = cadre_et_traces(photo, zone, rapport, hauteur, !reduite);
    let facteurs = outils.reglage.facteurs();
    let vehicule_masque =
        interrupteurs.vehicule_masque && masquage_permis(hauteur, outils.sig, masque);
    let parametres = Parametres {
        reglage: facteurs,
        vehicule_masque,
        ..photo.parametres(rapport, taille_en_pixels(ui, zone))
    };
    dessiner_photo(ui, photo, zone, parametres);
    if interrupteurs.vue_partagee && masque.is_none() {
        // Déjà visée : grisée sous sa croix, pour montrer que c'est dans l'autre photo qu'il faut cliquer.
        ui.painter_at(zone).rect_filled(zone, 0.0, VOILE_DU_DEPART);
    }
    let image_seule = masque == Some(Mode::ImageSeule);
    let en_visee = hauteur.viserait_dans(&photo.fiche.id)
        && !reduite
        && masque.is_none()
        && trace.is_none()
        && !curseurs
        && !sur_commandes
        && !reponse.dragged();
    if en_visee && reponse.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    let mut pointeur_sig = false;
    if let Some(cadre) = cadre.filter(|_| !image_seule) {
        let interactif_sig =
            !reduite && !hauteur.outil().is_some() && !sur_commandes && masque.is_none();
        let vue_sig = VueSig {
            photo: &photo.fiche,
            cadre: &cadre,
            calage: hauteur.preparations.calage(),
            hauteur_camera: hauteur_camera(&hauteur.preparations, &photo.fiche),
        };
        let clavier_libre = !saisie_texte_active(ui, navigation.saisie_texte);
        pointeur_sig =
            outils
                .sig
                .afficher_dans_photo(ui, &vue_sig, &reponse, interactif_sig, clavier_libre);
        let mut etiquettes = Etiquettes::default();
        if interrupteurs.vue_partagee {
            etiquettes.masquer(Some(zone));
        }
        let etiquettes = dessiner_mesures(
            ui,
            photo,
            &cadre,
            trace.as_ref(),
            hauteur,
            (facteurs, en_visee),
            etiquettes,
        );
        dessiner_largeurs(
            ui,
            photo,
            &cadre,
            trace_largeur.as_ref(),
            hauteur,
            facteurs,
            etiquettes,
        );
        if outil_simulation && masque != Some(Mode::Fiche) {
            let peintre = ui.painter_at(zone);
            simulation::dessin::dessiner(&peintre, &cadre, &hauteur.simulation, &photo.fiche.id);
        }
        // Pas de cote sur les captures
        if outil_simulation && masque.is_none() && !reduite {
            simulation::cote::dessiner(ui, &cadre, &hauteur.simulation, &photo.fiche.id);
        }
        let sans_geste = !(curseurs || sur_commandes || reponse.dragged());
        if outil_simulation && masque.is_none() && !reduite && sans_geste && reponse.hovered() {
            // Sans loupe : elle cachait la route au moment de pointer (demande de l'auteur).
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if let Some(parcelle) = outils.parcelle {
            let camera = Camera {
                position: photo.fiche.position,
                hauteur: vue_sig.hauteur_camera,
                cap: cadre.cap_mesure,
                id_photo: &photo.fiche.id,
                calage: hauteur.preparations.calage(),
            };
            parcelle.dessiner_dans_la_photo(&ui.painter_at(zone), &cadre, &camera);
        }
    }
    if let Some(volet) = &volet {
        volet.dessiner(ui);
    }
    if outils.parcelle.is_some() && affichable(photo) && masque.is_none() && !reduite {
        parcelle_visee::dessiner_croix(&ui.painter_at(zone), zone.center());
    }
    let navigable = reduite || !hauteur.outil().is_some();
    if navigable && affichable(photo) && !image_seule && masque != Some(Mode::Fiche) {
        let projection = Projection {
            vue: photo.vue,
            zone,
            rapport,
        };
        let a_ouvrir = navigation_sol::afficher(
            ui,
            photo,
            &projection,
            &reponse,
            sur_commandes || pointeur_sig,
        );
        action = action.or(a_ouvrir.map(ActionVisionneuse::Aller));
    }
    if let Some((dates, encart)) = dates
        .as_ref()
        .zip(encart)
        .filter(|_| !image_seule && masque != Some(Mode::Fiche))
    {
        let a_ouvrir = encart.afficher(ui, zone, dates, outils.vignettes);
        action = action.or(a_ouvrir.map(ActionVisionneuse::Aller));
    }
    // Pendant une capture ou sur la petite photo, ni barres d'outils, ni colonne de commandes, ni barre de lecture.
    if masque.is_none()
        && let Some(preparee) = barre_preparee.as_ref()
    {
        let lecture = barre_lecture::Etat {
            lecteur: interrupteurs.lecteur,
            vitesse: interrupteurs.vitesse_lecture,
            arriere: photo.fiche.precedente.is_some(),
            avant: photo.fiche.suivante.is_some(),
        };
        if !interrupteurs.vue_partagee {
            let commande = barre_lecture::afficher(ui, zone, largeur_encart, &lecture);
            action = action.or(commande.map(ActionVisionneuse::Lecteur));
        } else {
            barre_lecture::fermer_selecteur(ui);
        }
        if let Some(instance) = instance {
            etiquette_instance::afficher(ui, zone, instance, photo.fiche.producteur.as_deref());
        }
        let barre = BarreDuHaut {
            message: message.as_deref(),
            preparee,
            nom_du_lieu: outils.nom_du_lieu,
            plein_ecran: navigation.plein_ecran,
            affichable: affichable(photo),
            vehicule_masque,
            masque_allume: interrupteurs.masque_allume,
            masque_possible: interrupteurs.masque_possible,
            vue_du_dessus: interrupteurs.vue_du_dessus,
            profil: interrupteurs.profil,
        };
        action = action.or(barre_du_haut(
            ui,
            photo,
            zone,
            &barre,
            (hauteur, outils.sig),
            (&mut *outils.reglage, &mut *outils.capture),
        ));
        action = action.or(commandes(ui, photo, zone, &mut navigation));
    } else {
        barre_lecture::fermer_selecteur(ui);
        if reduite {
            outils.reglage.ouvert = false;
            outils.capture.menu_ouvert = false;
        }
    }
    if affichable(photo) && hauteur.simulation.peint(&photo.fiche.id) {
        // Toujours, captures comprises ; à gauche des commandes quand elles sont là.
        let commandes_visibles =
            masque.is_none() && !reduite && commandes_photo::zone_assez_grande(zone);
        let retrait = if commandes_visibles {
            commandes_photo::largeur_occupee()
        } else {
            0.0
        };
        simulation::dessin::mention(&ui.painter_at(zone), zone, retrait);
    }
    let montre_le_cadre = hauteur
        .simulation
        .export
        .cadre_a_montrer(ui.ctx().cumulative_pass_nr());
    if outil_simulation && montre_le_cadre && affichable(photo) && masque.is_none() {
        let champ = photo.vue.champ_vertical;
        simulation::dessin::cadre_de_l_export(&ui.painter_at(zone), zone, champ);
    }
    let avant_tenu = place_de_la_barre.is_some_and(|place| {
        let saisie = navigation.saisie_texte;
        simulation::barre_affichage::afficher(ui, place, &mut hauteur.simulation, saisie)
    });
    if hauteur.simulation.tenir_l_avant(avant_tenu) {
        ui.ctx().request_repaint();
    }
    action = action.or(touches(ui, photo, hauteur, outils.sig, &mut navigation));
    if affichable(photo) && navigation.mouvement.en_cours() {
        ui.ctx().request_repaint();
    }
    // Les envois à la carte graphique se font au dessin, par étapes, et la vue du dessus ne voit que ce qui est envoyé.
    if affichable(photo) && photo.envois_en_attente() {
        ui.ctx().request_repaint_after(REGROUPEMENT);
    }
    let attendre = hauteur.simulation.calcul_en_attente();
    outils
        .capture
        .avancer(ui.ctx(), zone, &photo.fiche.id, attendre);
    action
}

/// Passage entre la photo et l'écran pour la vue actuelle, trace de la mesure de hauteur courante et trace de la droite
/// de largeur en cours sur la photo (aucune trace sans `avec_traces`).
fn cadre_et_traces(
    photo: &PhotoOuverte,
    zone: Rect,
    rapport: f64,
    hauteur: &SessionHauteur,
    avec_traces: bool,
) -> (
    Option<Cadre>,
    Option<dessin_hauteur::Trace>,
    Option<TraceLargeur>,
) {
    let cadre = Cadre::de_la_photo(photo, zone, rapport);
    if !avec_traces {
        return (cadre, None, None);
    }
    let largeur_hd = dessin_hauteur::largeur_hd(photo.fiche.dimensions.map(|d| d.0));
    let trace = cadre.and_then(|cadre| {
        dessin_hauteur::trace_de_la_mesure_courante(
            &cadre,
            &hauteur.mesures,
            &hauteur.preparations,
            &photo.fiche.id,
            largeur_hd,
        )
    });
    let trace_largeur = cadre.and_then(|cadre| {
        let apercu = hauteur.mesures.apercu(largeur_hd)?;
        Some(TraceLargeur::nouvelle(&cadre, &apercu)).filter(|t| t.photo() == photo.fiche.id)
    });
    (cadre, trace, trace_largeur)
}

/// La mesure de hauteur demande une photo à 360° qui a son cap.
pub(crate) fn peut_mesurer(photo: &PhotoOuverte) -> bool {
    photo.est_a_360() && photo.fiche.cap_de_mesure().is_some()
}

/// À l'arrivée sur une photo pendant une mesure, tourne la vue vers l'objet (le champ est gardé) ; vrai si la vue
/// vient d'être orientée.
fn orienter_a_l_arrivee(photo: &mut PhotoOuverte, hauteur: &mut SessionHauteur) -> bool {
    let (Some(direction), Some(cap)) = (
        hauteur.regard_a_l_arrivee(&photo.fiche),
        photo.fiche.cap_de_mesure(),
    ) else {
        return false;
    };
    orienter_vers(photo, direction, cap);
    true
}

/// Tourne la vue vers la direction brute `direction` d'une photo de cap `cap` (degrés) ; le champ est gardé.
pub(crate) fn orienter_vers(photo: &mut PhotoOuverte, direction: Direction, cap: f64) {
    photo.vue = Vue {
        lacet: normaliser_angle((direction.cap - cap).to_radians()),
        tangage: direction
            .elevation
            .to_radians()
            .clamp(-FRAC_PI_2, FRAC_PI_2),
        ..photo.vue
    };
}

/// Clic qui pose une visée. Le second clic d'un double clic n'en pose pas : la photo a pu changer sous le pointeur après
/// le premier (vue partagée qui s'ouvre ou se ferme, retour sur la première photo).
pub(crate) fn clic_de_visee(reponse: &eframe::egui::Response) -> bool {
    reponse.clicked() && !reponse.double_clicked()
}

/// Un clic simple pendant la mesure vise le pied à l'endroit cliqué. Vrai si une visée a été posée.
fn viser_au_clic(
    ui: &Ui,
    photo: &PhotoOuverte,
    reponse: &eframe::egui::Response,
    cadre: Option<Cadre>,
    curseurs: bool,
    hauteur: &mut SessionHauteur,
) -> bool {
    if !hauteur.pointage().active() || curseurs || !clic_de_visee(reponse) {
        return false;
    }
    if let (Some(cadre), Some(point)) = (cadre, reponse.interact_pointer_pos()) {
        let direction: Direction = cadre.depuis_ecran(point);
        let pose = hauteur.viser(&photo.fiche, direction);
        ui.ctx().request_repaint();
        return pose;
    }
    false
}

/// Un clic simple pendant la simulation ajoute un point à la liste en cours.
fn pointer_au_clic(
    ui: &Ui,
    photo: &PhotoOuverte,
    reponse: &eframe::egui::Response,
    cadre: Option<Cadre>,
    simulation: &mut Simulation,
) {
    if !clic_de_visee(reponse) {
        return;
    }
    if let (Some(cadre), Some(point)) = (cadre, reponse.interact_pointer_pos()) {
        simulation.pointer(&photo.fiche.id, cadre.depuis_ecran(point));
        ui.ctx().request_repaint();
    }
}

/// Loupe de la visée sous le pointeur.
fn loupe_de_visee(ui: &Ui, photo: &PhotoOuverte, cadre: &Cadre, reglage: [f32; 2]) {
    let pointeur = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|p| cadre.zone.contains(*p));
    let largeur = dessin_hauteur::largeur_hd(photo.fiche.dimensions.map(|d| d.0));
    if let Some(loupe) = Loupe::nouvelle(
        ui.ctx(),
        cadre,
        pointeur.map(|ecran| Visee {
            ecran,
            place: Place::AGauche,
            molette: false,
        }),
        largeur,
    ) {
        loupe
            .avec_reglage(reglage)
            .dessiner(ui, photo, cadre, &Traits::visee());
    }
}

/// Dessins de la mesure sur la photo : droite et curseurs, pointillés et croix de la mesure courante ; mesures faites, avec
/// leurs valeurs, même outil arrêté.
/// Rend les étiquettes posées, ajoutées à `etiquettes`, que celles des largeurs éviteront.
pub(crate) fn dessiner_mesures(
    ui: &Ui,
    photo: &PhotoOuverte,
    cadre: &Cadre,
    trace: Option<&dessin_hauteur::Trace>,
    hauteur: &SessionHauteur,
    (reglage, en_visee): ([f32; 2], bool),
    mut etiquettes: Etiquettes,
) -> Etiquettes {
    let peintre = ui.painter_at(cadre.zone);
    let calage = hauteur.preparations.calage();
    let courante = hauteur
        .mesures
        .indice_courante()
        .filter(|_| hauteur.mesures.active());
    let fixes: Vec<DroiteFixe> = hauteur
        .mesures
        .liste()
        .iter()
        .enumerate()
        .filter(|(indice, _)| Some(*indice) != courante)
        .filter_map(|(_, mesure)| {
            let verticale = mesure.calcul.verticale(&photo.fiche.id)?;
            let hauteurs = mesure.calcul.hauteurs_acceptees();
            DroiteFixe::nouvelle(cadre, calage, verticale, hauteurs)
        })
        .collect();
    let etiqueter_les_fixes = |etiquettes: &mut Etiquettes| {
        for fixe in &fixes {
            fixe.etiqueter(&peintre, etiquettes);
        }
    };
    for fixe in &fixes {
        fixe.dessiner(&peintre);
    }
    if !hauteur.pointage().active() {
        etiqueter_les_fixes(&mut etiquettes);
        return etiquettes;
    }
    if let Some(pointage) = hauteur.pointage_en_cours() {
        let traces = pointage.traces_dans(&hauteur.preparations, &photo.fiche);
        dessin_hauteur::dessiner_traces(&peintre, cadre, &traces);
        if trace.is_none()
            && let Some(visee) = pointage.courante().and_then(|m| m.visee(&photo.fiche.id))
        {
            dessin_hauteur::dessiner_croix(&peintre, cadre, visee.direction);
        }
    }
    if let Some(trace) = trace {
        let contexte = (photo, &hauteur.mesures, calage);
        let loupe = LoupeHauteur::nouvelle(ui.ctx(), cadre, trace, photo)
            .map(|loupe| loupe.avec_reglage(reglage));
        etiquettes.masquer(loupe.as_ref().map(LoupeHauteur::zone));
        dessin_hauteur::dessiner_droite(&peintre, ui.ctx(), trace, &mut etiquettes);
        etiqueter_les_fixes(&mut etiquettes);
        if let Some(loupe) = loupe {
            loupe.dessiner(ui, cadre, trace, contexte);
        }
        return etiquettes;
    }
    etiqueter_les_fixes(&mut etiquettes);
    if en_visee {
        loupe_de_visee(ui, photo, cadre, reglage);
    }
    etiquettes
}

/// Dessins de la largeur : les largeurs faites sur cette photo, la droite en cours, ses poignées et la loupe d'une poignée.
fn dessiner_largeurs(
    ui: &Ui,
    photo: &PhotoOuverte,
    cadre: &Cadre,
    trace: Option<&TraceLargeur>,
    hauteur: &SessionHauteur,
    reglage: [f32; 2],
    mut etiquettes: Etiquettes,
) {
    let peintre = ui.painter_at(cadre.zone);
    let fixes = hauteur.mesures.fixes_sur(&photo.fiche.id);
    dessin_largeur::dessiner_fixes(&peintre, cadre, &fixes);
    if !hauteur.mesures.largeur_active() {
        dessin_largeur::etiqueter_les_fixes(&peintre, cadre, &fixes, &mut etiquettes);
        return;
    }
    let largeur_hd = dessin_hauteur::largeur_hd(photo.fiche.dimensions.map(|d| d.0));
    let loupe = LoupeLargeur::nouvelle(ui.ctx(), cadre, trace, largeur_hd)
        .map(|loupe| loupe.avec_reglage(reglage));
    etiquettes.masquer(loupe.as_ref().map(LoupeLargeur::zone));
    if let Some(trace) = trace {
        dessin_largeur::dessiner(&peintre, ui.ctx(), trace, &mut etiquettes);
    }
    dessin_largeur::etiqueter_les_fixes(&peintre, cadre, &fixes, &mut etiquettes);
    if let (Some(trace), Some(loupe)) = (trace, &loupe) {
        loupe.dessiner(ui, photo, cadre, trace);
    }
}

/// Message d'une ligne en haut de la photo : la consigne de la mesure en cours.
fn message_du_haut(photo: &PhotoOuverte, hauteur: &SessionHauteur) -> Option<String> {
    if hauteur.outil() == Some(OutilPhoto::Simulation) {
        return Some(hauteur.simulation.consigne(peut_mesurer(photo)));
    }
    if hauteur.releve.actif() {
        return Some(if peut_mesurer(photo) {
            panneau_releve::consigne(hauteur).to_owned()
        } else {
            "Le relevé demande une photo à 360° qui a son cap".to_owned()
        });
    }
    if hauteur.mesures.active() {
        return Some(panneau_hauteur::consigne(&hauteur.mesures).to_owned());
    }
    if hauteur.mesures.largeur_active() {
        return Some(if peut_mesurer(photo) {
            panneau_largeur::consigne(&hauteur.mesures).to_owned()
        } else {
            "La mesure de largeur demande une photo à 360° qui a son cap".to_owned()
        });
    }
    None
}

/// Ce que la barre du haut affiche en dehors des mesures.
struct BarreDuHaut<'a> {
    message: Option<&'a str>,
    preparee: &'a barre_photo::BarrePreparee,
    /// Nom donné à la capture, s'il est connu.
    nom_du_lieu: Option<&'a str>,
    plein_ecran: bool,
    /// La photo est affichée : on peut la capturer.
    affichable: bool,
    /// La photo est affichée véhicule masqué.
    vehicule_masque: bool,
    masque_allume: bool,
    masque_possible: bool,
    /// La vue du dessus est allumée.
    vue_du_dessus: bool,
    /// La fenêtre du profil en travers est ouverte.
    profil: bool,
}

/// Barre d'outils en haut de la photo : mesure de hauteur, annuler, refaire, tout effacer, luminosité et contraste,
/// capture, plein écran ; avec le panneau et le menu qui s'ouvrent sous elle.
fn barre_du_haut(
    ui: &Ui,
    photo: &PhotoOuverte,
    zone: Rect,
    barre: &BarreDuHaut,
    (hauteur, sig): (&mut SessionHauteur, &mut SessionSig),
    (reglage, capture): (&mut ReglageImage, &mut Capture),
) -> Option<ActionVisionneuse> {
    let masque_suspendu = !masquage_permis(hauteur, sig, None);
    let mesures = &hauteur.mesures;
    let dossier_capture = capture
        .dossier_du_message()
        .filter(|_| capture.message() == barre.message)
        .map(std::path::Path::to_path_buf);
    let infobulle_message = dossier_capture
        .as_ref()
        .map(|d| format!("Ouvrir le dossier {}", d.display()));
    let etat = barre_photo::Etat {
        hauteur_possible: peut_mesurer(photo),
        hauteur_active: mesures.active(),
        largeur_possible: peut_mesurer(photo),
        largeur_active: mesures.largeur_active(),
        releve_possible: peut_mesurer(photo),
        releve_actif: hauteur.releve.actif(),
        simulation_possible: peut_mesurer(photo),
        simulation_active: hauteur.outil() == Some(OutilPhoto::Simulation),
        peut_annuler: historique::peut_annuler(hauteur, sig),
        peut_refaire: historique::peut_refaire(hauteur, sig),
        peut_tout_effacer: mesures.peut_tout_effacer(),
        profil_possible: true,
        profil_ouvert: barre.profil,
        // Allumée, la vue peut toujours être éteinte, même sur une photo qui ne s'y prête pas.
        dessus_possible: vue_dessus::possible(photo) || barre.vue_du_dessus,
        dessus_allume: barre.vue_du_dessus,
        masque_possible: barre.masque_possible,
        masque_allume: barre.masque_allume,
        masque_suspendu,
        image_modifiee: reglage.modifie(),
        capture_possible: barre.affichable,
        plein_ecran: barre.plein_ecran,
        sans_photo: false,
        message: None,
        infobulle_message: infobulle_message.as_deref(),
    };
    let reponse = barre.preparee.afficher(ui, zone, &etat);
    if reponse.survol_message && dossier_capture.is_some() {
        capture.maintenir_message();
    }
    if reponse.clic_message
        && let Some(dossier) = dossier_capture
        && let Err(e) = crate::enregistrer_sous::ouvrir_dossier(&dossier)
    {
        capture.signaler_erreur(e);
    }
    match reponse.demande {
        Some(Demande::Hauteur) => hauteur.basculer_l_outil(OutilPhoto::Hauteur),
        Some(Demande::Largeur) => hauteur.basculer_l_outil(OutilPhoto::Largeur),
        Some(Demande::Releve) => hauteur.basculer_l_outil(OutilPhoto::Releve),
        Some(Demande::Simulation) => hauteur.basculer_l_outil(OutilPhoto::Simulation),
        Some(Demande::Annuler) => historique::annuler(hauteur, sig),
        Some(Demande::Refaire) => historique::refaire(hauteur, sig),
        Some(Demande::ToutEffacer) => hauteur.mesures.tout_effacer(),
        Some(Demande::Profil) => return Some(ActionVisionneuse::Profil),
        Some(Demande::VueDuDessus) => return Some(ActionVisionneuse::VueDuDessus),
        Some(Demande::VehiculeMasque) => return Some(ActionVisionneuse::VehiculeMasque),
        Some(Demande::Image) => {
            reglage.ouvert = !reglage.ouvert;
            capture.menu_ouvert = false;
        }
        Some(Demande::Capture) => {
            capture.menu_ouvert = !capture.menu_ouvert;
            reglage.ouvert = false;
        }
        Some(Demande::PleinEcran) => return Some(ActionVisionneuse::PleinEcran),
        None => {}
    }
    // Panneaux ouverts sous le groupe de droite, alignés sur son bord droit.
    if let Some(bouton) = barre_photo::rectangle_du_bouton(zone, Demande::Image)
        && let Some(ancre) = barre_photo::coin_bas_droit_du_groupe(zone, Demande::Image)
    {
        reglage_image::afficher(ui, bouton, ancre, reglage);
    } else {
        reglage.ouvert = false;
    }
    if let Some(bouton) = barre_photo::rectangle_du_bouton(zone, Demande::Capture)
        && let Some(ancre) = barre_photo::coin_bas_droit_du_groupe(zone, Demande::Capture)
    {
        if let Some(mode) = capture::afficher_menu(ui, bouton, ancre, capture) {
            capture.demander(
                mode,
                &photo.fiche.id,
                barre.nom_du_lieu,
                barre.vehicule_masque,
            );
        }
    } else {
        capture.menu_ouvert = false;
    }
    // Colonne de la carte masquée : les commandes de la mesure sont dans un panneau sous le groupe de gauche.
    if barre.plein_ecran
        && let Some(coin) = barre.preparee.coin_sous_le_groupe_de_gauche()
    {
        if hauteur.mesures.active() {
            panneau_flottant_hauteur(ui, photo, coin, hauteur);
        }
        if hauteur.mesures.largeur_active() {
            panneau_flottant_largeur(ui, coin, hauteur);
        }
        if hauteur.outil() == Some(OutilPhoto::Simulation) {
            panneau_flottant_simulation(ui, coin, &mut hauteur.simulation);
        }
        if hauteur.releve.actif() {
            return panneau_flottant_du_releve(ui, coin, hauteur, sig)
                .map(ActionVisionneuse::Aller);
        }
    }
    None
}

/// Largeur du panneau flottant des commandes de hauteur, en points (valeur de départ, à ajuster à l'essai).
const LARGEUR_PANNEAU_HAUTEUR: f32 = 340.0;
/// Écart entre la barre du haut et le panneau flottant (valeur de départ, à ajuster à l'essai).
const ECART_PANNEAU_HAUTEUR: f32 = 6.0;

/// Panneau flottant des commandes de hauteur, son coin haut gauche sous `coin`, celui du groupe de gauche de la barre du
/// haut. Il n'a pas de liste des mesures : elle reste masquée avec la colonne de la carte.
fn panneau_flottant_hauteur(
    ui: &Ui,
    photo: &PhotoOuverte,
    coin: Pos2,
    hauteur: &mut SessionHauteur,
) {
    Area::new(Id::unique("panneau_flottant_hauteur"))
        .order(Order::Middle)
        .fixed_pos(coin + vec2(0.0, ECART_PANNEAU_HAUTEUR))
        .sense(Sense::click_and_drag())
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(LARGEUR_PANNEAU_HAUTEUR);
                panneau_hauteur::commandes_et_alertes(
                    ui,
                    &mut hauteur.mesures,
                    &mut hauteur.preparations,
                    photo,
                );
            });
        });
}

/// Panneau flottant des commandes de largeur, sous le groupe de gauche de la barre du haut, comme celui de la hauteur.
fn panneau_flottant_largeur(ui: &Ui, coin: Pos2, hauteur: &mut SessionHauteur) {
    Area::new(Id::unique("panneau_flottant_largeur"))
        .order(Order::Middle)
        .fixed_pos(coin + vec2(0.0, ECART_PANNEAU_HAUTEUR))
        .sense(Sense::click_and_drag())
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(LARGEUR_PANNEAU_HAUTEUR);
                panneau_largeur::commandes_et_bilan(ui, &mut hauteur.mesures);
            });
        });
}

/// Marge entre le bas du panneau de la simulation et celui de la fenêtre, et hauteur la plus petite qu'il garde quand il
/// défile (points) : choix de Visura.
const MARGE_SOUS_LE_PANNEAU: f32 = 6.0;
const HAUTEUR_MIN_DU_PANNEAU: f32 = 200.0;
const PANNEAU_DE_LA_SIMULATION: &str = "panneau_flottant_simulation";

/// Bord droit du panneau de la simulation flottant sur la photo, à l'image précédente.
fn bord_du_panneau(contexte: &Context, plein_ecran: bool) -> Option<f32> {
    let zone = contexte.memory(|m| m.area_rect(Id::unique(PANNEAU_DE_LA_SIMULATION)));
    zone.filter(|_| plein_ecran).map(|zone| zone.right())
}

/// Panneau flottant de la simulation : en-tête, étapes et pied fixes, contenu qui défile.
fn panneau_flottant_simulation(ui: &Ui, coin: Pos2, simulation: &mut Simulation) {
    let place = coin + vec2(0.0, ECART_PANNEAU_HAUTEUR);
    // D'après la place voulue et non celle obtenue : trop haut, egui remonte la zone, qui grandirait d'autant
    let bas = ui.ctx().content_rect().bottom() - MARGE_SOUS_LE_PANNEAU;
    let marges = 2.0 * f32::from(simulation::panneau::MARGE);
    let hauteur = (bas - place.y - marges).max(HAUTEUR_MIN_DU_PANNEAU);
    Area::new(Id::unique(PANNEAU_DE_LA_SIMULATION))
        .order(Order::Middle)
        .fixed_pos(place)
        .sense(Sense::click_and_drag())
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style())
                .inner_margin(simulation::panneau::MARGE)
                .show(ui, |ui| {
                    ui.set_width(simulation::panneau::largeur(ui.ctx()));
                    // egui borne d'office une zone flottante à 400 points.
                    ui.set_max_height(hauteur);
                    simulation::panneau::afficher(ui, simulation, Some(hauteur));
                });
        });
}

/// Panneau flottant de l'objet relevé, comme celui de la hauteur ; rend la photo à afficher pour une visée de plus.
fn panneau_flottant_du_releve(
    ui: &Ui,
    coin: Pos2,
    hauteur: &mut SessionHauteur,
    sig: &mut SessionSig,
) -> Option<String> {
    Area::new(Id::unique("panneau_flottant_releve"))
        .order(Order::Middle)
        .fixed_pos(coin + vec2(0.0, ECART_PANNEAU_HAUTEUR))
        .sense(Sense::click_and_drag())
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style())
                .show(ui, |ui| {
                    ui.set_width(LARGEUR_PANNEAU_HAUTEUR);
                    panneau_releve::afficher(ui, hauteur, sig)
                })
                .inner
        })
        .inner
}

/// Gestes et touches de la photo de droite de la vue partagée : glisser, molette, et, si le pointeur est sur elle
/// (`clavier`), rotation et zoom au clavier. Les autres touches restent à la photo de gauche.
pub(crate) fn piloter_la_seconde_photo(
    ui: &Ui,
    photo: &mut PhotoOuverte,
    zone: Rect,
    reponse: &eframe::egui::Response,
    mouvement: &mut Mouvement,
    interrupteurs: Interrupteurs,
) {
    let mut navigation = Navigation::nouvelle(mouvement, Dosage::default(), interrupteurs, true);
    navigation.clavier = interrupteurs.clavier_a_droite;
    // Les touches de la carte détachée tournent la photo de départ.
    navigation.rotation_de_la_carte = 0.0;
    gerer_gestes(
        ui,
        photo,
        zone,
        reponse,
        GestesPris::default(),
        &mut navigation,
    );
    if !navigation.clavier || saisie_texte_active(ui, navigation.saisie_texte) {
        return;
    }
    for ordre in ui.input(|i| ordres_du_clavier(i, false)) {
        if bouge_la_vue(ordre) {
            executer(ordre, photo, &mut navigation);
        }
    }
}

/// Ordre du clavier qui tourne ou zoome la vue.
fn bouge_la_vue(ordre: Ordre) -> bool {
    matches!(
        ordre,
        Ordre::QuartGauche
            | Ordre::QuartDroite
            | Ordre::DemiTour
            | Ordre::ZoomPlus
            | Ordre::ZoomMoins
    )
}

/// Gestes de la souris qui servent à un curseur ou à un objet posé sur la photo : la vue ne les suit pas.
#[derive(Clone, Copy, Default)]
struct GestesPris {
    glisser: bool,
    molette: bool,
}

/// Glisser pour tourner (avec élan au lâcher), molette pour zoomer vers le curseur, puis avance le mouvement en cours
/// (élan, rotation au clavier, rotation animée, zoom des boutons).
fn gerer_gestes(
    ui: &Ui,
    photo: &mut PhotoOuverte,
    zone: Rect,
    reponse: &eframe::egui::Response,
    pris: GestesPris,
    navigation: &mut Navigation,
) {
    if !affichable(photo) {
        if photo.erreur.is_some() {
            navigation.mouvement.arreter();
        }
        return;
    }
    if !pris.glisser {
        glisser(ui, photo, zone, reponse, navigation);
    }
    if !pris.molette && reponse.hovered() {
        zoomer_a_la_molette(ui, photo, &navigation.dosage);
    }
    let rotation_clavier = rotation_demandee(ui, navigation) + navigation.rotation_de_la_carte;
    let dt = ui.input(|i| f64::from(i.stable_dt));
    photo.vue = navigation.mouvement.avancer(
        photo.vue,
        dt,
        &navigation.dosage,
        rotation_clavier,
        photo.est_a_360(),
    );
}

fn saisie_texte_active(ui: &Ui, saisie_au_debut: bool) -> bool {
    saisie_au_debut || ui.ctx().text_edit_focused()
}

/// Rotation des touches ← et → tenues dans la fenêtre de `ui`, nulle pendant une saisie de texte.
fn rotation_demandee(ui: &Ui, navigation: &Navigation) -> f64 {
    if !navigation.clavier
        || navigation.recalage_sig
        || saisie_texte_active(ui, navigation.saisie_texte)
    {
        return 0.0;
    }
    let animee = navigation.mouvement.rotation_animee();
    ui.input(|i| rotation_au_clavier(i, animee))
}

fn glisser(
    ui: &Ui,
    photo: &mut PhotoOuverte,
    zone: Rect,
    reponse: &eframe::egui::Response,
    navigation: &mut Navigation,
) {
    if reponse.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    let hauteur_zone = f64::from(zone.height());
    if reponse.is_pointer_button_down_on() {
        navigation.mouvement.appuyer();
    }
    if reponse.dragged() {
        // egui ne reconnaît un glisser qu'après quelques points : le chemin déjà fait depuis l'appui est rattrapé,
        // pour que le point saisi reste sous la souris.
        let delta = if reponse.drag_started() {
            reponse.total_drag_delta().unwrap_or_default()
        } else {
            reponse.drag_delta()
        };
        photo.vue = navigation.mouvement.glisser(
            photo.vue,
            (f64::from(delta.x), f64::from(delta.y)),
            hauteur_zone,
            &navigation.dosage,
        );
    }
    if reponse.drag_stopped() && photo.est_a_360() {
        let vitesse = ui.input(|i| i.pointer.velocity());
        navigation.mouvement.lacher(
            photo.vue,
            (f64::from(vitesse.x), f64::from(vitesse.y)),
            hauteur_zone,
            &navigation.dosage,
            navigation.mesure_active,
        );
    }
}

/// Zoom neutre, centré sur l'écran : la direction regardée ne bouge pas, où que soit le pointeur.
fn zoomer_a_la_molette(ui: &Ui, photo: &mut PhotoOuverte, dosage: &Dosage) {
    let molette = ui.input(|i| i.smooth_scroll_delta.y);
    if molette != 0.0 {
        let facteur = (f64::from(molette * ZOOM_PAR_POINT) * dosage.zoom_molette).exp();
        photo.vue = photo.vue.zoomer(facteur);
    }
}

/// La photo est affichée : ni en chargement, ni en erreur.
pub(crate) fn affichable(photo: &PhotoOuverte) -> bool {
    !photo.en_chargement() && photo.erreur.is_none()
}

/// Le véhicule peut être masqué : pas quand on pointe un point quelconque de la photo (mesure de hauteur, relevé ou recalage
/// d'un objet SIG), car le sol reconstitué vient d'une autre photo, ni dans une fiche PDF, qui montre la photo telle quelle. Une mesure de
/// largeur le permet : le masque s'arrête alors avant la droite (`SousLeVehicule::limite`).
pub(crate) fn masquage_permis(
    hauteur: &SessionHauteur,
    sig: &SessionSig,
    capture: Option<Mode>,
) -> bool {
    !hauteur.pointage().active() && !sig.recalage_en_cours() && capture != Some(Mode::Fiche)
}

pub(crate) fn taille_en_pixels(ui: &Ui, zone: Rect) -> [f32; 2] {
    let pixels = ui.ctx().pixels_per_point();
    [zone.width() * pixels, zone.height() * pixels]
}

pub(crate) fn dessiner_photo(ui: &Ui, photo: &PhotoOuverte, zone: Rect, parametres: Parametres) {
    let peintre = ui.painter_at(zone);
    peintre.rect_filled(zone, 0.0, Color32::from_gray(24));
    if let Some(erreur) = &photo.erreur {
        peintre.text(
            zone.center(),
            Align2::CENTER_CENTER,
            erreur,
            FontId::proportional(15.0),
            Color32::from_rgb(0xf3, 0xa0, 0xa0),
        );
        return;
    }
    if photo.en_chargement() {
        peintre.text(
            zone.center(),
            Align2::CENTER_CENTER,
            "Chargement de la photo…",
            FontId::proportional(15.0),
            Color32::LIGHT_GRAY,
        );
        return;
    }
    let rappel = RappelPhoto {
        panneau: photo.panneau(),
        cible: Cible::Principale,
        zone,
        parametres,
        table: photo.table(),
        envois: photo.envois(),
    };
    peintre.add(Callback::new_paint_callback(zone, rappel));
}

/// Touche enfoncée à l'instant ; les répétitions d'une touche tenue ne comptent pas.
fn vient_d_etre_enfoncee(entree: &eframe::egui::InputState, touche: Key) -> bool {
    entree.events.iter().any(|evenement| {
        matches!(evenement, Event::Key { key, pressed: true, repeat: false, .. } if *key == touche)
    })
}

/// Sens de rotation des touches ← et → tenues (sans Maj, Ctrl ni Alt) : -1, 0 ou +1. Pendant une rotation animée,
/// seul un nouvel appui compte : relâcher Maj avant la flèche ne doit pas couper un quart de tour.
fn rotation_au_clavier(entree: &eframe::egui::InputState, rotation_animee: bool) -> f64 {
    let m = entree.modifiers;
    let nouvel_appui = [Key::ArrowLeft, Key::ArrowRight]
        .into_iter()
        .any(|touche| vient_d_etre_enfoncee(entree, touche));
    if m.shift || m.command || m.alt || (rotation_animee && !nouvel_appui) {
        return 0.0;
    }
    f64::from(
        i8::from(entree.key_down(Key::ArrowRight)) - i8::from(entree.key_down(Key::ArrowLeft)),
    )
}

/// Ordres des touches enfoncées à l'instant : Maj + flèches (quarts de tour, demi-tour), + et −, F11, Échap et C (suivre le cap).
fn ordres_du_clavier(entree: &eframe::egui::InputState, plein_ecran: bool) -> Vec<Ordre> {
    let m = entree.modifiers;
    if m.command || m.alt {
        return Vec::new();
    }
    let mut ordres = Vec::new();
    if m.shift {
        for (touche, ordre) in [
            (Key::ArrowLeft, Ordre::QuartGauche),
            (Key::ArrowRight, Ordre::QuartDroite),
            (Key::ArrowDown, Ordre::DemiTour),
        ] {
            if vient_d_etre_enfoncee(entree, touche) {
                ordres.push(ordre);
            }
        }
    }
    if [Key::Plus, Key::Equals]
        .into_iter()
        .any(|touche| vient_d_etre_enfoncee(entree, touche))
    {
        ordres.push(Ordre::ZoomPlus);
    }
    if vient_d_etre_enfoncee(entree, Key::Minus) {
        ordres.push(Ordre::ZoomMoins);
    }
    if vient_d_etre_enfoncee(entree, Key::F11)
        || (plein_ecran && vient_d_etre_enfoncee(entree, Key::Escape))
    {
        ordres.push(Ordre::PleinEcran);
    }
    if !m.shift && vient_d_etre_enfoncee(entree, Key::C) {
        ordres.push(Ordre::SuivreLeCap);
    }
    ordres
}

/// Ouverture de la voisine dans le sens `sens` ; au bout de la séquence, de la photo d'une autre qui prolonge la marche.
fn photo_dans_le_sens(photo: &PhotoOuverte, sens: Sens) -> Option<ActionVisionneuse> {
    if let Some(id) = voisine_dans_le_sens(&photo.fiche, sens) {
        return Some(ActionVisionneuse::Aller(id.to_owned()));
    }
    navigation_sol::relais(photo, sens)
        .map(|id| ActionVisionneuse::ChangerDeSequence(id.to_owned()))
}

/// Exécute un ordre venu du clavier ou des commandes ; le plein écran, « Suivre le cap » et le changement de photo sont des actions pour l'application.
fn executer(
    ordre: Ordre,
    photo: &PhotoOuverte,
    navigation: &mut Navigation,
) -> Option<ActionVisionneuse> {
    let (vue, dosage) = (photo.vue, navigation.dosage);
    let mouvement = &mut *navigation.mouvement;
    match ordre {
        Ordre::PleinEcran => return Some(ActionVisionneuse::PleinEcran),
        Ordre::SuivreLeCap => {
            // En l'allumant, la vue se tourne aussitôt vers le cap, comme les nouvelles photos le feront.
            if !navigation.suivre_le_cap && affichable(photo) && photo.est_a_360() {
                // Une rotation en cours ferait arriver à côté du cap.
                mouvement.arreter();
                mouvement.tourner_de(vue, -vue.lacet, &dosage);
            }
            return Some(ActionVisionneuse::SuivreLeCap);
        }
        Ordre::Suivante => return photo_dans_le_sens(photo, Sens::Avant),
        Ordre::Precedente => return photo_dans_le_sens(photo, Sens::Arriere),
        _ if !affichable(photo) => {}
        Ordre::ZoomPlus => mouvement.zoomer_de(FACTEUR_ZOOM_APPUI),
        Ordre::ZoomMoins => mouvement.zoomer_de(1.0 / FACTEUR_ZOOM_APPUI),
        _ if !photo.est_a_360() => {}
        Ordre::QuartGauche => mouvement.tourner_de(vue, -FRAC_PI_2, &dosage),
        Ordre::QuartDroite => mouvement.tourner_de(vue, FRAC_PI_2, &dosage),
        Ordre::DemiTour => mouvement.tourner_de(vue, PI, &dosage),
        Ordre::FaceAuCap => {
            // Une rotation en cours ferait arriver à côté du cap.
            mouvement.arreter();
            // Le lacet est dans ]-π, π] : la rotation prend le plus court chemin.
            mouvement.tourner_de(vue, -vue.lacet, &dosage);
        }
    }
    None
}

/// Commandes posées sur la photo ; retourne l'action demandée.
fn commandes(
    ui: &Ui,
    photo: &PhotoOuverte,
    zone: Rect,
    navigation: &mut Navigation,
) -> Option<ActionVisionneuse> {
    let etat = commandes_photo::Etat {
        affichable: affichable(photo),
        a_360: photo.est_a_360(),
        a_cap: photo.fiche.cap.is_some(),
        cap_regarde: photo.cap_regarde(),
        suivre_le_cap: navigation.suivre_le_cap,
        a_suivante: photo_dans_le_sens(photo, Sens::Avant).is_some(),
        a_precedente: photo_dans_le_sens(photo, Sens::Arriere).is_some(),
        vue_partagee: navigation.vue_partagee,
    };
    commandes_photo::afficher(ui, zone, &etat).and_then(|ordre| executer(ordre, photo, navigation))
}

/// Touches (sauf pendant une saisie de texte) : Ctrl+Z défait un geste de la mesure, Ctrl+Y ou Ctrl+Maj+Z le refait ; ← et → tournent (voir
/// `gerer_gestes`), Maj + flèches, + et −, F11 et C donnent des ordres ; ↑ passe à la photo suivante, ↓ à la
/// précédente, la barre d'espace à l'une ou l'autre selon le sens de lecture.
fn touches(
    ui: &Ui,
    photo: &PhotoOuverte,
    hauteur: &mut SessionHauteur,
    sig: &mut SessionSig,
    navigation: &mut Navigation,
) -> Option<ActionVisionneuse> {
    // Avant les ordres : Échap abandonne d'abord la tâche, puis seulement quitte le plein écran
    if hauteur.outil() == Some(OutilPhoto::Simulation) {
        hauteur.simulation.clavier(ui, navigation.saisie_texte);
    }
    if saisie_texte_active(ui, navigation.saisie_texte) {
        return None;
    }
    historique::raccourcis(ui, hauteur, sig);
    let mut action = None;
    for ordre in ui.input(|i| ordres_du_clavier(i, navigation.plein_ecran)) {
        if navigation.clavier || !bouge_la_vue(ordre) {
            action = action.or(executer(ordre, photo, navigation));
        }
    }
    if navigation.vue_partagee {
        return action;
    }
    action.or_else(|| voisine_au_clavier(ui, photo, navigation.sens_espace))
}

/// ↑ : photo suivante de la séquence ; ↓ : photo précédente, quelle que soit la direction regardée ; espace : l'une ou
/// l'autre, selon `sens_espace`. Un appui ouvre la voisine exacte, ou continue sur une autre séquence au bout de celle-ci ;
/// une touche tenue défile et s'arrête au bout.
fn voisine_au_clavier(
    ui: &Ui,
    photo: &PhotoOuverte,
    sens_espace: Sens,
) -> Option<ActionVisionneuse> {
    let (sens, tenue) = ui.input(|i| {
        let m = i.modifiers;
        let libre = !m.shift && !m.command && !m.alt;
        let (touche, sens) = if libre && i.key_pressed(Key::ArrowUp) {
            (Key::ArrowUp, Sens::Avant)
        } else if !m.command && !m.alt && i.key_pressed(Key::Space) {
            (Key::Space, sens_espace)
        } else if libre && i.key_pressed(Key::ArrowDown) {
            (Key::ArrowDown, Sens::Arriere)
        } else {
            return None;
        };
        Some((sens, !vient_d_etre_enfoncee(i, touche)))
    })?;
    let action = if tenue {
        voisine_dans_le_sens(&photo.fiche, sens).map(|_| ActionVisionneuse::Defiler(sens))
    } else {
        photo_dans_le_sens(photo, sens)
    };
    Some(action.unwrap_or(ActionVisionneuse::BoutDeSequence(sens)))
}

#[cfg(test)]
mod tests;
