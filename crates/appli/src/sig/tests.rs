// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

static COMPTEUR: AtomicUsize = AtomicUsize::new(0);

fn chemin_test(prefixe: &str) -> PathBuf {
    let n = COMPTEUR.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "visura_test_sig_{prefixe}_{}_{n}.geojson",
        std::process::id()
    ))
}

#[test]
fn maillage_polygone_en_cache_calcule_une_fois_et_se_reinitialise() {
    let carre = vec![vec![
        PointGeo {
            lon: 4.9,
            lat: 47.3,
            z: None,
        },
        PointGeo {
            lon: 5.0,
            lat: 47.3,
            z: None,
        },
        PointGeo {
            lon: 5.0,
            lat: 47.4,
            z: None,
        },
        PointGeo {
            lon: 4.9,
            lat: 47.4,
            z: None,
        },
    ]];
    let maillage = MaillagePolygone::calculer(&carre).expect("maillage");
    assert!(!maillage.trapezes.is_empty());
    assert!(MaillagePolygone::calculer(&[]).is_none());
}

#[test]
fn session_sig_sauvegarde_et_restaure_couche_et_reglages() {
    let chemin = chemin_test("aller_retour");
    let _ = fs::remove_file(&chemin);

    let uuid_photo = "7af95369-e007-4f15-b189-a908a82a78c7";
    let mut attrs1 = BTreeMap::new();
    attrs1.insert("Z_col".to_owned(), Valeur::Texte("rouge".to_owned()));
    attrs1.insert("A_col".to_owned(), Valeur::Nombre(42.5));
    let mut recalages = BTreeMap::new();
    recalages.insert(
        uuid_photo.to_owned(),
        Recalage {
            decalage: [0.12, -0.04],
            position: Some([4.84, 47.02]),
            sequence: Some("11111111-2222-3333-4444-555555555555".to_owned()),
            automatique: false,
        },
    );
    let couche = CoucheSig {
        objets: vec![ObjetSig {
            id: 0,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo {
                lon: 4.839,
                lat: 47.023,
                z: Some(215.4),
            }),
            attributs: attrs1,
            recalages,
        }],
        colonnes: vec!["Z_col".to_owned(), "A_col".to_owned()],
        crs_origine: Crs::Lambert93,
        entites_gardees: Vec::new(),
        nb_ignores: 0,
    };

    let mut chargee = CoucheChargee::nouvelle(
        couche,
        "panneaux.geojson".to_owned(),
        Some(PathBuf::from("/tmp/origine/panneaux.geojson")),
    );
    chargee.visible = false;
    chargee.marquer_modifiee();
    chargee.style.colonne_couleur = "Z_col".to_owned();
    chargee
        .style
        .couleurs_perso
        .entry("Z_col".to_owned())
        .or_default()
        .insert("= rouge".to_owned(), [200, 10, 20]);
    chargee
        .style
        .masques
        .entry("Z_col".to_owned())
        .or_default()
        .insert("= bleu".to_owned());
    chargee.style.etiquette1 = ReglageEtiquette {
        colonne: "A_col".to_owned(),
        avec_intitule: true,
        suffixe: "cm".to_owned(),
    };
    chargee.style.etiquette2 = ReglageEtiquette {
        colonne: "Z_col".to_owned(),
        avec_intitule: false,
        suffixe: String::new(),
    };
    chargee.style.etiquette_carte = "Z_col".to_owned();
    chargee.filtre = FiltreAttribut {
        colonne: "A_col".to_owned(),
        operateur: OperateurFiltre::Superieur,
        valeur: "10".to_owned(),
    };
    chargee.champs_fiche = vec![("A_col".to_owned(), true), ("Z_col".to_owned(), false)];
    chargee.recoit_le_releve = true;
    chargee.recalculer();

    let mut session = SessionSig {
        couche: Some(chargee),
        ..Default::default()
    };
    let json = session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    assert!(!json.is_empty());
    assert!(chemin.exists());
    assert!(!session.couche().unwrap().donnees_a_sauver);

    let mut restauree = SessionSig::default();
    restauree.restaurer_depuis_session(&json, &chemin);
    assert!(restauree.prendre_emprise_a_cadrer().is_none());
    assert!(restauree.message().is_none());

    let c = restauree.couche().expect("couche restaurée");
    assert_eq!(c.nom, "panneaux.geojson");
    assert!(c.recoit_le_releve, "la question n'est pas reposée");
    assert_eq!(
        c.chemin_geojson,
        Some(PathBuf::from("/tmp/origine/panneaux.geojson"))
    );
    assert!(c.modifiee);
    assert!(!c.visible);
    assert!(!c.donnees_a_sauver);
    assert_eq!(c.couche.crs_origine, Crs::Lambert93);
    assert_eq!(c.couche.colonnes, vec!["Z_col", "A_col"]);
    assert_eq!(c.couche.objets.len(), 1);
    let obj = &c.couche.objets[0];
    assert_eq!(
        obj.geometrie,
        Geometrie::Point(PointGeo {
            lon: 4.839,
            lat: 47.023,
            z: Some(215.4),
        })
    );
    assert_eq!(
        obj.recalages.get(uuid_photo).map(|r| r.decalage),
        Some([0.12, -0.04])
    );
    assert_eq!(c.style.colonne_couleur, "Z_col");
    assert_eq!(
        c.style
            .couleurs_perso
            .get("Z_col")
            .and_then(|m| m.get("= rouge")),
        Some(&[200, 10, 20])
    );
    assert!(
        c.style
            .masques
            .get("Z_col")
            .is_some_and(|s| s.contains("= bleu"))
    );
    assert_eq!(c.style.etiquette1.colonne, "A_col");
    assert!(c.style.etiquette1.avec_intitule);
    assert_eq!(c.style.etiquette1.suffixe, "cm");
    assert_eq!(c.style.etiquette2.colonne, "Z_col");
    assert_eq!(c.style.etiquette_carte, "Z_col");
    assert_eq!(c.filtre.operateur, OperateurFiltre::Superieur);
    assert_eq!(c.filtre.valeur, "10");
    assert_eq!(
        c.champs_fiche,
        vec![("A_col".to_owned(), true), ("Z_col".to_owned(), false)]
    );
    assert_eq!(c.cache_style.objets[0].couleur, [200, 10, 20]);
    assert_eq!(c.cache_style.objets[0].etiquette_carte, "rouge");

    let _ = fs::remove_file(&chemin);
}

