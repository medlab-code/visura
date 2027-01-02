// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::repere::PointLocal;
use coeur::simulation::objets::{Aplat, BandeCyclable, Ligne, Marque, Panneau};
use coeur::simulation::tampon::SourceDuTampon;

use super::*;
use crate::dossier::format::essais::PHOTO;
use crate::simulation::Pointage;
use crate::simulation::essais::{deux_vues_de, montrer, scene_de, verite};
use crate::simulation::vues::CadrageDeVue;

pub const AUTRE_PHOTO: &str = "507b4204-ff1f-411b-93ed-63c88df9e514";
/// Fichier écrit par la première version.
pub const TEMOIN: &str = include_str!("../simulation-v1.json");

pub fn svg(couleur: &str) -> DessinImporte {
    let texte = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"140mm\" height=\"140mm\" viewBox=\"0 0 1 1\">\
         <rect width=\"1\" height=\"1\" fill=\"{couleur}\"/></svg>"
    );
    import::dessiner("losange".to_owned(), Sorte::Svg, texte.as_bytes())
        .expect("SVG")
        .dessin
}

fn png() -> DessinImporte {
    let mut octets = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([0, 90, 200, 255]))
        .write_to(&mut octets, image::ImageFormat::Png)
        .expect("PNG");
    import::dessiner("fleche".to_owned(), Sorte::Png, octets.get_ref())
        .expect("PNG")
        .dessin
}

/// Deux vues d'un aménagement : un objet de chaque sorte, deux dessins importés, un effacement, un masque et un tampon.
pub fn complete() -> Simulation {
    let (mut simulation, une, autre) = deux_vues_de(PHOTO, AUTRE_PHOTO);
    montrer(&mut simulation, &une);
    simulation.ajouter(Objet::Bande(BandeCyclable::default()));
    simulation.ajouter(Objet::Ligne(Ligne::default()));
    simulation.ajouter(Objet::Marque(Marque::default()));
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.ajouter_un_dessin_importe(svg("#ff0000"));
    simulation.ajouter_un_dessin_importe(png());
    simulation.ajouter(Objet::Aplat(Aplat::default()));
    montrer(&mut simulation, &autre);
    simulation.reprendre_l_amenagement(PHOTO);
    let sol = verite(simulation.posee().expect("posée").pose);
    for (pointage, points) in [
        (Pointage::Effacements, &[(0.0, 6.0), (0.0, 30.0)][..]),
        (Pointage::Masques, &[(1.0, 8.0), (2.0, 8.0), (1.5, 12.0)]),
        (Pointage::Tampons, &[(4.0, 9.0), (5.0, 9.0), (4.5, 12.0)]),
    ] {
        simulation.choisir_le_pointage(pointage);
        for &(est, nord) in points {
            let direction = sol.direction_du_point(PointLocal { est, nord });
            simulation.pointer(&autre.id, direction.expect("direction"));
        }
    }
    simulation.regler_la_source(
        0,
        SourceDuTampon::Decalage {
            cap: -4.5,
            elevation: 0.25,
        },
    );
    simulation.photos.get_mut(PHOTO).expect("vue").cadrage = Some(CadrageDeVue {
        lacet: 0.25,
        tangage: -0.125,
        champ_vertical: 1.25,
    });
    simulation
}

pub fn texte(simulation: &Simulation) -> String {
    simulation.a_garder().expect("écriture").expect("à garder")
}

pub fn relire(texte: &str) -> Simulation {
    let mut simulation = Simulation::default();
    simulation.integrer(SimulationGardee::lire(texte).expect("lecture"));
    simulation
}

#[test]
fn l_etat_fait_l_aller_retour() {
    let avant = complete();
    let ecrit = texte(&avant);
    let apres = relire(&ecrit);
    assert_eq!(texte(&apres), ecrit);
    for photo in [PHOTO, AUTRE_PHOTO] {
        let (avant, apres) = (&avant.photos[photo], &apres.photos[photo]);
        assert_eq!(apres.saisie, avant.saisie, "{photo}");
        assert_eq!(apres.saisie.objets.len(), 7);
        assert_eq!(apres.repere, avant.repere);
        assert_eq!(apres.teintes, avant.teintes);
        assert_eq!(apres.cadrage, avant.cadrage);
    }
    assert_eq!(apres.importes().len(), 2);
    for (a, b) in apres.importes().iter().zip(avant.importes()) {
        assert_eq!((&a.nom, a.taille, a.sorte), (&b.nom, b.taille, b.sorte));
        assert!(a.octets == b.octets && a.image.data() == b.image.data());
    }
}

