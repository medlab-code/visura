// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais de l'export d'un lot de fiches, étape par étape, sans réseau ni carte graphique.

use std::collections::BTreeMap;

use coeur::sig::projection::cle_sol;
use coeur::sig::{CoucheSig, Crs, Geometrie, PointGeo};
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape, vec2};
use services::Application;

use super::*;
use crate::photo::essais::{photo_affichee_pour_essai, photo_pour_essai, photo_prete_pour_essai};

const DEPART: LonLat = LonLat {
    lon: 4.9,
    lat: 47.2,
};
const ZOOM_DEPART: f64 = 12.0;
const ID_PHOTO: &str = "00000000-0000-0000-0000-000000000001";

/// Ce que l'application prête aux fiches : une carte, une photo et une couche d'un seul panneau, à 10 m au nord.
struct Montage {
    contexte: Context,
    cadre: eframe::Frame,
    client: Arc<ClientWeb>,
    api: ApiPanoramax,
    filtre: FiltrePhotos,
    sig: SessionSig,
    carte: Carte,
    photo: Option<PhotoOuverte>,
    preparations: Preparations,
    session: SessionFichesSig,
}

impl Montage {
    fn nouveau(photo: Option<PhotoOuverte>) -> Self {
        let contexte = Context::default();
        // Une seule passe par image : une étape avance une fois par appel.
        contexte.options_mut(|o| o.max_passes = std::num::NonZeroUsize::MIN);
        let application = Application {
            dossier_cache: "visura-essais",
            agent: "visura-essais",
        };
        let client = Arc::new(ClientWeb::new(application, None));
        let carte = Carte::new(
            &contexte,
            client.clone(),
            ApiPanoramax::default(),
            FiltrePhotos::default(),
            &geo::departements::DEPARTEMENTS[0],
        );
        Self {
            contexte,
            cadre: eframe::Frame::_new_kittest(),
            client,
            api: ApiPanoramax::default(),
            filtre: FiltrePhotos::default(),
            sig: SessionSig::avec_couche(couche_d_un_panneau()),
            carte,
            photo,
            preparations: Preparations::default(),
            session: SessionFichesSig::default(),
        }
    }

    /// Une image de l'application ; rend aussi la place du bouton « Annuler », s'il est affiché.
    fn image(
        &mut self,
        lot: &mut LotExport,
        events: Vec<Event>,
    ) -> (bool, Option<ActionFiches>, Option<Pos2>) {
        let entree = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            ..RawInput::default()
        };
        let contexte = self.contexte.clone();
        let mut resultat = (false, None);
        let mut sortie = contexte.run_ui(entree, |ui| {
            let app = ContexteFiches {
                ctx: ui.ctx(),
                cadre: &self.cadre,
                client: &self.client,
                api: &self.api,
                filtre: &self.filtre,
                sig: &mut self.sig,
                carte: &mut self.carte,
                fond: Fond::PlanIgn,
                disposition: Disposition::Detachee,
                photo: self.photo.as_mut(),
                preparations: &self.preparations,
                zone_photo: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
            };
            resultat = self.session.avancer_lot(lot, app);
        });
        sortie.textures_delta.clear();
        let annuler = sortie
            .shapes
            .iter()
            .find_map(|s| place_du_texte(&s.shape, "Annuler"));
        (resultat.0, resultat.1, annuler)
    }

    fn avancer(&mut self, lot: &mut LotExport) -> (bool, Option<ActionFiches>) {
        let (termine, action, _) = self.image(lot, Vec::new());
        (termine, action)
    }

    /// Avance jusqu'à la réponse de la recherche de photo.
    fn attendre_la_recherche(&mut self, lot: &mut LotExport) -> (bool, Option<ActionFiches>) {
        let limite = Instant::now() + Duration::from_secs(5);
        loop {
            let (termine, action) = self.avancer(lot);
            if termine || !matches!(lot.etape, EtapeObjet::ResoudrePhoto(_)) {
                return (termine, action);
            }
            assert!(Instant::now() < limite, "recherche trop longue");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn lire_le_sol_sous_la_photo(&mut self) {
        let camera = photo_pour_essai(None).fiche.position;
        let couche = self.sig.couche_mut().expect("couche");
        couche
            .altitudes_sol
            .insert(cle_sol(camera.lon, camera.lat), Some(247.0));
    }

    fn message(&self) -> &str {
        self.session.message().unwrap_or_default()
    }
}

fn place_du_texte(forme: &Shape, cible: &str) -> Option<Pos2> {
    match forme {
        Shape::Text(texte) if texte.galley.text() == cible => {
            Some(texte.visual_bounding_rect().center())
        }
        Shape::Vec(formes) => formes.iter().find_map(|f| place_du_texte(f, cible)),
        _ => None,
    }
}

fn couche_d_un_panneau() -> CoucheSig {
    CoucheSig {
        objets: vec![ObjetSig {
            id: 0,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo {
                lon: 5.04,
                lat: 47.32009,
                z: Some(250.0),
            }),
            attributs: BTreeMap::new(),
            recalages: BTreeMap::new(),
        }],
        colonnes: Vec::new(),
        crs_origine: Crs::Wgs84,
        entites_gardees: Vec::new(),
        nb_ignores: 0,
    }
}

