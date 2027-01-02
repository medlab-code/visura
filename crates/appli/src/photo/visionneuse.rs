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
mod tests {
    use coeur::au_sol::PointSol;
    use eframe::egui::{CentralPanel, Modifiers, RawInput, Shape, ViewportInfo, pos2};
    use geo::geodesie::LonLat;
    use interface::theme::nombre;
    use services::panoramax::{Voisine, mois_annee};

    use coeur::simulation::objets::{BandeCyclable, Objet};

    use super::*;
    use crate::photo::PhotoProche;
    use crate::photo::essais::photo_pour_essai;

    const ZONE_ESSAI: &str = "zone_de_la_photo_pour_essai";
    const METRES_PAR_DEGRE_D_ESSAI: f64 = 111_320.0;

    /// Note la zone de la photo, que seule la visionneuse connaît, pour que les essais y placent leurs clics.
    pub(super) fn noter_la_zone(ui: &Ui, zone: Rect) {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::NULL.with(ZONE_ESSAI), zone));
    }

    fn voisine_vers(photo: &PhotoOuverte, d_lon: f64, d_lat: f64) -> Voisine {
        Voisine {
            id: "voisine".to_owned(),
            position: LonLat {
                lon: photo.fiche.position.lon + d_lon,
                lat: photo.fiche.position.lat + d_lat,
            },
        }
    }

    fn client_pour_essai() -> std::sync::Arc<services::ClientWeb> {
        std::sync::Arc::new(services::ClientWeb::new(
            services::Application {
                dossier_cache: "essai",
                agent: "essai",
            },
            None,
        ))
    }

    fn telechargeur(contexte: &Context) -> Telechargeur {
        Telechargeur::new(client_pour_essai(), contexte.clone())
    }

    /// Dessine une image de la visionneuse avec `entree` ; retourne l'action demandée.
    fn une_image(photo: &mut PhotoOuverte, entree: RawInput) -> Option<ActionVisionneuse> {
        let contexte = Context::default();
        let telechargeur = telechargeur(&contexte);
        let mut vignettes = Vignettes::new(client_pour_essai());
        let mut action = None;
        let mut sortie = contexte.run_ui(entree, |ui| {
            CentralPanel::default().show(ui, |ui| {
                action = afficher(
                    ui,
                    photo,
                    Outils {
                        telechargeur: &telechargeur,
                        vignettes: &mut vignettes,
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
                    &mut SessionHauteur::default(),
                    &mut Mouvement::default(),
                    Dosage::default(),
                    interrupteurs_d_essai(),
                );
            });
        });
        sortie.textures_delta.clear();
        action
    }

    /// Interrupteurs par défaut, lecture à 1× (comme au premier lancement).
    fn interrupteurs_d_essai() -> Interrupteurs {
        Interrupteurs {
            vitesse_lecture: 1,
            ..Interrupteurs::default()
        }
    }

    fn touche(key: Key) -> RawInput {
        RawInput {
            events: vec![eframe::egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: eframe::egui::Modifiers::NONE,
            }],
            ..RawInput::default()
        }
    }

    fn relachement(key: Key) -> eframe::egui::Event {
        eframe::egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn touche_avec_maj(key: Key) -> Vec<eframe::egui::Event> {
        vec![eframe::egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        }]
    }

    #[test]
    fn la_visionneuse_se_dessine_en_chargement_et_en_erreur() {
        let mut photo = photo_pour_essai(Some(10.0));
        assert!(photo.en_chargement());
        assert!(une_image(&mut photo, RawInput::default()).is_none());
        photo.erreur = Some("Cette photo ne peut pas être chargée : essai.".to_owned());
        assert!(une_image(&mut photo, RawInput::default()).is_none());
    }

    fn photo_avec_deux_voisines() -> PhotoOuverte {
        let mut photo = photo_pour_essai(Some(10.0));
        // La précédente est au nord (devant la photo, cap 10°), la suivante au sud (derrière).
        photo.fiche.precedente = Some(voisine_vers(&photo, 0.0, 0.0001));
        photo.fiche.precedente.as_mut().unwrap().id = "avant".to_owned();
        photo.fiche.suivante = Some(voisine_vers(&photo, 0.0, -0.0001));
        photo.fiche.suivante.as_mut().unwrap().id = "apres".to_owned();
        photo
    }

    fn identifiant(action: Option<ActionVisionneuse>) -> Option<String> {
        match action {
            Some(ActionVisionneuse::Aller(id)) => Some(id),
            _ => None,
        }
    }

    #[test]
    fn tout_s_affiche_sur_la_plus_petite_photo() {
        let contexte = Context::default();
        interface::theme::appliquer(&contexte);
        let mut largeur_utile = None;
        // Les polices ne servent qu'à partir de la seconde image.
        for _ in 0..2 {
            let mut sortie = contexte.run_ui(RawInput::default(), |ui| {
                largeur_utile = (200..1000)
                    .map(|largeur| largeur as f32)
                    .find(|largeur| tout_s_affiche(ui, *largeur));
            });
            sortie.textures_delta.clear();
        }
        let largeur_utile = largeur_utile.expect("une photo de 1000 points suffit");
        assert!(largeur_utile <= LARGEUR_MIN, "{largeur_utile} points");
        assert!(LARGEUR_MIN - largeur_utile < 10.0, "{largeur_utile} points");
    }

    /// Les boutons du haut, les commandes et la barre de lecture ont leur place sur une photo de cette largeur, à la hauteur
    /// minimale, avec les plus longs textes dans l'encart des dates.
    fn tout_s_affiche(ui: &Ui, largeur: f32) -> bool {
        let zone =
            Rect::from_min_size(Pos2::ZERO, vec2(largeur, commandes_photo::HAUTEUR_MIN_ZONE));
        let passage = dates::Passage {
            id: String::new(),
            date: String::new(),
            url_vignette: None,
            ouvert: false,
        };
        let encart = (1..=12).map(|mois| {
            let date = mois_annee(&format!("2025-{mois:02}-15"));
            let dates = dates::Dates {
                passages: vec![passage.clone(); dates::PASSAGES_MAX],
                libelle: format!("{date} · {} autres dates", dates::PASSAGES_MAX - 1),
            };
            let legende = Legende {
                lieu: Some(
                    "Route départementale 1234, commune au nom interminable, lieu-dit de même",
                ),
                pont: None,
            };
            carte_dates::largeur_encart(ui, zone, &dates, legende)
        });
        let encart = encart.fold(0.0, f32::max);
        barre_photo::centre_du_bouton(zone, Demande::Largeur).is_some()
            && barre_photo::centre_du_bouton(zone, Demande::PleinEcran).is_some()
            && commandes_photo::centre_du_bouton(zone, Ordre::FaceAuCap).is_some()
            && barre_lecture::centre_du_bouton(zone, encart, Commande::Lecture).is_some()
    }

    #[test]
    fn haut_et_espace_vont_a_la_suivante_bas_a_la_precedente() {
        // La suivante est derrière le regard : ↑ y va quand même.
        let mut photo = photo_avec_deux_voisines();
        let haut = identifiant(une_image(&mut photo, touche(Key::ArrowUp)));
        assert_eq!(haut.as_deref(), Some("apres"), "↑ : la suivante");
        let bas = identifiant(une_image(&mut photo, touche(Key::ArrowDown)));
        assert_eq!(bas.as_deref(), Some("avant"), "↓ : la précédente");
        let espace = identifiant(une_image(&mut photo, touche(Key::Space)));
        assert_eq!(espace.as_deref(), Some("apres"));
        photo.fiche.suivante = None;
        let fin = une_image(&mut photo, touche(Key::ArrowUp));
        assert!(matches!(
            fin,
            Some(ActionVisionneuse::BoutDeSequence(Sens::Avant))
        ));
    }

    #[test]
    fn un_appui_ouvre_la_voisine_et_la_touche_tenue_defile() {
        let mut banc = Banc::nouveau();
        banc.photo = photo_avec_deux_voisines();
        let appui = identifiant(banc.image(touche(Key::ArrowUp).events));
        assert_eq!(appui.as_deref(), Some("apres"));
        // Pas relâchée : egui marque l'événement suivant comme une répétition.
        let tenue = banc.image(touche(Key::ArrowUp).events);
        assert!(matches!(
            tenue,
            Some(ActionVisionneuse::Defiler(Sens::Avant))
        ));
        banc.image(vec![relachement(Key::ArrowUp)]);
        let nouvel_appui = identifiant(banc.image(touche(Key::ArrowUp).events));
        assert_eq!(nouvel_appui.as_deref(), Some("apres"));
    }

    #[test]
    fn espace_va_a_la_precedente_en_lecture_arriere() {
        let mut banc = Banc::nouveau();
        banc.photo = photo_avec_deux_voisines();
        banc.interrupteurs.sens_espace = Sens::Arriere;
        let espace = identifiant(banc.image(touche(Key::Space).events));
        assert_eq!(espace.as_deref(), Some("avant"));
        let haut = identifiant(banc.image(touche(Key::ArrowUp).events));
        assert_eq!(haut.as_deref(), Some("apres"), "↑ : toujours la suivante");
        // Début de séquence : le dire, surtout ne pas aller à la suivante.
        banc.photo.fiche.precedente = None;
        let debut = banc.image(touche(Key::Space).events);
        assert!(matches!(
            debut,
            Some(ActionVisionneuse::BoutDeSequence(Sens::Arriere))
        ));
    }

    #[test]
    fn gauche_et_droite_ne_changent_plus_de_photo() {
        let mut photo = photo_avec_deux_voisines();
        for fleche in [Key::ArrowLeft, Key::ArrowRight] {
            assert!(
                une_image(&mut photo, touche(fleche)).is_none(),
                "{fleche:?}"
            );
        }
    }

    /// Images successives sur un même contexte, avec une photo qui a son image.
    struct Banc {
        contexte: Context,
        photo: PhotoOuverte,
        hauteur: SessionHauteur,
        mouvement: Mouvement,
        vignettes: Vignettes,
        temps: f64,
        /// Zone de la photo à la dernière image.
        zone: Rect,
        /// Zone exacte de la photo (sous la barre de navigation), notée par la visionneuse.
        zone_photo: Rect,
        interrupteurs: Interrupteurs,
        sig: crate::sig::SessionSig,
        /// Textes dessinés à la dernière image.
        capture: Capture,
        textes: Vec<String>,
    }

    /// Ajoute à `textes` ceux de la forme.
    fn relever_les_textes(forme: &Shape, textes: &mut Vec<String>) {
        match forme {
            Shape::Text(texte) => textes.push(texte.galley.text().to_owned()),
            Shape::Vec(formes) => {
                for forme in formes {
                    relever_les_textes(forme, textes);
                }
            }
            _ => {}
        }
    }

    impl Banc {
        fn nouveau() -> Self {
            let mut hauteur = SessionHauteur::default();
            hauteur.mesures.definir_active(true);
            Self {
                contexte: Context::default(),
                photo: crate::photo::essais::photo_prete_pour_essai(Some(10.0)),
                hauteur,
                mouvement: Mouvement::default(),
                vignettes: Vignettes::new(client_pour_essai()),
                temps: 0.0,
                zone: Rect::NOTHING,
                zone_photo: Rect::NOTHING,
                interrupteurs: interrupteurs_d_essai(),
                sig: crate::sig::SessionSig::default(),
                capture: Capture::default(),
                textes: Vec::new(),
            }
        }

        fn image(&mut self, evenements: Vec<eframe::egui::Event>) -> Option<ActionVisionneuse> {
            self.image_avec(evenements, Modifiers::NONE)
        }

        fn image_avec(
            &mut self,
            evenements: Vec<eframe::egui::Event>,
            modifiers: Modifiers,
        ) -> Option<ActionVisionneuse> {
            self.temps += 0.05;
            let telechargeur = telechargeur(&self.contexte);
            let mut evenements = evenements;
            evenements.insert(0, eframe::egui::Event::ModifiersChanged(modifiers));
            let entree = RawInput {
                events: evenements,
                time: Some(self.temps),
                screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0))),
                ..RawInput::default()
            };
            let (photo, sig, hauteur, mouvement, vignettes, capture) = (
                &mut self.photo,
                &mut self.sig,
                &mut self.hauteur,
                &mut self.mouvement,
                &mut self.vignettes,
                &mut self.capture,
            );
            let interrupteurs = self.interrupteurs;
            let mut action = None;
            let mut zone = Rect::NOTHING;
            let mut sortie = self.contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    let place = ui.max_rect();
                    zone = Rect::from_min_max(place.min, place.max);
                    action = afficher(
                        ui,
                        photo,
                        Outils {
                            telechargeur: &telechargeur,
                            vignettes,
                            legende: Legende::default(),
                            instance: Some("IGN"),
                            nom_du_lieu: None,
                            reglage: &mut ReglageImage::default(),
                            capture,
                            sig,
                            masque_fiche: false,
                            zone_photo: &mut None,
                            parcelle: None,
                        },
                        hauteur,
                        mouvement,
                        Dosage::default(),
                        interrupteurs,
                    );
                });
            });
            self.zone = zone;
            self.zone_photo = self
                .contexte
                .data(|d| d.get_temp(Id::NULL.with(ZONE_ESSAI)))
                .unwrap_or(Rect::NOTHING);
            sortie.textures_delta.clear();
            self.textes.clear();
            for forme in &sortie.shapes {
                relever_les_textes(&forme.shape, &mut self.textes);
            }
            action
        }

        /// Centre à l'écran du bouton d'une commande (la zone exacte de la photo est celle de la dernière image).
        fn centre_commande(&self, ordre: Ordre) -> Pos2 {
            commandes_photo::centre_du_bouton(self.zone, ordre).expect("commandes visibles")
        }

        /// Centre à l'écran d'un bouton de la barre d'outils du haut.
        fn centre_barre(&self, demande: Demande) -> Pos2 {
            barre_photo::centre_du_bouton(self.zone_photo, demande).expect("barre visible")
        }
    }

    fn pointeur(p: Pos2, bouton: Option<bool>) -> Vec<eframe::egui::Event> {
        use eframe::egui::{Event, Modifiers, PointerButton};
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

    /// Banc dont l'outil est la simulation.
    fn banc_de_simulation() -> Banc {
        let mut banc = Banc::nouveau();
        banc.hauteur.choisir_l_outil(Some(OutilPhoto::Simulation));
        banc.image(Vec::new());
        banc
    }

    fn traits_cliques(banc: &Banc) -> usize {
        let simulation = &banc.hauteur.simulation;
        simulation
            .saisie_de(&banc.photo.fiche.id)
            .map_or(0, |saisie| saisie.traits.len())
    }

    #[test]
    fn un_clic_ajoute_un_point_a_la_simulation_pas_un_clic_sur_la_barre() {
        let mut banc = banc_de_simulation();
        let centre = banc.zone_photo.center() + vec2(0.0, 100.0);
        cliquer(&mut banc, centre);
        assert_eq!(traits_cliques(&banc), 1);
        cliquer_barre(&mut banc, Demande::Image);
        assert_eq!(traits_cliques(&banc), 1);
        assert_eq!(banc.hauteur.outil(), Some(OutilPhoto::Simulation));
    }

    #[test]
    fn en_attente_du_pied_glisser_tourne_la_vue_et_le_clic_pose_le_panneau() {
        use coeur::simulation::objets::{Objet, Panneau};

        let mut banc = Banc::nouveau();
        let (mut simulation, fiche) = crate::simulation::essais::sans_bord();
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        banc.photo.fiche = fiche;
        banc.photo.vue.tangage = -0.2;
        banc.photo.vue.lacet = 0.0;
        banc.hauteur.choisir_l_outil(None);
        banc.hauteur.simulation = simulation;
        banc.image(Vec::new());
        banc.image(Vec::new());
        assert_eq!(banc.hauteur.simulation.attend_le_pied(), Some(0));
        let avant = banc.hauteur.simulation.objets()[0];
        let ici = banc.zone_photo.center() + vec2(60.0, 40.0);
        let (la, vue) = (ici + vec2(80.0, 0.0), banc.photo.vue);
        banc.image(pointeur(ici, None));
        banc.image(pointeur(ici, Some(true)));
        banc.image(pointeur(la, None));
        banc.image(pointeur(la, Some(false)));
        assert_ne!(banc.photo.vue, vue);
        assert_eq!(banc.hauteur.simulation.objets()[0], avant);
        assert_eq!(banc.hauteur.simulation.attend_le_pied(), Some(0));
        cliquer(&mut banc, ici);
        assert_eq!(banc.hauteur.simulation.attend_le_pied(), None);
        assert_ne!(banc.hauteur.simulation.objets()[0], avant);
    }

    #[test]
    fn glisser_le_trace_de_controle_l_ecarte_sans_tourner_ni_ajouter_de_point() {
        let mut banc = Banc::nouveau();
        let (simulation, fiche) = crate::simulation::essais::scene();
        banc.photo.fiche = fiche;
        banc.photo.vue.tangage = -0.2;
        banc.photo.vue.lacet = 0.0;
        banc.hauteur.choisir_l_outil(None);
        banc.hauteur.simulation = simulation;
        banc.image(Vec::new());
        banc.image(Vec::new());
        let saisie = |banc: &Banc| banc.hauteur.simulation.saisie();
        let (depart, vue) = (saisie(&banc), banc.photo.vue);
        // Point du tracé à 10 m : il est là où le décalage de départ le met.
        let cadre = Cadre::de_la_photo(
            &banc.photo,
            banc.zone_photo,
            f64::from(banc.zone_photo.width() / banc.zone_photo.height()),
        )
        .expect("cadre");
        let sol = crate::simulation::essais::verite(
            crate::mesures::mesure_largeur::essais::pose_de(&banc.photo.fiche, 2.0),
        );
        let a_l_ecran = |est: f64| {
            let point = coeur::repere::PointLocal { est, nord: 10.0 };
            cadre
                .vers_ecran(sol.direction_du_point(point).expect("direction"))
                .expect("à l'écran")
        };
        let bord = crate::simulation::essais::BORD;
        let (prise, but) = (a_l_ecran(bord + depart.decalage), a_l_ecran(bord - 5.0));
        banc.image(pointeur(prise, None));
        banc.image(pointeur(prise, Some(true)));
        banc.image(pointeur(prise.lerp(but, 0.5), None));
        banc.image(pointeur(but, None));
        banc.image(pointeur(but, Some(false)));
        let fin = saisie(&banc);
        assert!((fin.decalage + 5.0).abs() < 0.05, "{}", fin.decalage);
        assert_eq!(fin.bord, depart.bord);
        assert_eq!(banc.photo.vue, vue);
        // Un clic sur le tracé, sans glisser, ne change rien non plus.
        cliquer(&mut banc, but);
        assert_eq!(saisie(&banc), fin);
        // La molette y zoome comme ailleurs, sans le déplacer
        banc.image(molette(but, 120.0));
        for _ in 0..20 {
            banc.image(pointeur_seul(but));
        }
        assert_ne!(banc.photo.vue.champ_vertical, vue.champ_vertical);
        assert_eq!(saisie(&banc), fin);
    }

    #[test]
    fn en_pointant_le_bord_oppose_un_clic_sur_le_trace_ajoute_un_point() {
        use crate::simulation::Pointage;

        let mut banc = Banc::nouveau();
        let (mut simulation, fiche) = crate::simulation::essais::scene();
        simulation.choisir_le_pointage(Pointage::BordOppose);
        banc.photo.fiche = fiche;
        banc.photo.vue.tangage = -0.2;
        banc.photo.vue.lacet = 0.0;
        banc.hauteur.choisir_l_outil(None);
        banc.hauteur.simulation = simulation;
        banc.image(Vec::new());
        banc.image(Vec::new());
        let saisie = |banc: &Banc| banc.hauteur.simulation.saisie();
        let (depart, vue) = (saisie(&banc), banc.photo.vue);
        let cadre = Cadre::de_la_photo(
            &banc.photo,
            banc.zone_photo,
            f64::from(banc.zone_photo.width() / banc.zone_photo.height()),
        )
        .expect("cadre");
        let sol = crate::simulation::essais::verite(
            crate::mesures::mesure_largeur::essais::pose_de(&banc.photo.fiche, 2.0),
        );
        let point = coeur::repere::PointLocal {
            est: crate::simulation::essais::BORD + depart.decalage,
            nord: 10.0,
        };
        let sur_le_trace = cadre
            .vers_ecran(sol.direction_du_point(point).expect("direction"))
            .expect("à l'écran");
        cliquer(&mut banc, sur_le_trace);
        let fin = saisie(&banc);
        assert_eq!(fin.bord_oppose.len(), 1);
        assert_eq!((&fin.bord, fin.decalage), (&depart.bord, depart.decalage));
        assert_eq!(banc.photo.vue, vue);
    }

    #[test]
    fn glisser_la_ligne_de_la_bande_change_sa_largeur_sans_tourner_ni_ajouter_de_point() {
        let mut banc = Banc::nouveau();
        let (mut simulation, fiche) = crate::simulation::essais::scene();
        simulation.ajouter(Objet::Bande(BandeCyclable::default()));
        banc.photo.fiche = fiche;
        banc.photo.vue.tangage = -0.2;
        banc.photo.vue.lacet = 0.0;
        banc.hauteur.choisir_l_outil(None);
        banc.hauteur.simulation = simulation;
        banc.image(Vec::new());
        banc.image(Vec::new());
        let saisie = |banc: &Banc| banc.hauteur.simulation.saisie();
        let (depart, vue) = (saisie(&banc), banc.photo.vue);
        let cadre = Cadre::de_la_photo(
            &banc.photo,
            banc.zone_photo,
            f64::from(banc.zone_photo.width() / banc.zone_photo.height()),
        )
        .expect("cadre");
        let sol = crate::simulation::essais::verite(
            crate::mesures::mesure_largeur::essais::pose_de(&banc.photo.fiche, 2.0),
        );
        // Axe de la ligne de la bande à 10 m : 1,50 m et la demi-ligne de 0,25 m à gauche du bord.
        let a_l_ecran = |largeur: f64| {
            let est = crate::simulation::essais::BORD - largeur - 0.125;
            let point = coeur::repere::PointLocal { est, nord: 10.0 };
            cadre
                .vers_ecran(sol.direction_du_point(point).expect("direction"))
                .expect("à l'écran")
        };
        let (prise, but) = (a_l_ecran(1.5), a_l_ecran(2.5));
        banc.image(pointeur(prise, None));
        banc.image(pointeur(prise, Some(true)));
        banc.image(pointeur(prise.lerp(but, 0.5), None));
        banc.image(pointeur(but, None));
        banc.image(pointeur(but, Some(false)));
        let fin = saisie(&banc);
        let Objet::Bande(bande) = fin.objets[0].objet else {
            panic!("une bande");
        };
        assert!((bande.largeur - 2.5).abs() < 0.08, "{}", bande.largeur);
        assert_eq!(
            (&fin.bord, &fin.traits, fin.decalage),
            (&depart.bord, &depart.traits, depart.decalage)
        );
        assert_eq!(banc.photo.vue, vue);
        // Un clic sur la ligne, sans glisser, ne change rien.
        cliquer(&mut banc, but);
        assert_eq!(saisie(&banc), fin);
    }

    #[test]
    fn une_pastille_se_glisse_sans_tourner_et_un_clic_dessus_n_ajoute_rien() {
        let mut banc = Banc::nouveau();
        let (simulation, fiche) = crate::simulation::essais::scene();
        banc.photo.fiche = fiche;
        banc.photo.vue.tangage = -0.2;
        banc.photo.vue.lacet = 0.0;
        banc.hauteur.choisir_l_outil(None);
        banc.hauteur.simulation = simulation;
        banc.image(Vec::new());
        banc.image(Vec::new());
        let saisie = |banc: &Banc| banc.hauteur.simulation.saisie();
        let (depart, vue) = (saisie(&banc), banc.photo.vue);
        let cadre = Cadre::de_la_photo(
            &banc.photo,
            banc.zone_photo,
            f64::from(banc.zone_photo.width() / banc.zone_photo.height()),
        )
        .expect("cadre");
        // Le point du bord à 15 m
        let prise = cadre.vers_ecran(depart.bord[3]).expect("à l'écran");
        cliquer(&mut banc, prise);
        assert_eq!(saisie(&banc), depart);
        let but = prise + vec2(30.0, 10.0);
        banc.image(pointeur(prise, None));
        banc.image(pointeur(prise, Some(true)));
        banc.image(pointeur(prise.lerp(but, 0.5), None));
        banc.image(pointeur(but, None));
        banc.image(pointeur(but, Some(false)));
        let fin = saisie(&banc);
        assert_eq!(fin.bord.len(), 4);
        assert!(
            cadre
                .vers_ecran(fin.bord[3])
                .expect("à l'écran")
                .distance(but)
                < 2.0
        );
        assert_eq!(fin.bord[..3], depart.bord[..3]);
        assert_eq!(banc.photo.vue, vue);
    }

    #[test]
    fn la_mention_simulation_reste_meme_en_image_seule() {
        let mut banc = Banc::nouveau();
        let (mut simulation, fiche) = crate::simulation::essais::scene();
        banc.photo.fiche = fiche;
        simulation.ajouter(Objet::Bande(BandeCyclable::default()));
        banc.hauteur.choisir_l_outil(None);
        banc.hauteur.simulation = simulation;
        banc.image(Vec::new());
        let mention = |banc: &Banc| banc.textes.iter().any(|texte| texte == "Simulation");
        assert!(mention(&banc));
        let id = banc.photo.fiche.id.clone();
        banc.capture.demander(Mode::ImageSeule, &id, None, false);
        banc.image(Vec::new());
        assert!(mention(&banc));
    }

    #[test]
    fn l_image_seule_ne_montre_rien_de_la_simulation() {
        let mut banc = banc_de_simulation();
        let centre = banc.zone_photo.center() + vec2(0.0, 100.0);
        cliquer(&mut banc, centre);
        banc.image(Vec::new());
        // La croix du trait porte son numéro.
        assert!(banc.textes.iter().any(|texte| texte == "1"));
        let id = banc.photo.fiche.id.clone();
        banc.capture.demander(Mode::ImageSeule, &id, None, false);
        banc.image(Vec::new());
        assert!(!banc.textes.iter().any(|texte| texte == "1"));
    }

    #[test]
    fn un_clic_simple_pose_une_visee() {
        let mut banc = Banc::nouveau();
        let centre = pos2(400.0, 300.0);
        banc.image(Vec::new());
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre, Some(false)));
        let courante = banc.hauteur.mesures.courante().expect("une mesure");
        assert_eq!(courante.saisie.visees.len(), 1);
    }

    /// Banc hors mesure, avec un objet SIG au nord de la photo en cours de recalage.
    fn banc_en_recalage(sol_lu: bool) -> Banc {
        let mut banc = Banc::nouveau();
        banc.hauteur.mesures.definir_active(false);
        banc.photo.fiche.suivante = photo_avec_deux_voisines().fiche.suivante;
        let position = banc.photo.fiche.position;
        banc.sig = crate::sig::essais::session(&[(position.lon, position.lat + 0.0001)]);
        crate::sig::essais::recaler_le_premier(&mut banc.sig, &banc.photo.fiche, sol_lu);
        banc
    }

    #[test]
    fn le_vehicule_reparait_des_qu_on_pointe_la_photo() {
        let mut banc = Banc::nouveau();
        let permis = |banc: &Banc| masquage_permis(&banc.hauteur, &banc.sig, None);
        assert!(!permis(&banc), "mesure de hauteur");
        banc.hauteur.mesures.definir_largeur_active(true);
        assert!(permis(&banc), "mesure de largeur");
        banc.hauteur.mesures.definir_largeur_active(false);
        assert!(permis(&banc), "aucun outil");
        assert!(
            !masquage_permis(&banc.hauteur, &banc.sig, Some(Mode::Fiche)),
            "fiche PDF"
        );
        assert!(masquage_permis(
            &banc.hauteur,
            &banc.sig,
            Some(Mode::ImageSeule)
        ));
        assert!(!permis(&banc_en_recalage(true)), "recalage d'un objet SIG");
    }

    #[test]
    fn les_fleches_recalent_l_objet_sans_changer_de_photo_ni_tourner() {
        let mut banc = banc_en_recalage(true);
        let id = banc.photo.fiche.id.clone();
        banc.image(Vec::new());
        let lacet = banc.photo.vue.lacet;
        assert!(banc.image(touche(Key::ArrowUp).events).is_none());
        banc.image(touche(Key::ArrowRight).events);
        for _ in 0..5 {
            banc.image(Vec::new());
        }
        assert_eq!(banc.photo.vue.lacet, lacet, "la vue ne tourne pas");
        let [dl, dt] = crate::sig::essais::decalage(&banc.sig, &id).expect("recalé");
        let pas = 0.1f64.to_radians();
        assert!((dl - pas).abs() < 1e-9 && (dt - pas).abs() < 1e-9);
        // Les deux pas ne font qu'un geste, qu'Échap retire de l'historique.
        assert!(banc.sig.dernier_geste().is_some());
        // Échap rend la position de départ ; ↑ change alors de photo comme d'habitude.
        banc.image(touche(Key::Escape).events);
        assert!(crate::sig::essais::decalage(&banc.sig, &id).is_none());
        assert!(banc.sig.dernier_geste().is_none());
        banc.image(vec![relachement(Key::ArrowUp)]);
        let haut = banc.image(touche(Key::ArrowUp).events);
        assert_eq!(identifiant(haut).as_deref(), Some("apres"));
    }

    #[test]
    fn un_clic_sur_la_pastille_puis_au_sol_recale_sans_changer_de_photo() {
        let mut banc = banc_au_sol();
        let photo = banc.photo.fiche.clone();
        // Objet au sol, 8 m devant la photo.
        let cap = photo.cap_de_mesure().expect("cap").to_radians();
        let lat = photo.position.lat + 8.0 * cap.cos() / 111_200.0;
        let lon = photo.position.lon
            + 8.0 * cap.sin() / (111_200.0 * photo.position.lat.to_radians().cos());
        banc.sig = crate::sig::essais::session(&[(lon, lat)]);
        crate::sig::essais::recaler_le_premier(&mut banc.sig, &photo, true);
        crate::sig::essais::quitter_le_recalage(&mut banc.sig);
        banc.image(Vec::new());

        let pastille = banc.ecran_du_sol(0.0, 8.0);
        assert!(banc.cliquer(pastille).is_none(), "aucune photo ouverte");
        assert!(banc.sig.recalage_en_cours());
        assert!(banc.cliquer(pastille + vec2(40.0, 0.0)).is_none());
        assert!(!banc.sig.recalage_en_cours());
        let [lacet, _] = crate::sig::essais::decalage(&banc.sig, &photo.id).expect("recalé");
        assert!(lacet > 0.0, "déplacé vers la droite");
    }

    #[test]
    fn pas_de_recalage_pendant_une_saisie_ni_avant_la_lecture_du_sol() {
        let mut banc = banc_en_recalage(true);
        banc.interrupteurs.saisie_texte = true;
        let id = banc.photo.fiche.id.clone();
        banc.image(touche(Key::ArrowUp).events);
        assert!(crate::sig::essais::decalage(&banc.sig, &id).is_none());
        let mut banc = banc_en_recalage(false);
        banc.image(touche(Key::ArrowUp).events);
        assert!(crate::sig::essais::decalage(&banc.sig, &id).is_none());
        assert!(banc.sig.recalage_en_cours());
    }

    #[test]
    fn la_petite_photo_tourne_mais_ne_pose_pas_de_visee() {
        let mut banc = Banc::nouveau();
        banc.interrupteurs.reduite = true;
        let centre = pos2(400.0, 300.0);
        banc.image(Vec::new());
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre, Some(false)));
        assert!(banc.hauteur.mesures.courante().is_none(), "aucune visée");
        let avant = banc.photo.vue.lacet;
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(pos2(340.0, 300.0), None));
        banc.image(pointeur(pos2(300.0, 300.0), None));
        assert_ne!(banc.photo.vue.lacet, avant, "la vue a tourné");
    }

    #[test]
    fn les_touches_agissent_aussi_depuis_la_fenetre_de_la_carte() {
        let photo = photo_avec_deux_voisines();
        let lire = |photo: &PhotoOuverte, entree: RawInput| {
            let mut clavier = ClavierDeLaCarte::default();
            let mut sortie = Context::default().run_ui(entree, |ui| {
                clavier = clavier_de_la_carte(
                    ui,
                    photo,
                    (&mut SessionHauteur::default(), &mut SessionSig::default()),
                    &mut Mouvement::default(),
                    Dosage::default(),
                    interrupteurs_d_essai(),
                );
            });
            sortie.textures_delta.clear();
            clavier
        };
        let haut = lire(&photo, touche(Key::ArrowUp));
        assert_eq!(identifiant(haut.action).as_deref(), Some("apres"));
        let gauche = lire(&photo, touche(Key::ArrowLeft));
        assert!(gauche.action.is_none() && gauche.rotation == -1.0);
        // La rotation lue là-bas tourne la photo de la fenêtre principale.
        let mut banc = Banc::nouveau();
        banc.photo.vue.lacet = 0.0;
        banc.interrupteurs.rotation_de_la_carte = gauche.rotation;
        for _ in 0..5 {
            banc.image(Vec::new());
        }
        assert!(banc.photo.vue.lacet < 0.0, "{}", banc.photo.vue.lacet);
    }

    #[test]
    fn la_petite_photo_n_a_pas_de_barre_d_outils() {
        let mut banc = Banc::nouveau();
        banc.interrupteurs.reduite = true;
        banc.image(Vec::new());
        let bouton = banc.centre_barre(Demande::PleinEcran);
        banc.image(pointeur(bouton, Some(true)));
        assert!(banc.image(pointeur(bouton, Some(false))).is_none());
        // La touche, elle, agit toujours.
        let action = banc.image(touche(Key::F11).events);
        assert!(matches!(action, Some(ActionVisionneuse::PleinEcran)));
    }

    #[test]
    fn un_glisser_tourne_la_vue_sans_poser_de_visee() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let avant = banc.photo.vue.lacet;
        banc.image(pointeur(pos2(400.0, 300.0), Some(true)));
        banc.image(pointeur(pos2(340.0, 300.0), None));
        banc.image(pointeur(pos2(300.0, 300.0), None));
        banc.image(pointeur(pos2(300.0, 300.0), Some(false)));
        assert_ne!(banc.photo.vue.lacet, avant, "la vue a tourné");
        assert!(banc.hauteur.mesures.courante().is_none(), "aucune visée");
    }

    #[test]
    fn le_glisser_compte_tout_le_chemin_depuis_l_appui() {
        // Les premiers petits pas sont sous le seuil à partir duquel egui reconnaît un glisser.
        let lacet_apres = |positions: &[f32]| {
            let mut banc = Banc::nouveau();
            banc.image(Vec::new());
            banc.image(pointeur(pos2(400.0, 300.0), Some(true)));
            for x in positions {
                banc.image(pointeur(pos2(*x, 300.0), None));
            }
            banc.photo.vue.lacet
        };
        let petits_pas = lacet_apres(&[396.0, 392.0, 388.0]);
        let d_un_coup = lacet_apres(&[388.0]);
        assert!(d_un_coup > 0.01, "la vue a tourné");
        assert!(
            (petits_pas - d_un_coup).abs() < 1e-5,
            "{petits_pas} au lieu de {d_un_coup}"
        );
    }

    #[test]
    fn un_glisser_vif_continue_sur_son_elan_sauf_pendant_une_mesure() {
        for mesure in [false, true] {
            let mut banc = Banc::nouveau();
            banc.hauteur.mesures.definir_active(mesure);
            banc.image(Vec::new());
            banc.image(pointeur(pos2(500.0, 300.0), Some(true)));
            for x in [460.0, 420.0, 380.0] {
                banc.image(pointeur(pos2(x, 300.0), None));
            }
            banc.image(pointeur(pos2(340.0, 300.0), Some(false)));
            let au_lacher = banc.photo.vue.lacet;
            for _ in 0..5 {
                banc.image(Vec::new());
            }
            let suite = banc.photo.vue.lacet - au_lacher;
            assert_eq!(suite > 0.01, !mesure, "mesure : {mesure}, suite : {suite}");
        }
    }

    #[test]
    fn la_molette_zoome_sans_tourner_la_vue_ou_que_soit_le_pointeur() {
        for (avant_arriere, pointeur) in [(120.0, pos2(700.0, 150.0)), (-120.0, pos2(60.0, 420.0))]
        {
            let mut banc = Banc::nouveau();
            banc.hauteur.mesures.definir_active(false);
            banc.image(Vec::new());
            let depart = banc.photo.vue;
            banc.image(molette(pointeur, avant_arriere));
            for _ in 0..20 {
                banc.image(pointeur_seul(pointeur));
            }
            let vue = banc.photo.vue;
            assert_ne!(
                vue.champ_vertical, depart.champ_vertical,
                "le champ a changé"
            );
            assert_eq!((vue.lacet, vue.tangage), (depart.lacet, depart.tangage));
        }
    }

    fn pointeur_seul(p: Pos2) -> Vec<eframe::egui::Event> {
        pointeur(p, None)
    }

    fn molette(p: Pos2, avant_arriere: f32) -> Vec<eframe::egui::Event> {
        let mut evenements = pointeur_seul(p);
        evenements.push(eframe::egui::Event::MouseWheel {
            unit: eframe::egui::MouseWheelUnit::Point,
            delta: vec2(0.0, avant_arriere),
            phase: eframe::egui::TouchPhase::Move,
            source: eframe::egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        evenements
    }

    #[test]
    fn sans_mesure_active_un_clic_ne_vise_pas() {
        let mut banc = Banc::nouveau();
        banc.hauteur.mesures.definir_active(false);
        banc.image(Vec::new());
        banc.image(pointeur(pos2(400.0, 300.0), Some(true)));
        banc.image(pointeur(pos2(400.0, 300.0), Some(false)));
        assert!(banc.hauteur.mesures.courante().is_none());
    }

    fn touche_relachee(key: Key) -> Vec<eframe::egui::Event> {
        vec![eframe::egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    }

    #[test]
    fn la_fleche_gauche_tenue_tourne_la_vue_sans_changer_de_photo() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let avant = banc.photo.vue.lacet;
        assert!(banc.image(touche(Key::ArrowLeft).events).is_none());
        for _ in 0..10 {
            assert!(banc.image(Vec::new()).is_none());
        }
        assert!(
            banc.photo.vue.lacet < avant - 0.1,
            "la vue tourne vers la gauche"
        );
        banc.image(touche_relachee(Key::ArrowLeft));
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        assert!(!banc.mouvement.en_cours(), "la rotation s'éteint");
    }

    #[test]
    fn maj_fleche_gauche_fait_un_quart_de_tour_et_maj_bas_un_demi_tour() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        banc.image_avec(touche_avec_maj(Key::ArrowLeft), Modifiers::SHIFT);
        assert!(banc.mouvement.en_cours());
        banc.image(touche_relachee(Key::ArrowLeft));
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart + FRAC_PI_2).abs() < 1e-6, "{ecart}");
        banc.image_avec(touche_avec_maj(Key::ArrowDown), Modifiers::SHIFT);
        banc.image(touche_relachee(Key::ArrowDown));
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart.abs() - FRAC_PI_2).abs() < 1e-6, "{ecart}");
    }

    /// Maj + ← tenues pendant `images` images : le clavier répète la touche à chacune.
    fn tenir_maj_gauche(banc: &mut Banc, images: usize) {
        for _ in 0..images {
            // egui marque lui-même comme répétition un appui sans relâchement.
            banc.image_avec(touche_avec_maj(Key::ArrowLeft), Modifiers::SHIFT);
        }
    }

    #[test]
    fn maj_fleche_tenue_ne_fait_qu_un_quart_de_tour() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        tenir_maj_gauche(&mut banc, 30);
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart + FRAC_PI_2).abs() < 1e-6, "{ecart}");
    }

    #[test]
    fn relacher_maj_avant_la_fleche_ne_coupe_pas_le_quart_de_tour() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        tenir_maj_gauche(&mut banc, 2);
        banc.image(Vec::new());
        banc.image(Vec::new());
        assert!(banc.mouvement.rotation_animee(), "toujours en route");
        banc.image(touche_relachee(Key::ArrowLeft));
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        let ecart = normaliser_angle(banc.photo.vue.lacet - depart);
        assert!((ecart + FRAC_PI_2).abs() < 1e-6, "{ecart}");
    }

    #[test]
    fn une_saisie_de_texte_garde_les_fleches_pour_elle() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let depart = banc.photo.vue.lacet;
        let id = Id::unique("champ_de_texte");
        eframe::egui::text_edit::TextEditState::default().store(&banc.contexte, id);
        banc.contexte.memory_mut(|m| m.request_focus(id));
        banc.image(touche(Key::ArrowRight).events);
        assert_eq!(banc.photo.vue.lacet, depart);
        assert!(!banc.mouvement.en_cours());
    }

    #[test]
    fn entree_ne_declenche_pas_la_lecture() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let action = banc.image(touche(Key::Enter).events);
        assert!(action.is_none());
    }

    #[test]
    fn plus_et_moins_zooment_et_f11_demande_le_plein_ecran() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let champ = banc.photo.vue.champ_vertical;
        banc.image(touche(Key::Plus).events);
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        assert!((banc.photo.vue.champ_vertical * 1.5 / champ - 1.0).abs() < 1e-3);
        banc.image(touche(Key::Minus).events);
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        assert!((banc.photo.vue.champ_vertical / champ - 1.0).abs() < 1e-3);
        let action = banc.image(touche(Key::F11).events);
        assert!(matches!(action, Some(ActionVisionneuse::PleinEcran)));
    }

    #[test]
    fn un_clic_sur_la_boussole_revient_face_au_cap_sans_poser_de_visee() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        banc.photo.vue.lacet = 1.0;
        let centre = banc.centre_commande(Ordre::FaceAuCap);
        assert!(cliquer(&mut banc, centre).is_none());
        for _ in 0..20 {
            banc.image(Vec::new());
        }
        assert!(banc.photo.vue.lacet.abs() < 1e-6, "face au cap");
        assert!(banc.hauteur.mesures.courante().is_none(), "aucune visée");
    }

    #[test]
    fn un_clic_sur_le_plein_ecran_le_demande_sans_viser() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_barre(Demande::PleinEcran);
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        let action = banc.image(pointeur(centre, Some(false)));
        assert!(matches!(action, Some(ActionVisionneuse::PleinEcran)));
        assert!(banc.hauteur.mesures.courante().is_none());
    }

    /// Clic complet sur `centre` ; retourne l'action de l'image du relâchement.
    fn cliquer(banc: &mut Banc, centre: Pos2) -> Option<ActionVisionneuse> {
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre, Some(false)))
    }

    /// Clic sur un bouton de la barre du haut. Le panneau de la mesure change de hauteur et déplace la photo : d'où les
    /// images d'attente.
    fn cliquer_barre(banc: &mut Banc, demande: Demande) {
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_barre(demande);
        cliquer(banc, centre);
    }

    #[test]
    fn la_barre_du_haut_annule_refait_et_efface_sans_viser() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        banc.hauteur
            .mesures
            .poser_visee(&banc.photo.fiche, viser_au_centre());
        cliquer_barre(&mut banc, Demande::ToutEffacer);
        assert!(banc.hauteur.mesures.liste().is_empty(), "tout effacé");
        cliquer_barre(&mut banc, Demande::Annuler);
        assert_eq!(
            banc.hauteur.mesures.courante().unwrap().saisie.visees.len(),
            1
        );
        cliquer_barre(&mut banc, Demande::Refaire);
        assert!(banc.hauteur.mesures.liste().is_empty(), "refait");
        assert!(
            banc.hauteur.mesures.courante().is_none(),
            "aucune visée posée"
        );
    }

    fn viser_au_centre() -> coeur::hauteur::Direction {
        coeur::hauteur::Direction {
            cap: 0.0,
            elevation: 0.0,
        }
    }

    #[test]
    fn ctrl_y_et_ctrl_maj_z_refont() {
        for (touche, modificateurs) in [
            (Key::Y, Modifiers::COMMAND),
            (Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
        ] {
            let mut banc = Banc::nouveau();
            banc.hauteur
                .mesures
                .poser_visee(&banc.photo.fiche, viser_au_centre());
            banc.hauteur.mesures.annuler();
            assert!(banc.hauteur.mesures.peut_refaire());
            let evenement = eframe::egui::Event::Key {
                key: touche,
                physical_key: Some(touche),
                pressed: true,
                repeat: false,
                modifiers: modificateurs,
            };
            banc.image_avec(vec![evenement], modificateurs);
            assert!(!banc.hauteur.mesures.peut_refaire(), "{touche:?}");
            assert!(banc.hauteur.mesures.courante().is_some());
        }
    }

    #[test]
    fn ctrl_z_annule_une_mesure_de_la_carte_sans_mesure_de_hauteur() {
        use crate::mesures::mesure_carte::{MesureCarte, Resultat};
        let mut banc = Banc::nouveau();
        banc.hauteur.mesures.ajouter_carte(MesureCarte {
            nom: String::new(),
            points: Vec::new(),
            resultat: Resultat::Surface {
                aire: 12.5,
                perimetre: 15.0,
            },
            photo: None,
        });
        let evenement = eframe::egui::Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Z),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        banc.image_avec(vec![evenement], Modifiers::COMMAND);
        assert_eq!(banc.hauteur.mesures.nombre_total(), 0);
    }

    #[test]
    fn les_boutons_de_la_photo_annulent_et_refont_une_action_sig() {
        let mut banc = Banc::nouveau();
        banc.sig = crate::sig::essais::session(&[(4.8, 47.0)]);
        banc.sig.supprimer_objet(0);
        let nombre = |banc: &Banc| banc.sig.couche().unwrap().couche.objets.len();
        cliquer_barre(&mut banc, Demande::Annuler);
        assert_eq!(nombre(&banc), 1, "l'objet revient");
        cliquer_barre(&mut banc, Demande::Refaire);
        assert_eq!(nombre(&banc), 0);
    }

    #[test]
    fn la_barre_de_lecture_est_la_sans_lecteur_et_son_triangle_lance_la_lecture() {
        let mut banc = Banc::nouveau();
        banc.photo = photo_avec_deux_voisines();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = barre_lecture::centre_du_bouton(banc.zone_photo, 0.0, Commande::Lecture)
            .expect("barre visible");
        let action = cliquer(&mut banc, centre);
        assert!(matches!(
            action,
            Some(ActionVisionneuse::Lecteur(Commande::Lecture))
        ));
    }

    #[test]
    fn un_clic_sur_suivante_ou_precedente_change_de_photo() {
        let mut banc = Banc::nouveau();
        banc.photo = photo_avec_deux_voisines();
        banc.image(Vec::new());
        banc.image(Vec::new());
        for (ordre, attendu) in [(Ordre::Suivante, "apres"), (Ordre::Precedente, "avant")] {
            let centre = banc.centre_commande(ordre);
            banc.image(pointeur(centre, None));
            banc.image(pointeur(centre, Some(true)));
            let action = banc.image(pointeur(centre, Some(false)));
            assert_eq!(identifiant(action).as_deref(), Some(attendu));
        }
    }

    #[test]
    fn un_clic_sur_suivre_le_cap_bascule_l_interrupteur() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_commande(Ordre::SuivreLeCap);
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        let action = banc.image(pointeur(centre, Some(false)));
        assert!(matches!(action, Some(ActionVisionneuse::SuivreLeCap)));
        let action = banc.image(touche(Key::C).events);
        assert!(matches!(action, Some(ActionVisionneuse::SuivreLeCap)));
    }

    #[test]
    fn un_glisser_parti_d_une_commande_ne_tourne_pas_la_photo() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        banc.image(Vec::new());
        let centre = banc.centre_commande(Ordre::FaceAuCap);
        let lacet = banc.photo.vue.lacet;
        banc.image(pointeur(centre, None));
        banc.image(pointeur(centre, Some(true)));
        banc.image(pointeur(centre - vec2(40.0, 0.0), None));
        banc.image(pointeur(centre - vec2(80.0, 0.0), None));
        banc.image(pointeur(centre - vec2(80.0, 0.0), Some(false)));
        assert_eq!(banc.photo.vue.lacet, lacet);
        assert!(banc.hauteur.mesures.courante().is_none());
    }

    #[test]
    fn un_clic_sur_une_commande_grisee_ne_vise_pas_non_plus() {
        let mut banc = Banc::nouveau();
        banc.photo.fiche.cap = None;
        banc.image(Vec::new());
        banc.image(Vec::new());
        banc.photo.vue.lacet = 1.0;
        // Sans suivante ni cap : les deux boutons sont grisés.
        for ordre in [Ordre::Suivante, Ordre::FaceAuCap] {
            let centre = banc.centre_commande(ordre);
            assert!(cliquer(&mut banc, centre).is_none());
            assert!(banc.hauteur.mesures.courante().is_none());
            assert!(!banc.mouvement.en_cours());
        }
    }

    /// Lieu à `distance` mètres de la photo, dans la direction `lacet` (relative à son cap).
    fn lieu(photo: &PhotoOuverte, lacet: f64, distance: f64) -> LonLat {
        const METRES_PAR_DEGRE: f64 = 111_320.0;
        let cap = photo.cap_photo() + lacet;
        let depart = photo.fiche.position;
        LonLat {
            lon: depart.lon
                + distance * cap.sin() / (METRES_PAR_DEGRE * depart.lat.to_radians().cos()),
            lat: depart.lat + distance * cap.cos() / METRES_PAR_DEGRE,
        }
    }

    fn voisine_au_sol(photo: &PhotoOuverte, id: &str, lacet: f64, distance: f64) -> Voisine {
        Voisine {
            id: id.to_owned(),
            position: lieu(photo, lacet, distance),
        }
    }

    /// Banc sans mesure, avec une photo suivante à 5 m devant.
    fn banc_au_sol() -> Banc {
        let mut banc = Banc::nouveau();
        banc.hauteur.mesures.definir_active(false);
        banc.photo.fiche.suivante = Some(voisine_au_sol(&banc.photo, "apres", 0.0, 5.0));
        banc.image(Vec::new());
        banc
    }

    impl Banc {
        fn projection(&self) -> Projection {
            Projection {
                vue: self.photo.vue,
                zone: self.zone_photo,
                rapport: f64::from(self.zone_photo.width() / self.zone_photo.height()),
            }
        }

        fn ecran_du_sol(&self, lacet: f64, distance: f64) -> Pos2 {
            self.projection()
                .ecran(PointSol { lacet, distance })
                .expect("devant la caméra")
        }

        /// Clic simple en `p` ; retourne l'action demandée au relâchement.
        fn cliquer(&mut self, p: Pos2) -> Option<ActionVisionneuse> {
            self.image(pointeur(p, None));
            assert!(self.image(pointeur(p, Some(true))).is_none());
            self.image(pointeur(p, Some(false)))
        }
    }

    #[test]
    fn un_clic_au_sol_devant_ouvre_la_photo_suivante() {
        let mut banc = banc_au_sol();
        let sol = banc.ecran_du_sol(0.0, 5.0);
        let id = identifiant(banc.cliquer(sol));
        assert_eq!(id.as_deref(), Some("apres"));
    }

    /// Dernière photo de sa séquence (la précédente est 1,5 m derrière) ; une autre séquence reprend 3 m devant.
    fn banc_au_bout_de_la_sequence() -> Banc {
        let mut banc = banc_au_sol();
        let photo = &mut banc.photo;
        photo.fiche.suivante = None;
        photo.fiche.precedente = Some(voisine_au_sol(photo, "avant", PI, 1.5));
        photo.alentours.autres_sequences = vec![PhotoProche {
            id: "relais".to_owned(),
            position: lieu(photo, 0.0, 3.0),
            date: None,
            sequence: Some("autre".to_owned()),
            url_vignette: None,
            precedente: None,
            suivante: Some(voisine_au_sol(photo, "apres le relais", 0.0, 8.0)),
        }];
        banc.image(Vec::new());
        banc
    }

    #[test]
    fn au_bout_de_la_sequence_un_appui_continue_sur_une_autre() {
        for key in [Key::ArrowUp, Key::Space] {
            let mut banc = banc_au_bout_de_la_sequence();
            let appui = banc.image(touche(key).events);
            assert!(
                matches!(appui, Some(ActionVisionneuse::ChangerDeSequence(id)) if id == "relais"),
                "{key:?}"
            );
            // Touche tenue : le défilement s'arrête au bout.
            let tenue = banc.image(touche(key).events);
            assert!(matches!(
                tenue,
                Some(ActionVisionneuse::BoutDeSequence(Sens::Avant))
            ));
        }
    }

    #[test]
    fn un_passage_en_sens_inverse_ne_prolonge_pas_la_sequence() {
        let mut banc = banc_au_bout_de_la_sequence();
        let retour = voisine_au_sol(&banc.photo, "retour", PI, 2.0);
        banc.photo.alentours.autres_sequences[0].suivante = Some(retour);
        assert!(matches!(
            banc.image(touche(Key::ArrowUp).events),
            Some(ActionVisionneuse::BoutDeSequence(Sens::Avant))
        ));
    }

    #[test]
    fn au_bout_de_la_sequence_un_clic_devant_ouvre_une_autre_sequence() {
        // À 4 m devant, la précédente est à moins de 6 m du point visé : elle ne doit pas être ouverte.
        let mut banc = banc_au_bout_de_la_sequence();
        let sol = banc.ecran_du_sol(0.0, 4.0);
        let id = identifiant(banc.cliquer(sol));
        assert_eq!(id.as_deref(), Some("relais"));
    }

    #[test]
    fn dans_la_sequence_un_clic_reste_dans_la_sequence() {
        let mut banc = banc_au_bout_de_la_sequence();
        banc.photo.fiche.suivante = Some(voisine_au_sol(&banc.photo, "apres", 0.0, 5.0));
        banc.image(Vec::new());
        let sol = banc.ecran_du_sol(0.0, 4.0);
        let id = identifiant(banc.cliquer(sol));
        assert_eq!(id.as_deref(), Some("apres"));
    }

    #[test]
    fn le_clic_qui_referme_un_panneau_n_ouvre_pas_de_photo() {
        let mut banc = banc_au_sol();
        let sol = banc.ecran_du_sol(0.0, 5.0);
        banc.capture.menu_ouvert = true;
        banc.image(Vec::new());
        assert!(banc.cliquer(sol).is_none());
        assert!(!banc.capture.menu_ouvert);
        // Le panneau fermé, le même clic navigue
        assert_eq!(identifiant(banc.cliquer(sol)).as_deref(), Some("apres"));
    }

    #[test]
    fn un_clic_au_dessus_de_l_horizon_n_ouvre_rien() {
        let mut banc = banc_au_sol();
        let ciel = banc.zone_photo.center() - vec2(0.0, 60.0);
        assert!(banc.cliquer(ciel).is_none());
    }

    #[test]
    fn un_clic_au_sol_pendant_une_mesure_vise_sans_ouvrir_de_photo() {
        let mut banc = banc_au_sol();
        banc.hauteur.mesures.definir_active(true);
        banc.image(Vec::new());
        let sol = banc.ecran_du_sol(0.0, 5.0);
        assert!(banc.cliquer(sol).is_none());
        let courante = banc.hauteur.mesures.courante().expect("une mesure");
        assert_eq!(courante.saisie.visees.len(), 1);
    }

    #[test]
    fn un_clic_au_sol_sous_les_commandes_ne_navigue_pas() {
        let mut banc = banc_au_sol();
        let bouton = commandes_photo::centre_du_bouton(banc.zone_photo, Ordre::FaceAuCap)
            .expect("commandes visibles");
        // Une photo de la séquence exactement au sol sous le bouton : sans les commandes, le clic l'ouvrirait.
        let (x, y) = depuis_ecran_pour_essai(&banc, bouton);
        let (lacet, tangage) = banc.photo.vue.direction(x, y, banc.projection().rapport);
        let vise =
            coeur::au_sol::point_vise(lacet, tangage).expect("le sol est visé sous le bouton");
        banc.photo.alentours.meme_sequence = vec![voisine_au_sol(
            &banc.photo,
            "dessous",
            vise.lacet,
            vise.distance,
        )];
        banc.image(Vec::new());
        assert!(banc.cliquer(bouton).is_none());
    }

    #[test]
    fn glisser_depuis_la_marge_des_commandes_ne_tourne_pas_la_photo() {
        let mut banc = banc_au_sol();
        let haut = banc.centre_commande(Ordre::FaceAuCap);
        let bas = banc.centre_commande(Ordre::SuivreLeCap);
        for depart in [
            haut.lerp(bas, 0.5),
            commandes_photo::marge_d_un_panneau(banc.zone),
        ] {
            let lacet = banc.photo.vue.lacet;
            banc.image(pointeur(depart, None));
            banc.image(pointeur(depart, Some(true)));
            let arrivee = depart - vec2(80.0, 0.0);
            banc.image(pointeur(arrivee, None));
            banc.image(pointeur(arrivee, Some(false)));
            assert_eq!(banc.photo.vue.lacet, lacet, "{depart:?}");
        }
    }

    /// Banc au sol dont la photo a une date et un autre passage à 4 m devant, sur la route.
    fn banc_avec_un_autre_passage() -> Banc {
        let mut banc = banc_au_sol();
        banc.photo.fiche.date = Some("2025-06-14T10:00:00Z".to_owned());
        banc.photo.alentours.autres_sequences = vec![PhotoProche {
            id: "avant".to_owned(),
            position: lieu(&banc.photo, 0.0, 4.0),
            date: Some("2023-03-01T10:00:00Z".to_owned()),
            sequence: Some("autre".to_owned()),
            url_vignette: None,
            precedente: None,
            suivante: None,
        }];
        banc.image(Vec::new());
        banc
    }

    #[test]
    fn un_clic_sur_la_carte_des_dates_puis_sur_une_vignette_ouvre_ce_passage() {
        let mut banc = banc_avec_un_autre_passage();
        let carte = carte_dates::point_de_la_carte(banc.zone_photo);
        assert!(
            banc.cliquer(carte).is_none(),
            "la carte se déplie sans ouvrir de photo"
        );
        let vignette = carte_dates::centre_de_la_vignette(banc.zone_photo, 2, 0);
        assert_eq!(
            identifiant(banc.cliquer(vignette)).as_deref(),
            Some("avant")
        );
        // La photo ouverte (rang 1) est bordée de bleu : la cliquer n'ouvre rien.
        let ouverte = carte_dates::centre_de_la_vignette(banc.zone_photo, 2, 1);
        assert!(banc.cliquer(ouverte).is_none());
    }

    #[test]
    fn un_nouveau_clic_sur_la_carte_la_replie() {
        let mut banc = banc_avec_un_autre_passage();
        let carte = carte_dates::point_de_la_carte(banc.zone_photo);
        banc.cliquer(carte);
        banc.cliquer(carte);
        // Repliée, la vignette n'existe plus : le clic tombe sur la photo (navigation au sol), pas sur le passage.
        let vignette = carte_dates::centre_de_la_vignette(banc.zone_photo, 2, 0);
        assert_ne!(
            identifiant(banc.cliquer(vignette)).as_deref(),
            Some("avant")
        );
    }

    #[test]
    fn un_clic_sur_la_carte_des_dates_ne_navigue_pas_au_sol() {
        let mut banc = banc_avec_un_autre_passage();
        let carte = carte_dates::point_de_la_carte(banc.zone_photo);
        // Une photo de la séquence exactement au sol sous la carte : sans elle, le clic l'ouvrirait.
        let (x, y) = depuis_ecran_pour_essai(&banc, carte);
        let (lacet, tangage) = banc.photo.vue.direction(x, y, banc.projection().rapport);
        let vise =
            coeur::au_sol::point_vise(lacet, tangage).expect("le sol est visé sous la carte");
        banc.photo.alentours.meme_sequence = vec![voisine_au_sol(
            &banc.photo,
            "dessous",
            vise.lacet,
            vise.distance,
        )];
        banc.image(Vec::new());
        assert!(banc.cliquer(carte).is_none());
    }

    #[test]
    fn sans_autre_passage_la_carte_ne_se_deplie_pas() {
        let mut banc = banc_avec_un_autre_passage();
        banc.photo.alentours.autres_sequences.clear();
        banc.image(Vec::new());
        let carte = carte_dates::point_de_la_carte(banc.zone_photo);
        banc.cliquer(carte);
        let vignette = carte_dates::centre_de_la_vignette(banc.zone_photo, 1, 0);
        assert_ne!(
            identifiant(banc.cliquer(vignette)).as_deref(),
            Some("ouverte")
        );
    }

    /// Vise, de la photo du banc puis d'une autre 5 m à l'est, le pied d'un objet à 10 m, et y pose un sommet à 3 m ;
    /// rend l'étiquette attendue.
    fn mesurer_une_hauteur(banc: &mut Banc) -> String {
        let ici = banc.photo.fiche.clone();
        let est = 5.0 / (METRES_PAR_DEGRE_D_ESSAI * ici.position.lat.to_radians().cos());
        let mut autre = ici.clone();
        autre.id = "autre".to_owned();
        autre.position.lon += est;
        let mesures = &mut banc.hauteur.mesures;
        for (fiche, cap, distance) in [(&ici, 10.0, 10.0_f64), (&autre, 341.66, 10.375)] {
            let elevation = (-2.0 / distance).atan().to_degrees();
            mesures.poser_visee(fiche, Direction { cap, elevation });
        }
        mesures.actualiser(&banc.hauteur.preparations);
        mesures.poser_sommet(banc.hauteur.preparations.calage(), &ici.id, 0, 3.0);
        mesures.actualiser(&banc.hauteur.preparations);
        let calcul = &mesures.courante().expect("une mesure").calcul;
        format!("{} m", nombre(calcul.hauteurs_acceptees()[0], 2))
    }

    #[test]
    fn la_valeur_d_une_hauteur_reste_sur_sa_photo_outil_arrete() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let etiquette = mesurer_une_hauteur(&mut banc);
        let affichee = |banc: &mut Banc| {
            // Les polices ne servent qu'à partir de la seconde image.
            banc.image(Vec::new());
            banc.image(Vec::new());
            banc.textes.contains(&etiquette)
        };
        assert!(affichee(&mut banc), "outil actif : {:?}", banc.textes);
        banc.hauteur.mesures.definir_active(false);
        assert!(affichee(&mut banc), "outil arrêté : {:?}", banc.textes);
        let ici = std::mem::replace(&mut banc.photo.fiche.id, "ailleurs".to_owned());
        assert!(!affichee(&mut banc), "sur une photo sans visée");
        banc.photo.fiche.id = ici;
        assert!(affichee(&mut banc), "de retour sur la photo");
        banc.hauteur.mesures.supprimer(0);
        assert!(!affichee(&mut banc), "mesure effacée");
    }

    #[test]
    fn en_vue_partagee_la_photo_de_depart_n_a_aucun_texte() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let etiquette = mesurer_une_hauteur(&mut banc);
        let ici = banc.photo.fiche.clone();
        banc.hauteur.mesures.nouvelle_mesure();
        let pied = Direction {
            cap: 20.0,
            elevation: -10.0,
        };
        banc.hauteur.mesures.poser_visee(&ici, pied);
        // Les polices ne servent qu'à partir de la seconde image.
        banc.image(Vec::new());
        banc.image(Vec::new());
        let consigne = panneau_hauteur::consigne(&banc.hauteur.mesures).to_owned();
        assert!(banc.textes.contains(&consigne), "{:?}", banc.textes);
        assert!(banc.textes.contains(&etiquette), "{:?}", banc.textes);
        banc.interrupteurs.vue_partagee = true;
        banc.image(Vec::new());
        // Sans chargeur d'images dans les essais, egui met ce signe à la place des icônes des boutons.
        banc.textes.retain(|texte| texte != "⚠\u{fe0f}");
        assert!(banc.textes.is_empty(), "{:?}", banc.textes);
    }

    #[test]
    fn la_triangulation_revient_sur_la_premiere_photo() {
        let mut banc = Banc::nouveau();
        banc.image(Vec::new());
        let premiere_id = banc.photo.fiche.id.clone();
        // Clic sous l'horizon sur la 1re photo : pose la 1re visée sans changer de photo.
        let p1 = pos2(
            banc.zone_photo.center().x,
            banc.zone_photo.center().y + 40.0,
        );
        assert!(banc.cliquer(p1).is_none());
        assert_eq!(
            banc.hauteur.mesures.courante().unwrap().saisie.visees.len(),
            1
        );

        // 2e photo décalée vers l'est : clic légèrement à gauche vers le même pied -> triangulation -> retour sur la 1re.
        banc.photo.fiche.id = "deuxieme".to_owned();
        banc.photo.fiche.position.lon += 0.0001;
        banc.image(Vec::new());
        let p2 = pos2(
            banc.zone_photo.center().x - 80.0,
            banc.zone_photo.center().y + 40.0,
        );
        let action = banc.cliquer(p2);
        assert_eq!(identifiant(action).as_deref(), Some(premiere_id.as_str()));
        assert!(
            banc.hauteur
                .mesures
                .courante()
                .unwrap()
                .calcul
                .triangulation
                .is_ok()
        );
    }

    /// Position normalisée de la vue d'un point de la zone de la photo.
    fn depuis_ecran_pour_essai(banc: &Banc, point: Pos2) -> (f64, f64) {
        let zone = banc.zone_photo;
        (
            f64::from((point.x - zone.left()) / zone.width() * 2.0 - 1.0),
            f64::from(1.0 - (point.y - zone.top()) / zone.height() * 2.0),
        )
    }

    #[test]
    fn suivre_le_cap_arrete_une_rotation_en_cours() {
        let mut banc = Banc::nouveau();
        banc.photo.vue.lacet = 0.2;
        banc.mouvement
            .tourner_de(banc.photo.vue, FRAC_PI_2, &Dosage::default());
        banc.image(touche(Key::C).events);
        for _ in 0..40 {
            banc.image(Vec::new());
        }
        assert!(
            banc.photo.vue.lacet.abs() < 1e-6,
            "lacet attendu 0, obtenu {}",
            banc.photo.vue.lacet
        );
    }

    #[test]
    fn une_photo_en_erreur_arrete_le_mouvement_mais_pas_le_chargement() {
        let mut banc = Banc::nouveau();
        let fiche = crate::photo::essais::fiche_a_360(Some(10.0));
        banc.photo = PhotoOuverte::ouvrir(fiche.clone(), 1, 2048, None);
        assert!(banc.photo.en_chargement());
        banc.mouvement.zoomer_de(1.5);
        banc.image(Vec::new());
        assert!(
            banc.mouvement.en_cours(),
            "le chargement conserve le mouvement"
        );
        banc.photo.erreur = Some("panne".to_owned());
        banc.image(Vec::new());
        assert!(!banc.mouvement.en_cours(), "une erreur arrête le mouvement");
    }

    /// Un panneau ouvert retient-il les touches de la fenêtre `fenetre` ?
    fn retenu(fenetre: ViewportId, photo_ouverte: bool) -> bool {
        let reglage = ReglageImage {
            ouvert: true,
            ..ReglageImage::default()
        };
        let entree = RawInput {
            viewport_id: fenetre,
            viewports: std::iter::once((fenetre, ViewportInfo::default())).collect(),
            ..RawInput::default()
        };
        let mut retenu = false;
        let mut sortie = Context::default().run_ui(entree, |ui| {
            retenu =
                panneau_retient_le_clavier(ui.ctx(), photo_ouverte, &reglage, &Capture::default());
        });
        sortie.textures_delta.clear();
        retenu
    }

    #[test]
    fn un_panneau_ouvert_ne_bloque_pas_la_fenetre_de_la_carte() {
        assert!(retenu(ViewportId::ROOT, true));
        assert!(!retenu(ViewportId::from_hash_of("fenetre_carte"), true));
    }

    #[test]
    fn un_panneau_reste_ouvert_sans_photo_ne_bloque_pas_le_clavier() {
        assert!(!retenu(ViewportId::ROOT, false));
    }

    #[test]
    fn les_panneaux_ouverts_bloquent_le_clavier_et_se_ferment_si_le_bouton_disparait() {
        let contexte = Context::default();
        let photo = crate::photo::essais::photo_prete_pour_essai(Some(10.0));
        let telechargeur = telechargeur(&contexte);
        let mut vignettes = Vignettes::new(client_pour_essai());
        let mut hauteur = SessionHauteur::default();
        let mut sig = crate::sig::SessionSig::default();
        let mut mouvement = Mouvement::default();
        let mut reglage = ReglageImage {
            ouvert: true,
            ..ReglageImage::default()
        };
        let mut capture = Capture::default();
        capture.menu_ouvert = true;
        let mut image = |largeur: f32,
                         events: Vec<eframe::egui::Event>,
                         reglage: &mut ReglageImage,
                         capture: &mut Capture| {
            let mut photo_locale = crate::photo::essais::photo_prete_pour_essai(Some(10.0));
            photo_locale.vue = photo.vue;
            let entree = RawInput {
                events,
                time: Some(0.1),
                screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(largeur, 600.0))),
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    afficher(
                        ui,
                        &mut photo_locale,
                        Outils {
                            telechargeur: &telechargeur,
                            vignettes: &mut vignettes,
                            legende: Legende::default(),
                            instance: Some("IGN"),
                            nom_du_lieu: None,
                            reglage,
                            capture,
                            sig: &mut sig,
                            masque_fiche: false,
                            zone_photo: &mut None,
                            parcelle: None,
                        },
                        &mut hauteur,
                        &mut mouvement,
                        Dosage::default(),
                        interrupteurs_d_essai(),
                    );
                });
            });
            sortie.textures_delta.clear();
            (photo_locale.vue.lacet, mouvement.en_cours())
        };
        let avant = photo.vue.lacet;
        let (apres, en_cours) = image(
            800.0,
            touche(Key::ArrowLeft).events,
            &mut reglage,
            &mut capture,
        );
        assert_eq!(apres, avant);
        assert!(!en_cours);
        assert!(reglage.ouvert && capture.menu_ouvert);

        // Largeur trop étroite pour le groupe de droite : les panneaux se referment.
        let _ = image(240.0, Vec::new(), &mut reglage, &mut capture);
        assert!(!reglage.ouvert);
        assert!(!capture.menu_ouvert);
    }
}