#[test]
fn rien_a_garder_sans_saisie_et_les_vues_vierges_sont_omises() {
    let mut simulation = Simulation::default();
    assert!(simulation.a_garder().expect("écriture").is_none());
    let (mut avec, _) = scene_de(PHOTO);
    avec.toucher(AUTRE_PHOTO);
    assert_eq!(
        SimulationGardee::lire(&texte(&avec))
            .expect("lecture")
            .nombre_de_photos(),
        1
    );
    simulation.toucher(PHOTO).pointage = Pointage::Masques;
    assert!(simulation.rien_a_garder());
    assert!(simulation.a_garder().expect("écriture").is_none());
}

#[test]
fn les_dessins_inutilises_sont_omis_et_les_rangs_refaits() {
    let (mut simulation, _) = scene_de(PHOTO);
    simulation.ajouter_un_dessin_importe(svg("#ff0000"));
    simulation.ajouter_un_dessin_importe(png());
    simulation.supprimer(0);
    let gardee = SimulationGardee::lire(&texte(&simulation)).expect("lecture");
    assert_eq!(gardee.dessins.len(), 1);
    assert_eq!(gardee.dessins[0].nom, "fleche");
    let mut objets = gardee.contenu.amenagements[0].objets.clone();
    let rangs: Vec<u32> = rangs_des_dessins(&mut objets).map(|r| *r).collect();
    assert_eq!(rangs, [0]);
}

#[test]
fn un_fichier_abime_est_refuse_sans_panique() {
    let base: Value = serde_json::from_str(TEMOIN).expect("JSON");
    let abime = |chemin: &str, valeur: Value| {
        let mut fichier = base.clone();
        *fichier.pointer_mut(chemin).expect(chemin) = valeur;
        SimulationGardee::lire(&fichier.to_string())
            .err()
            .unwrap_or_else(|| panic!("{chemin} accepté"))
    };
    let dessin = "/amenagements/0/objets/4/objet/Panneau/dessins/0/Importe";
    assert!(abime(dessin, 9.into()).contains("dessin"));
    assert!(abime("/version", 0.into()).contains("simulation"));
    assert!(abime("/version", 2.into()).contains("plus récente"));
    assert!(abime("/format", "autre".into()).contains("simulation"));
    assert!(abime("/vues/0/photo", "a".into()).contains("identifiant"));
    let premiere = base["vues"][0]["photo"].clone();
    assert!(abime("/vues/1/photo", premiere).contains("deux vues"));
    assert!(abime("/vues/0/amenagement", 1.into()).contains("aménagement"));
    assert!(abime("/vues/0/repere/sens", 0.5.into()).contains("sens"));
    assert!(abime("/dessins/1/contenu/png", "@@@".into()).contains("abîmé"));
    assert!(abime("/dessins/1/contenu/png", "AAAA".into()).contains("illisible"));
    assert!(abime("/dessins/0/contenu/svg", "rien".into()).contains("illisible"));
    let saisie = "/dessins/2/contenu/compose/Agglomeration";
    let vide = abime(&format!("{saisie}/nom"), " ".into());
    assert!(
        vide.contains("illisible") && vide.contains("vide"),
        "{vide}"
    );
    let folle = abime(&format!("{saisie}/hauteur"), 1234.0.into());
    assert!(
        folle.contains("illisible") && folle.contains("série"),
        "{folle}"
    );
    assert!(abime(&format!("{saisie}/hauteur"), 1e300.into()).contains("nombre"));
    abime(saisie, Value::Null);
    abime("/dessins/0/largeur", Value::Null);
    abime("/vues/0/repere/origine", Value::Null);
    assert!(abime("/vues/0/repere/origine", 1e300.into()).contains("nombre"));
    for texte in ["", "[]", "null", &TEMOIN[..TEMOIN.len() / 2]] {
        assert!(SimulationGardee::lire(texte).is_err(), "{texte}");
    }
}