#[test]
fn session_sig_retirer_efface_fichier_de_session() {
    let chemin = chemin_test("retirer");
    let _ = fs::remove_file(&chemin);
    let couche = CoucheSig {
        objets: vec![ObjetSig {
            id: 0,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo {
                lon: 4.8,
                lat: 47.0,
                z: None,
            }),
            attributs: BTreeMap::new(),
            recalages: BTreeMap::new(),
        }],
        colonnes: Vec::new(),
        crs_origine: Crs::Wgs84,
        entites_gardees: Vec::new(),
        nb_ignores: 0,
    };
    let mut session = SessionSig {
        couche: Some(CoucheChargee::nouvelle(
            couche,
            "test.geojson".to_owned(),
            None,
        )),
        ..Default::default()
    };
    assert!(!session.sauvegarder_session(&chemin).is_empty());
    session.terminer_sauvegarde();
    assert!(chemin.exists());

    session.retirer();
    let json = session.sauvegarder_session(&chemin);
    assert!(json.is_empty());
    assert!(!chemin.exists());
}

#[test]
fn session_sig_restauration_ignore_json_ou_fichier_invalide() {
    let chemin = chemin_test("absent");
    let _ = fs::remove_file(&chemin);

    let mut session = SessionSig::default();
    session.restaurer_depuis_session("", &chemin);
    assert!(session.couche().is_none());

    session.restaurer_depuis_session("{invalide", &chemin);
    assert!(session.couche().is_none());

    session.restaurer_depuis_session("{}", &chemin);
    assert!(session.couche().is_none());
}

#[test]
fn une_couche_illisible_garde_son_fichier_et_ses_reglages() {
    let chemin = chemin_test("illisible");
    fs::write(&chemin, "{tronqué").unwrap();
    let mut session = SessionSig::default();
    session.restaurer_depuis_session("{}", &chemin);
    assert!(session.message().is_some());
    assert_eq!(session.sauvegarder_session(&chemin), "{}");
    assert_eq!(fs::read_to_string(&chemin).unwrap(), "{tronqué");
    fs::remove_file(&chemin).unwrap();
}