fn lot(etape: EtapeObjet) -> LotExport {
    LotExport {
        ids: vec![0],
        index_courant: 0,
        champs: Vec::new(),
        titre: String::new(),
        nom_couche: "panneaux".to_owned(),
        mode: ModeCadrage::VueActuelle,
        propre_photo: false,
        chemin: std::env::temp_dir().join("visura-essai-jamais-ecrit.pdf"),
        vue_carte_initiale: (DEPART, ZOOM_DEPART),
        sequence_commune: None,
        decalage_rang: None,
        prochain: None,
        lieux_connus: HashMap::new(),
        id_photo: ID_PHOTO.to_owned(),
        etape,
        fiches_pretes: Vec::new(),
        manques: Vec::new(),
        ecriture: None,
    }
}

fn recherche(resultat: Result<Option<Photo>, String>) -> EtapeObjet {
    EtapeObjet::ResoudrePhoto(Tache::lancer(&Context::default(), move || {
        resultat.map(|photo| ResolutionObjet {
            photo,
            lieu: None,
            sequence_commune: Some("séquence".to_owned()),
            decalage_rang: 2,
        })
    }))
}

fn il_y_a(secondes: u64) -> Instant {
    Instant::now()
        .checked_sub(Duration::from_secs(secondes))
        .expect("horloge assez avancée")
}

fn cadrage(debut: Instant) -> EtapeObjet {
    EtapeObjet::AttendrePhotoEtCadrer {
        debut,
        photo_cible: Box::new(photo_pour_essai(Some(0.0)).fiche),
        lieu: None,
    }
}

fn rendu(debut: Instant, frames_vues: u8, images_propres: u8) -> EtapeObjet {
    EtapeObjet::AttendreRendu {
        debut,
        frames_vues,
        images_propres,
        lieu: None,
    }
}

fn verifier_l_echec(photo: Option<PhotoOuverte>, etape: EtapeObjet, manque: &str) {
    let mut montage = Montage::nouveau(photo);
    let mut lot = lot(etape);
    let (termine, action) = montage.attendre_la_recherche(&mut lot);
    assert!(termine, "{manque}");
    assert!(action.is_none(), "{manque}");
    assert_eq!(
        montage.message(),
        format!("Aucune fiche n'a pu être générée ({manque}).")
    );
    assert_eq!(montage.carte.vue_actuelle(), (DEPART, ZOOM_DEPART));
}