/// Ce fichier fige le format : il doit rester lisible, avec les mêmes valeurs. S'il ne l'est plus, changer [`VERSION`]
/// et savoir lire l'ancienne forme, sans toucher à ce fichier.
#[test]
fn le_fichier_de_la_version_1_reste_lisible() {
    let simulation = relire(TEMOIN);
    let une = &simulation.photos[PHOTO];
    let autre = &simulation.photos[AUTRE_PHOTO];
    assert_eq!(une.saisie.traits.len(), 6);
    assert_eq!(une.saisie.bord.len(), 4);
    assert_eq!(autre.saisie.effacements[0].points.len(), 2);
    assert_eq!(autre.saisie.masques[0].points.len(), 3);
    assert_eq!(autre.saisie.tampons[0].source, SourceDuTampon::Auto);
    assert_eq!(
        autre.saisie.tampons[1].source,
        SourceDuTampon::Decalage {
            cap: -4.5,
            elevation: 0.25
        }
    );
    assert!(!autre.saisie.tampons[1].visible);
    assert_eq!(une.ecart_au_bord_oppose, Some(-5.3));
    assert_eq!(une.cadrage.map(|c| c.lacet), Some(0.25));
    assert_eq!(autre.repere.origine, 22.0);
    assert_eq!(simulation.amenagements.len(), 1);
    let objets = &simulation.amenagements[&0].objets;
    assert!(matches!(objets[0].objet, Objet::Bande(b) if b.largeur == 1.5));
    assert!(matches!(objets[1].objet, Objet::Ligne(l) if l.largeur_u == 3.0));
    assert!(matches!(objets[2].objet, Objet::Marque(m) if m.abscisse == 10.0));
    assert!(matches!(objets[3].objet, Objet::Panneau(p) if p.hauteur == 1.0));
    assert!(matches!(objets[6].objet, Objet::Aplat(a) if a.largeur == 1.5 && a.fin.is_none()));
    let dessins: Vec<(&str, Sorte, [f64; 2])> = simulation
        .importes()
        .iter()
        .map(|d| (d.nom.as_str(), d.sorte, d.taille))
        .collect();
    assert_eq!(dessins[0].0, "losange");
    assert_eq!(dessins[0].1, Sorte::Svg);
    assert!((dessins[0].2[0] - 0.70).abs() < 1e-3);
    assert_eq!(dessins[1], ("fleche", Sorte::Png, [1.0, 0.5]));
    // Seule la saisie est écrite : la taille vient de la composition, pas de la largeur gardée
    let compose = &simulation.importes()[2];
    assert_eq!(compose.nom, "EB10 BEAUNE");
    let saisie = compose.compose.as_deref().expect("saisie");
    assert_eq!(saisie.composer().expect("composé").taille, compose.taille);
    assert!(matches!(objets[7].objet, Objet::Panneau(p) if p.abscisse == 30.0));
    for (rang, nom) in [(3, "D42b NOLAY"), (4, "D43 SAULIEU")] {
        let dessin = &simulation.importes()[rang];
        assert_eq!(dessin.nom, nom);
        let saisie = dessin.compose.as_deref().expect("saisie");
        assert_eq!(saisie.composer().expect("composé").taille, dessin.taille);
    }
    assert!(matches!(objets[9].objet, Objet::Panneau(p) if p.abscisse == 40.0));
}