#[test]
fn les_reglages_d_une_couche_illisible_ne_passent_pas_a_la_suivante() {
    let chemin = chemin_test("illisible_puis_autre");
    fs::write(&chemin, "{tronqué").unwrap();
    let mut session = SessionSig::default();
    session.restaurer_depuis_session("{}", &chemin);
    // Une autre couche est importée, gardée avec la séance, puis retirée.
    session.couche = essais::session(&[(4.8, 47.0)]).couche;
    session.sauvegarder_session(&chemin);
    session.couche = None;
    assert_eq!(session.sauvegarder_session(&chemin), "");
    assert!(!chemin.exists());
}

#[test]
fn une_sauvegarde_ratee_est_refaite() {
    // Un dossier à la place du fichier : l'écriture échoue.
    let chemin = chemin_test("ratee");
    fs::create_dir_all(chemin.join("occupe")).unwrap();
    let mut session = essais::session(&[(4.8, 47.0)]);
    session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    assert!(session.couche().unwrap().donnees_a_sauver);
    fs::remove_dir_all(&chemin).unwrap();
    session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    assert!(chemin.is_file());
    assert!(!session.couche().unwrap().donnees_a_sauver);
    fs::remove_file(&chemin).unwrap();
}

#[test]
fn la_sauvegarde_garde_la_frappe_sans_en_faire_un_geste() {
    let chemin = chemin_test("en_frappe");
    let mut session = essais::session(&[(4.8, 47.0)]);
    session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    let nom_ecrit = || {
        let texte = fs::read_to_string(&chemin).expect("couche écrite");
        let couche = lire_geojson(&texte).expect("couche lisible");
        couche.objets[0].attributs["nom"].texte_saisie()
    };
    let c = session.couche.as_mut().expect("couche");
    c.saisir_attribut(0, "nom", "po".to_owned());
    session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    assert_eq!(nom_ecrit(), "po");
    let c = session.couche.as_mut().expect("couche");
    assert_eq!(
        c.couche.objets[0].attributs["nom"].texte_saisie(),
        "objet 0"
    );
    assert_eq!(c.revision, 0, "rien à annuler");
    // La frappe abandonnée, le fichier reprend la valeur de la couche
    c.saisie = None;
    session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    assert_eq!(nom_ecrit(), "objet 0");
    fs::remove_file(&chemin).unwrap();
}

#[test]
fn les_objets_visibles_suivent_la_recherche_et_la_couche() {
    let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.1)]);
    let c = session.couche_mut().unwrap();
    assert_eq!(*c.indices_visibles(), [0, 1]);
    assert!(Arc::ptr_eq(&c.indices_visibles(), &c.indices_visibles()));
    c.recherche = "Borne".to_owned();
    assert!(c.indices_visibles().is_empty());
    c.poser_attribut(1, "nom", Valeur::Texte("borne".to_owned()));
    assert_eq!(*c.indices_visibles(), [1]);
    session.supprimer_objet(0);
    assert_eq!(*session.couche_mut().unwrap().indices_visibles(), [0]);
}

/// Mesure à la demande, en version optimisée : coût par image d'une grosse couche.
#[test]
#[ignore = "mesure de durée"]
fn duree_d_une_grosse_couche() {
    let positions: Vec<_> = (0..50_000)
        .map(|i| (4.0 + f64::from(i) * 2e-5, 47.0))
        .collect();
    let mut session = essais::session(&positions);
    let c = session.couche_mut().unwrap();
    c.recherche = "objet 4".to_owned();
    for essai in ["recherche", "recherche gardée"] {
        let debut = Instant::now();
        assert!(!c.indices_visibles().is_empty());
        println!("{essai} : {:?}", debut.elapsed());
    }
    let chemin = chemin_test("duree");
    let debut = Instant::now();
    session.sauvegarder_session(&chemin);
    println!("sauvegarde, blocage : {:?}", debut.elapsed());
    session.terminer_sauvegarde();
    println!("sauvegarde, total : {:?}", debut.elapsed());
    fs::remove_file(&chemin).unwrap();
}

