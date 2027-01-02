// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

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
    let zone = Rect::from_min_size(Pos2::ZERO, vec2(largeur, commandes_photo::HAUTEUR_MIN_ZONE));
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
            lieu: Some("Route départementale 1234, commune au nom interminable, lieu-dit de même"),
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
    let sol = crate::simulation::essais::verite(crate::mesures::mesure_largeur::essais::pose_de(
        &banc.photo.fiche,
        2.0,
    ));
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
    let sol = crate::simulation::essais::verite(crate::mesures::mesure_largeur::essais::pose_de(
        &banc.photo.fiche,
        2.0,
    ));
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
    let sol = crate::simulation::essais::verite(crate::mesures::mesure_largeur::essais::pose_de(
        &banc.photo.fiche,
        2.0,
    ));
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
    let lon =
        photo.position.lon + 8.0 * cap.sin() / (111_200.0 * photo.position.lat.to_radians().cos());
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
    for (avant_arriere, pointeur) in [(120.0, pos2(700.0, 150.0)), (-120.0, pos2(60.0, 420.0))] {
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
        lon: depart.lon + distance * cap.sin() / (METRES_PAR_DEGRE * depart.lat.to_radians().cos()),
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
    let vise = coeur::au_sol::point_vise(lacet, tangage).expect("le sol est visé sous le bouton");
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
    let vise = coeur::au_sol::point_vise(lacet, tangage).expect("le sol est visé sous la carte");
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
        retenu = panneau_retient_le_clavier(ui.ctx(), photo_ouverte, &reglage, &Capture::default());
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