#[test]
fn les_options_de_mat_et_la_proportion_s_enregistrent_et_se_relisent() {
    use coeur::simulation::objets::{NombreDeMats, Panneau, SectionDeMat};

    let (mut simulation, _) = scene_de(PHOTO);
    let panneau = Panneau {
        nombre_de_mats: NombreDeMats::Deux,
        section_de_mat: SectionDeMat::Rond76,
        echelle: 1.25,
        ..Panneau::default()
    };
    simulation.ajouter(Objet::Panneau(panneau));

    let ecrit = texte(&simulation);
    let valeur: Value = serde_json::from_str(&ecrit).expect("JSON");
    let json_panneau = &valeur["amenagements"][0]["objets"]
        .as_array()
        .expect("objets")
        .last()
        .expect("panneau")["objet"]["Panneau"];
    assert_eq!(json_panneau["nombre_de_mats"], "Deux");
    assert_eq!(json_panneau["section_de_mat"], "Rond76");
    assert_eq!(json_panneau["echelle"], 1.25);

    let relue = relire(&ecrit);
    let dernier = relue.amenagements[&0].objets.last().expect("panneau").objet;
    assert!(matches!(
        dernier,
        Objet::Panneau(p)
            if p.nombre_de_mats == NombreDeMats::Deux
                && p.section_de_mat == SectionDeMat::Rond76
                && (p.echelle - 1.25).abs() < 1e-9
    ));

    // Une échelle nulle ou négative est refusée à la relecture
    let rang = valeur["amenagements"][0]["objets"]
        .as_array()
        .expect("objets")
        .len()
        - 1;
    for mauvaise in [0.0, -1.0] {
        let mut abime = valeur.clone();
        abime["amenagements"][0]["objets"][rang]["objet"]["Panneau"]["echelle"] =
            serde_json::json!(mauvaise);
        let err = SimulationGardee::lire(&abime.to_string())
            .err()
            .expect("refus attendu");
        assert!(err.contains("échelle"), "{err}");
    }
}

#[test]
fn un_aplat_de_largeur_invalide_ou_demesuree_est_refuse() {
    let mut simulation = complete();
    simulation.ajouter(Objet::Aplat(Aplat::default()));
    let ecrit = texte(&simulation);
    let valeur: Value = serde_json::from_str(&ecrit).expect("JSON");
    let rang = valeur["amenagements"][0]["objets"]
        .as_array()
        .expect("objets")
        .len()
        - 1;
    for mauvaise in [1e7, -1.0, 0.0] {
        let mut abime = valeur.clone();
        abime["amenagements"][0]["objets"][rang]["objet"]["Aplat"]["largeur"] =
            serde_json::json!(mauvaise);
        let err = SimulationGardee::lire(&abime.to_string())
            .err()
            .expect("refus attendu");
        assert!(err.contains("dimension"), "{mauvaise} : {err}");
    }
}

#[test]
fn les_largeurs_de_dessin_et_d_effacement_invalides_sont_refusees() {
    let simulation = complete();
    let ecrit = texte(&simulation);
    let valeur: Value = serde_json::from_str(&ecrit).expect("JSON");

    let mut dessin_invalide = valeur.clone();
    dessin_invalide["dessins"][0]["largeur"] = serde_json::json!(100.0);
    let err = SimulationGardee::lire(&dessin_invalide.to_string())
        .err()
        .expect("refus attendu");
    assert!(err.contains("largeur du dessin"), "{err}");

    let mut effacement_invalide = valeur.clone();
    let idx_eff = effacement_invalide["vues"]
        .as_array()
        .expect("vues")
        .iter()
        .position(|v| {
            !v["saisie"]["effacements"]
                .as_array()
                .is_none_or(Vec::is_empty)
        })
        .expect("une vue avec effacement");
    effacement_invalide["vues"][idx_eff]["saisie"]["effacements"][0]["largeur"] =
        serde_json::json!(0.0);
    let err = SimulationGardee::lire(&effacement_invalide.to_string())
        .err()
        .expect("refus attendu");
    assert!(err.contains("largeur d'effacement"), "{err}");
}

#[test]
fn un_grand_travail_reste_enregistrable() {
    let mut valeur: Value = serde_json::from_str(&texte(&complete())).expect("JSON");
    let vue = valeur["vues"][0].clone();
    let vues = (0..2_500).map(|k| {
        let mut vue = vue.clone();
        vue["photo"] = format!("00000000-0000-4000-8000-{k:012}").into();
        vue
    });
    valeur["vues"] = vues.collect();
    // Plus de 64 Mo : cinq dessins importés de 10 Mo, en base64
    let grand = format!("{valeur}{}", " ".repeat(65 * 1024 * 1024));
    assert_eq!(verifier(&grand), Ok(()));
}