#[test]
fn la_photo_trouvee_est_ouverte_sauf_si_elle_l_est_deja() {
    for deja_ouverte in [false, true] {
        let photo = photo_prete_pour_essai(Some(0.0));
        let fiche = photo.fiche.clone();
        let mut montage = Montage::nouveau(deja_ouverte.then_some(photo));
        let mut lot = lot(recherche(Ok(Some(fiche))));
        lot.id_photo.clear();
        let (termine, action) = montage.attendre_la_recherche(&mut lot);
        assert!(!termine);
        assert_eq!(action.is_none(), deja_ouverte);
        assert_eq!(lot.id_photo, ID_PHOTO);
        assert_eq!(lot.sequence_commune.as_deref(), Some("séquence"));
        assert_eq!(lot.decalage_rang, Some(2));
        assert!(matches!(
            lot.etape,
            EtapeObjet::AttendrePhotoEtCadrer { .. }
        ));
    }
}

#[test]
fn la_sequence_et_le_rang_du_premier_objet_sont_gardes() {
    let photo = photo_prete_pour_essai(Some(0.0));
    let mut lot = lot(recherche(Ok(Some(photo.fiche.clone()))));
    lot.sequence_commune = Some("première".to_owned());
    lot.decalage_rang = Some(-1);
    Montage::nouveau(Some(photo)).attendre_la_recherche(&mut lot);
    assert_eq!(lot.sequence_commune.as_deref(), Some("première"));
    assert_eq!(lot.decalage_rang, Some(-1));
}

#[test]
fn chaque_echec_est_nomme_et_la_carte_revient_a_sa_place() {
    let prete = || Some(photo_prete_pour_essai(Some(0.0)));
    let en_erreur = || {
        let mut photo = photo_prete_pour_essai(Some(0.0));
        photo.erreur = Some("404".to_owned());
        Some(photo)
    };
    let autre = || {
        let mut photo = photo_prete_pour_essai(Some(0.0));
        photo.fiche.id = "00000000-0000-0000-0000-000000000002".to_owned();
        Some(photo)
    };
    let maintenant = Instant::now();
    verifier_l_echec(None, recherche(Ok(None)), "1");
    verifier_l_echec(None, recherche(Err("panne".to_owned())), "1 (panne)");
    verifier_l_echec(None, cadrage(il_y_a(13)), "1 (photo non ouverte)");
    verifier_l_echec(
        en_erreur(),
        rendu(maintenant, 0, 0),
        "1 (image indisponible)",
    );
    verifier_l_echec(
        Some(photo_pour_essai(Some(0.0))),
        rendu(il_y_a(21), 5, 0),
        "1 (photo incomplète après 20 s)",
    );
    verifier_l_echec(
        autre(),
        rendu(maintenant, 0, 0),
        "1 (photo changée pendant l'export)",
    );
    let (envoi, reception) = channel();
    drop(envoi);
    let capture = EtapeObjet::AttendreCapture {
        debut: maintenant,
        reception,
        lieu: None,
    };
    verifier_l_echec(prete(), capture, "1 (capture expirée)");
}

#[test]
fn une_recherche_interrompue_ne_bloque_pas_le_lot() {
    let etape = EtapeObjet::ResoudrePhoto(Tache::lancer(&Context::default(), || panic!("essai")));
    verifier_l_echec(None, etape, "1 (recherche interrompue)");
}