#[test]
fn une_couche_videe_de_ses_objets_est_restauree() {
    let chemin = chemin_test("videe");
    let mut session = essais::session(&[(4.8, 47.0)]);
    session.couche_mut().unwrap().couche.colonnes = vec!["nom".to_owned()];
    session.supprimer_objet(0);
    let reglages = session.sauvegarder_session(&chemin);
    session.terminer_sauvegarde();
    let mut restauree = SessionSig::default();
    restauree.restaurer_depuis_session(&reglages, &chemin);
    let couche = &restauree.couche().expect("couche vide").couche;
    assert!(couche.objets.is_empty());
    assert_eq!(couche.colonnes, ["nom"]);
    fs::remove_file(&chemin).unwrap();
}

fn attribut(session: &SessionSig, index: usize, colonne: &str) -> Valeur {
    session.couche().unwrap().couche.objets[index].attributs[colonne].clone()
}

fn carte_au_zoom(zoom: f64, lon: f64, lat: f64) -> (Projector<'static>, Rect) {
    let mut memoire = walkers::MapMemory::default();
    memoire.set_zoom(zoom).unwrap();
    let zone = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
    let centre = walkers::lon_lat(lon, lat);
    let projector = Projector::new(zone, &walkers::MercatorProjection, &memoire, centre);
    (projector, zone)
}

/// Nombre de formes dessinées par la couche sur la carte.
fn formes_dessinees(session: &SessionSig, projector: &Projector, zone: Rect) -> usize {
    let contexte = Context::default();
    let peintre = Painter::new(contexte, eframe::egui::LayerId::background(), zone);
    session.dessiner_sur_carte(projector, &peintre, zone, 15.0);
    let mut nombre = 0;
    peintre.for_each_shape(|_| nombre += 1);
    nombre
}

/// Couche de lignes de 40 sommets, longues de 0,04° vers l'est, une par latitude.
fn session_de_lignes(latitudes: &[f64]) -> SessionSig {
    let departs: Vec<_> = latitudes.iter().map(|&lat| (4.78, lat)).collect();
    let mut session = essais::session(&departs);
    let c = session.couche_mut().unwrap();
    for (objet, &lat) in c.couche.objets.iter_mut().zip(latitudes) {
        let sommet = |i| PointGeo {
            lon: 4.78 + f64::from(i) * 0.04 / 39.0,
            lat,
            z: None,
        };
        objet.geometrie = Geometrie::Ligne((0..40).map(sommet).collect());
    }
    c.recalculer();
    session
}

#[test]
fn la_carte_ne_dessine_que_les_objets_en_vue() {
    // Au zoom 18, les deux bouts de la première ligne sont hors de l'écran, mais elle le traverse.
    let (projector, zone) = carte_au_zoom(18.0, 4.8, 47.0);
    let session = session_de_lignes(&[47.0, 47.1]);
    assert_eq!(formes_dessinees(&session, &projector, zone), 1);
}

#[test]
#[ignore = "mesure de durée"]
fn duree_du_dessin_de_lignes_lointaines() {
    let latitudes: Vec<f64> = (0..5_000).map(|i| 47.1 + f64::from(i) * 1e-5).collect();
    let session = session_de_lignes(&latitudes);
    let (projector, zone) = carte_au_zoom(18.0, 4.8, 47.0);
    let debut = Instant::now();
    assert_eq!(formes_dessinees(&session, &projector, zone), 0);
    println!("dessin hors de vue : {:?}", debut.elapsed());
}

#[test]
fn un_clic_sur_la_carte_selectionne_puis_laisse_ouvrir_la_photo() {
    let (projector, _) = carte_au_zoom(18.0, 4.8, 47.0);
    let mut session = essais::session(&[(4.8, 47.0), (4.8003, 47.0), (4.8, 47.0005)]);
    let sommets = [(4.8, 47.0005), (4.801, 47.0005)];
    session.couche_mut().unwrap().couche.objets[2].geometrie = Geometrie::Ligne(
        sommets
            .map(|(lon, lat)| PointGeo { lon, lat, z: None })
            .to_vec(),
    );
    session.couche_mut().unwrap().recalculer();
    let ecran = |lon, lat| projeter(&projector, LonLat { lon, lat });

    let point = ecran(4.8003, 47.0);
    assert_eq!(
        session.objet_a_selectionner(&projector, point + vec2(6.0, 0.0)),
        Some(1)
    );
    session.selectionner(1);
    assert_eq!(session.objet_a_selectionner(&projector, point), None);
    // Une ligne se prend sur son tracé, entre ses sommets, mais de près seulement.
    let milieu = ecran(4.8005, 47.0005);
    assert_eq!(
        session.objet_a_selectionner(&projector, milieu + vec2(0.0, 4.0)),
        Some(2)
    );
    assert_eq!(
        session.objet_a_selectionner(&projector, milieu + vec2(0.0, 8.0)),
        None
    );
    session.couche_mut().unwrap().visible = false;
    assert_eq!(session.objet_a_selectionner(&projector, milieu), None);
}

#[test]
fn annuler_et_refaire_rendent_la_couche_exacte() {
    let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
    let couche = |session: &SessionSig| session.couche().unwrap().couche.clone();
    let depart = couche(&session);
    let c = session.couche_mut().unwrap();
    // « verif » n'existe pas encore : annuler retire aussi la colonne.
    c.poser_attribut(0, "verif", Valeur::Texte("vérifié".to_owned()));
    c.objet_selectionne = Some(1);
    c.saisir_attribut(1, "nom", "autre".to_owned());
    c.terminer_saisie();
    session.supprimer_objet(0);
    session.ajouter_point_carte(LonLat {
        lon: 5.0,
        lat: 47.0,
    });
    let arrivee = couche(&session);
    for _ in 0..4 {
        assert!(session.dernier_geste().is_some());
        session.annuler();
    }
    assert_eq!(couche(&session), depart);
    assert!(session.dernier_geste().is_none());
    for _ in 0..4 {
        session.refaire();
    }
    assert_eq!(couche(&session), arrivee);
    assert!(session.geste_a_refaire().is_none());
}