#[test]
fn la_photo_ouverte_est_cadree_selon_le_mode() {
    let vue_type = CadrageType {
        tangage: -0.1,
        champ_vertical: 0.7,
        delta_lacet: 0.25,
        photo_choisie_id: None,
        photo_base_id: None,
        carte: Some(CadrageCarteType {
            zoom: 17.0,
            decalage_px: (0.0, 0.0),
        }),
    };
    for mode in [
        ModeCadrage::VueActuelle,
        ModeCadrage::Automatique,
        ModeCadrage::Type(vue_type),
    ] {
        let mut photo = photo_prete_pour_essai(Some(0.0));
        photo.vue.lacet = 2.0;
        let mut montage = Montage::nouveau(Some(photo));
        montage.lire_le_sol_sous_la_photo();
        montage.carte.centrer_sur(DEPART, ZOOM_DEPART);
        let mut lot = lot(cadrage(Instant::now()));
        lot.mode = mode.clone();
        assert!(!montage.avancer(&mut lot).0);
        assert!(matches!(
            lot.etape,
            EtapeObjet::AttendreRendu {
                frames_vues: 0,
                images_propres: 0,
                ..
            }
        ));
        let vue = montage.photo.as_ref().expect("photo").vue;
        let (centre, zoom) = montage.carte.vue_actuelle();
        match mode {
            ModeCadrage::VueActuelle => {
                assert_eq!(vue.lacet, 2.0);
                assert_eq!((centre, zoom), (DEPART, ZOOM_DEPART));
            }
            // Panneau plein nord, dans l'axe de la photo ; carte à mi-chemin de la photo et du panneau.
            ModeCadrage::Automatique => {
                assert!(vue.lacet.abs() < 1e-6, "{}", vue.lacet);
                assert!((centre.lat - 47.320045).abs() < 1e-9);
                assert_eq!(zoom, 15.0);
            }
            ModeCadrage::Type(_) => {
                assert!((vue.lacet - 0.25).abs() < 1e-6, "{}", vue.lacet);
                assert_eq!((vue.tangage, vue.champ_vertical), (-0.1, 0.7));
                assert!((centre.lat - 47.32009).abs() < 1e-9);
                assert_eq!(zoom, 17.0);
            }
        }
    }
}

#[test]
fn le_cadrage_attend_les_altitudes_deux_secondes_au_plus() {
    for (debut, cadree) in [(Instant::now(), false), (il_y_a(3), true)] {
        let mut montage = Montage::nouveau(Some(photo_prete_pour_essai(Some(0.0))));
        let mut lot = lot(cadrage(debut));
        assert!(!montage.avancer(&mut lot).0);
        assert_eq!(
            matches!(lot.etape, EtapeObjet::AttendreRendu { .. }),
            cadree
        );
    }
}

#[test]
fn la_capture_suit_deux_images_propres_et_donne_une_fiche() {
    let mut montage = Montage::nouveau(Some(photo_affichee_pour_essai(Some(0.0))));
    let mut lot = lot(rendu(Instant::now(), 0, 0));
    for (vues, propres) in [(1, 0), (2, 1)] {
        assert!(!montage.avancer(&mut lot).0);
        let EtapeObjet::AttendreRendu {
            frames_vues,
            images_propres,
            ..
        } = lot.etape
        else {
            panic!("rendu attendu");
        };
        assert_eq!((frames_vues, images_propres), (vues, propres));
    }
    montage.avancer(&mut lot);
    assert!(matches!(lot.etape, EtapeObjet::AttendreCapture { .. }));

    // Capture pas encore rendue : l'étape reste.
    let (envoi, reception) = channel();
    lot.etape = EtapeObjet::AttendreCapture {
        debut: Instant::now(),
        reception,
        lieu: None,
    };
    assert!(!montage.avancer(&mut lot).0);
    assert!(lot.fiches_pretes.is_empty() && lot.manques.is_empty());

    let image = ColorImage::filled([800, 600], Color32::GRAY);
    envoi.send(Arc::new(image)).expect("envoi de la capture");
    // Écriture impossible : aucun fichier n'est créé par l'essai.
    lot.chemin = PathBuf::from("/dossier-absent-visura/fiche.pdf");
    assert!(!montage.avancer(&mut lot).0);
    assert!(lot.manques.is_empty(), "{:?}", lot.manques);
    assert!(lot.ecriture.is_some());
    assert_eq!(montage.carte.vue_actuelle(), (DEPART, ZOOM_DEPART));
}

#[test]
fn un_objet_sans_fiche_ne_compte_pas_dans_le_pdf() {
    let mut montage = Montage::nouveau(Some(photo_affichee_pour_essai(Some(0.0))));
    let (envoi, reception) = channel();
    let mut lot = lot(EtapeObjet::AttendreCapture {
        debut: Instant::now(),
        reception,
        lieu: None,
    });
    // Le premier des deux objets n'a pas eu de fiche
    lot.ids = vec![7, 0];
    lot.index_courant = 1;
    lot.manques = vec!["8".to_owned()];
    lot.chemin = std::env::temp_dir().join(format!("visura-manque-{}.pdf", std::process::id()));
    let image = ColorImage::filled([800, 600], Color32::GRAY);
    envoi.send(Arc::new(image)).expect("envoi de la capture");
    let limite = Instant::now() + Duration::from_secs(20);
    while !montage.avancer(&mut lot).0 {
        assert!(Instant::now() < limite, "écriture trop longue");
        std::thread::sleep(Duration::from_millis(5));
    }
    let pdf = std::fs::read(&lot.chemin).expect("PDF écrit");
    std::fs::remove_file(&lot.chemin).expect("PDF retiré");
    let texte = String::from_utf8_lossy(&pdf);
    assert!(texte.contains("/Count 1"));
    assert!(texte.contains("<dc:title>"), "titre lisible");
    assert!(!texte.contains("fiches de 2 objets"), "titre du document");
}

#[test]
fn annuler_arrete_le_lot_a_chaque_etape_d_attente() {
    let (_garde, attente) = channel::<()>();
    let sans_reponse = EtapeObjet::ResoudrePhoto(Tache::lancer(&Context::default(), move || {
        let _ = attente.recv();
        Err("abandon".to_owned())
    }));
    let en_chargement = || Some(photo_pour_essai(Some(0.0)));
    for (photo, etape) in [
        (None, sans_reponse),
        (None, cadrage(Instant::now())),
        (en_chargement(), rendu(Instant::now(), 0, 0)),
    ] {
        let mut montage = Montage::nouveau(photo);
        let mut lot = lot(etape);
        montage.image(&mut lot, Vec::new());
        let (_, _, place) = montage.image(&mut lot, Vec::new());
        let place = place.expect("bouton « Annuler »");
        let bouton = |pressed| Event::PointerButton {
            pos: place,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        montage.image(&mut lot, vec![Event::PointerMoved(place), bouton(true)]);
        let (termine, action, _) = montage.image(&mut lot, vec![bouton(false)]);
        assert!(termine);
        assert!(action.is_none());
        assert_eq!(montage.message(), "Export PDF annulé.");
        assert_eq!(montage.carte.vue_actuelle(), (DEPART, ZOOM_DEPART));
    }
}

#[test]
fn la_fin_de_l_ecriture_est_annoncee() {
    for (resultat, manques, attendu) in [
        (Ok(1), vec![], "1 fiche enregistrée : essai.pdf"),
        (
            Ok(3),
            vec!["4", "7 (panne)"],
            "3 fiches enregistrées : essai.pdf (2 sans fiche : 4, 7 (panne))",
        ),
        (
            Err("disque plein".to_owned()),
            vec![],
            "Fiche PDF impossible : disque plein",
        ),
    ] {
        let mut montage = Montage::nouveau(None);
        let mut lot = lot(cadrage(Instant::now()));
        lot.chemin = PathBuf::from("dossier/essai.pdf");
        lot.manques = manques.into_iter().map(str::to_owned).collect();
        lot.ecriture = Some(Tache::lancer(&Context::default(), move || resultat));
        let limite = Instant::now() + Duration::from_secs(5);
        while !montage.avancer(&mut lot).0 {
            assert!(Instant::now() < limite, "écriture trop longue");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(montage.message(), attendu);
    }
}

#[test]
fn une_ecriture_interrompue_est_annoncee() {
    let mut montage = Montage::nouveau(None);
    let mut lot = lot(cadrage(Instant::now()));
    lot.ecriture = Some(Tache::lancer(&Context::default(), || panic!("essai")));
    let limite = Instant::now() + Duration::from_secs(5);
    while !montage.avancer(&mut lot).0 {
        assert!(Instant::now() < limite, "écriture trop longue");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        montage.message(),
        "Fiche PDF impossible : écriture interrompue."
    );
}

#[test]
fn date_iso_formatee_en_francais() {
    assert_eq!(
        formater_date_iso("2025-07-01T11:11:22.091000+02:00"),
        "01/07/2025"
    );
    assert_eq!(formater_date_iso("2025-07-01"), "01/07/2025");
    assert_eq!(formater_date_iso("01/07/2025"), "01/07/2025");
}