#[test]
fn suppr_vise_l_objet_selectionne() {
    let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
    let presser = |session: &SessionSig| {
        let contexte = Context::default();
        let entree = eframe::egui::RawInput {
            events: vec![eframe::egui::Event::Key {
                key: Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut vise = None;
        let mut sortie = contexte.run_ui(entree, |ui| {
            vise = vise.or(session.suppression_au_clavier(ui.ctx()));
        });
        sortie.textures_delta.clear();
        vise
    };
    assert_eq!(presser(&session), None, "rien de sélectionné");
    session.couche_mut().unwrap().objet_selectionne = Some(1);
    assert_eq!(presser(&session), Some(1));
    session.couche_mut().unwrap().visible = false;
    assert_eq!(presser(&session), None, "couche masquée");
}

#[test]
fn la_frappe_n_est_interpretee_qu_a_la_fin() {
    let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
    let c = session.couche_mut().unwrap();
    c.objet_selectionne = Some(0);
    for texte in ["1", "1,", "1,0", "1,05"] {
        c.saisir_attribut(0, "nom", texte.to_owned());
        assert_eq!(c.texte_attribut(0, "nom"), texte);
    }
    // Une sauvegarde automatique pendant la frappe écrit la valeur sans toucher au champ.
    c.appliquer_saisie();
    assert_eq!(c.texte_attribut(0, "nom"), "1,05");
    // Sélectionner un autre objet termine la frappe du premier, sans rien écrire sur le second.
    c.saisir_attribut(0, "nom", "mur haut ".to_owned());
    c.objet_selectionne = Some(1);
    c.terminer_saisie_ailleurs();
    assert_eq!(
        attribut(&session, 0, "nom"),
        Valeur::Texte("mur haut".to_owned())
    );
    assert_eq!(
        attribut(&session, 1, "nom"),
        Valeur::Texte("objet 1".to_owned())
    );
    assert!(session.couche().unwrap().modifiee);
}

#[test]
fn revalider_un_nombre_garde_toutes_ses_decimales() {
    let mut session = essais::session(&[(4.8, 47.0)]);
    let c = session.couche_mut().unwrap();
    c.poser_attribut(0, "cote", Valeur::Nombre(12_345.678_9));
    c.modifiee = false;
    let texte = c.texte_attribut(0, "cote");
    assert_eq!(texte, "12345,6789");
    c.saisir_attribut(0, "cote", texte);
    c.terminer_saisie();
    assert!(!c.modifiee, "valeur inchangée");
    assert_eq!(attribut(&session, 0, "cote"), Valeur::Nombre(12_345.678_9));
}

#[test]
fn supprimer_un_objet_abandonne_recalage_et_frappe() {
    let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
    session.recalage_photo = Some(RecalageEnCours {
        index_objet: 0,
        id_photo: "photo".to_owned(),
        decalage_initial: None,
        geste: None,
        sol_lu: true,
    });
    let c = session.couche_mut().unwrap();
    c.saisir_attribut(0, "nom", "à perdre".to_owned());
    session.supprimer_objet(0);
    assert!(!session.recalage_en_cours());
    session.appliquer_saisie();
    assert_eq!(
        attribut(&session, 0, "nom"),
        Valeur::Texte("objet 1".to_owned())
    );
}

#[test]
fn annuler_un_recalage_apres_une_autre_modification_est_un_geste_de_plus() {
    let recale = |session: &SessionSig| {
        let objets = &session.couche.as_ref().expect("couche").couche.objets;
        objets[0].recalages.contains_key("photo")
    };
    let mut session = essais::session(&[(4.8, 47.0)]);
    let c = session.couche_mut().unwrap();
    let geste = c.retenir_objet(0);
    let decale = Recalage {
        decalage: [0.1, 0.0],
        position: None,
        sequence: None,
        automatique: false,
    };
    c.couche.objets[0]
        .recalages
        .insert("photo".to_owned(), decale);
    c.poser_attribut(0, "nom", Valeur::Texte("renommé".to_owned()));
    session.annuler_recalage(RecalageEnCours {
        index_objet: 0,
        id_photo: "photo".to_owned(),
        decalage_initial: None,
        geste,
        sol_lu: true,
    });
    assert!(!recale(&session));
    session.annuler();
    assert_eq!(
        attribut(&session, 0, "nom"),
        Valeur::Texte("renommé".to_owned()),
        "seule l'annulation du recalage est défaite"
    );
    assert!(recale(&session));
    session.annuler();
    session.annuler();
    assert!(!recale(&session));
}

#[test]
fn une_nouvelle_couche_abandonne_les_demandes_sur_l_ancienne() {
    let mut session = essais::session(&[(4.8, 47.0)]);
    session.a_confirmer = Some(ActionSensible::Supprimer(0));
    session.demande_fiche_objet = Some(0);
    let couche = essais::session(&[(4.9, 47.0)]).couche.unwrap().couche;
    session.tache_fichier = Some(Tache::lancer(&Context::default(), move || {
        Ok(Some(ResultatFichier::Import {
            couche,
            nom: "nouvelle".to_owned(),
            chemin_geojson: None,
        }))
    }));
    while session.tache_fichier.is_some() {
        session.relever();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(session.a_confirmer(), None);
    assert_eq!(session.prendre_demande_fiche_objet(), None);
}

#[test]
fn les_actions_qui_perdent_du_travail_se_confirment() {
    let mut session = essais::session(&[(4.8, 47.0)]);
    assert_eq!(
        session.autoriser(ActionSensible::Retirer),
        Some(ActionSensible::Retirer),
        "rien à perdre"
    );
    assert_eq!(session.autoriser(ActionSensible::Supprimer(0)), None);
    assert_eq!(
        session.prendre_a_confirmer(),
        Some(ActionSensible::Supprimer(0))
    );
    session.couche_mut().unwrap().marquer_modifiee();
    assert_eq!(session.autoriser(ActionSensible::Importer), None);
    assert!(session.a_confirmer().is_some());
}

#[test]
fn un_import_ne_remplace_pas_une_couche_changee_entre_temps() {
    for (changee_entre_temps, attendu) in [(false, 2), (true, 1)] {
        let importee = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
        let importee = importee.couche().unwrap().couche.clone();
        let import = Tache::lancer(&Context::default(), move || {
            Ok(Some(ResultatFichier::Import {
                couche: importee,
                nom: "routes.csv".to_owned(),
                chemin_geojson: None,
            }))
        });
        let mut session = SessionSig {
            tache_fichier: Some(import),
            ..SessionSig::default()
        };
        if changee_entre_temps {
            session.creer_la_couche_du_releve("Relevé".to_owned());
            session.ajouter_point_carte(LonLat {
                lon: 4.8,
                lat: 47.0,
            });
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while session.en_cours_fichier() && Instant::now() < limite {
            session.relever();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(session.nombre_objets(), attendu, "{:?}", session.message());
    }
}

#[test]
fn une_modification_pendant_l_enregistrement_reste_a_enregistrer() {
    for (modifiee_entre_temps, attendu) in [(false, false), (true, true)] {
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.couche_mut().unwrap().marquer_modifiee();
        let revision = session.couche().unwrap().revision;
        if modifiee_entre_temps {
            session.couche_mut().unwrap().marquer_modifiee();
        }
        session.tache_fichier = Some(Tache::lancer(&Context::default(), move || {
            Ok(Some(ResultatFichier::Enregistre {
                chemin: None,
                nom: None,
                message: String::new(),
                revision,
            }))
        }));
        let limite = Instant::now() + Duration::from_secs(5);
        while session.en_cours_fichier() && Instant::now() < limite {
            session.relever();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(session.couche().unwrap().modifiee, attendu);
    }
}

#[test]
fn annuler_recalage_apres_enregistrement_remarque_la_couche_modifiee() {
    let mut session = essais::session(&[(4.8, 47.0)]);
    let c = session.couche_mut().unwrap();
    let geste = c.retenir_objet(0);
    c.couche.objets[0].recalages.insert(
        "photo".to_owned(),
        Recalage {
            decalage: [0.1, 0.0],
            position: None,
            sequence: None,
            automatique: false,
        },
    );
    c.marquer_modifiee();
    let rev_enregistree = c.revision;
    c.modifiee = false;
    session.annuler_recalage(RecalageEnCours {
        index_objet: 0,
        id_photo: "photo".to_owned(),
        decalage_initial: None,
        geste,
        sol_lu: true,
    });
    let c = session.couche().unwrap();
    assert!(c.modifiee);
    assert!(c.revision > rev_enregistree);

    // Sans changement de décalage, la couche ne redevient pas modifiée.
    let mut session = essais::session(&[(4.8, 47.0)]);
    session.annuler_recalage(RecalageEnCours {
        index_objet: 0,
        id_photo: "photo".to_owned(),
        decalage_initial: None,
        geste: None,
        sol_lu: true,
    });
    assert!(!session.couche().unwrap().modifiee);
}

#[test]
fn remplacer_la_couche_annule_la_tache_d_altitudes() {
    let mut session = essais::session(&[(4.8, 47.0)]);
    session.tache_altitudes = Some(Tache::lancer(&Context::default(), || Ok(Vec::new())));
    let nouvelle = essais::session(&[(4.9, 47.0)]).couche.unwrap();
    session.remplacer_la_couche(nouvelle);
    assert!(session.tache_altitudes.is_none());
}

#[test]
fn une_couche_videe_se_relit_meme_avec_une_entite_nulle() {
    let mut couche = lire_geojson(
        r#"{"type":"FeatureCollection","features":[null,
            {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[4.8,47.0]}}]}"#,
    )
    .expect("un point valide");
    couche.objets.clear();
    let ecrite = ecrire_geojson(&couche).expect("écriture");
    let relue = lire_couche_gardee(&ecrite, &[]).expect("relecture");
    assert!(relue.objets.is_empty());
    assert_eq!(relue.entites_gardees, [serde_json::Value::Null]);
}

#[test]
fn une_couche_videe_se_relit_avec_une_geometrie_sans_sommet() {
    let mut couche = lire_geojson(
        r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{},"geometry":{"type":"LineString","coordinates":[]}},
            {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[4.8,47.0]}}]}"#,
    )
    .expect("un point valide");
    couche.objets.clear();
    let ecrite = ecrire_geojson(&couche).expect("écriture");
    let relue = lire_couche_gardee(&ecrite, &[]).expect("relecture");
    assert!(relue.objets.is_empty());
    assert_eq!(relue.nb_ignores, 1);
    assert!(lire_couche_gardee(r#"{"type":"FeatureCollection"}"#, &[]).is_err());
}
