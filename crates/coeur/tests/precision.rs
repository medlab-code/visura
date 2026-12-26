// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Précision : mêmes résultats que `py/core/precision.py` (cas de `tests/references/precision.json`).
//!
//! Les scènes complètes sont celles de `PrecisionChecker` avec un faux service synchrone : le journal de leurs lectures
//! (recherches de photos voisines, altitudes du sol) est rejoué dans l'ordre par la petite fonction `enchainer`, qui
//! appelle les fonctions de `coeur::precision` comme le fera l'application, et vérifie que chaque lecture demandée est
//! bien celle du Python.

mod commun;

use coeur::precision::{
    Depart, IssuePortion, NOMBRE_RECHERCHE_AUTRES, NOMBRE_VOISINES, PhotoAvecHauteur, PhotoVoisine,
    Resultat, SolLu, SuiteSequence, Terrain, apres_autre_portion, apres_premiere_portion,
    centres_autres_portions, choisir_photos_de_portion, demarrer, position_inconnue,
    sans_autre_portion, texte_calcule, texte_etat, verifier_hauteurs, verifier_portion,
};
use coeur::sol_vehicule::SourceSol;
use commun::*;
use geo::geodesie::LonLat;
use serde_json::Value;
use std::slice::Iter;

fn fichier() -> Value {
    lire_cas(include_str!("references/precision.json"))
}

/// Tolérance sur les positions lues dans le journal : le Python écrit les emprises à 1e-7° près.
const TOLERANCE_CENTRE: f64 = 1e-6;

fn source(nom: &str) -> SourceSol {
    match nom {
        "LidarHd" => SourceSol::LidarHd,
        "RgeAlti" => SourceSol::RgeAlti,
        autre => panic!("source inconnue {autre}"),
    }
}

fn terrain(nom: &str) -> Terrain {
    match nom {
        "Absent" => Terrain::Absent,
        "Inconnu" => Terrain::Inconnu,
        autre => Terrain::Connu(source(autre)),
    }
}

/// Compare un résultat à celui du Python.
fn comparer_resultat(ecarts: &mut Ecarts, obtenu: &Resultat, attendu: &Value, contexte: &str) {
    ecarts.comparer_option(
        "précision (m)",
        obtenu.precision,
        &attendu["precision"],
        SANS_UNITE,
    );
    assert_eq!(
        obtenu.terrain,
        terrain(attendu["terrain"].as_str().unwrap()),
        "{contexte}"
    );
    let motif = attendu["motif"].as_str().unwrap();
    if obtenu.motif.contains("hauteur de caméra invraisemblable") {
        // Le Python refuse aussi ces photos, mais annonce un écart variable, même de 0 cm.
        assert!(motif.contains("écart RTK − sol variable de"), "{contexte}");
    } else {
        assert_eq!(obtenu.motif, motif, "{contexte}");
    }
    assert_eq!(
        obtenu.nombre_photos as u64,
        attendu["nombre_photos"].as_u64().unwrap(),
        "{contexte}"
    );
    ecarts.comparer_option(
        "dispersion (m)",
        obtenu.dispersion,
        &attendu["dispersion"],
        SANS_UNITE,
    );
    ecarts.comparer_option(
        "hauteur de caméra (m)",
        obtenu.hauteur_camera,
        &attendu["hauteur_camera"],
        SANS_UNITE,
    );
    assert_eq!(
        obtenu.provisoire,
        attendu["provisoire"].as_bool().unwrap(),
        "{contexte}"
    );
}

fn resultat_ecrit(e: &Value) -> Resultat {
    Resultat {
        precision: option_nombre(&e["precision"]),
        terrain: terrain(e["terrain"].as_str().unwrap()),
        motif: e["motif"].as_str().unwrap().to_string(),
        nombre_photos: e["nombre_photos"].as_u64().unwrap() as usize,
        dispersion: option_nombre(&e["dispersion"]),
        hauteur_camera: option_nombre(&e["hauteur_camera"]),
        provisoire: e["provisoire"].as_bool().unwrap(),
    }
}

/// Position précise sur un sol RGE ALTI : mode dégradé dans Visura, pas dans le code du Python.
fn degrade_seulement_dans_visura(r: &Resultat) -> bool {
    r.precise() && r.terrain == Terrain::Connu(SourceSol::RgeAlti)
}

/// Ligne d'état du Python avec les deux écarts voulus de Visura : mode dégradé sur un sol RGE ALTI, et pas de conseil
/// de calage à la main (il n'existe plus).
fn etat_attendu(python: &str, resultat: Option<&Resultat>) -> String {
    let texte = python.trim_end_matches(" : calez-la sur deux objets verticaux");
    if resultat.is_some_and(degrade_seulement_dans_visura) {
        let texte = texte.trim_start_matches("⚠ ");
        format!("⚠ {texte} : mode de mesure dégradé")
    } else {
        texte.to_string()
    }
}

/// Les trois textes d'un résultat comparés à ceux du Python.
fn comparer_textes(resultat: Option<&Resultat>, attendus: &Value, contexte: &str) {
    assert_eq!(
        texte_calcule(resultat),
        attendus["calcule"].as_str().unwrap(),
        "{contexte}"
    );
    for e in attendus["etat"].as_array().unwrap() {
        let obtenu = texte_etat(
            resultat,
            option_nombre(&e["annoncee"]),
            e["inclinaison"].as_str().unwrap(),
            e["manquante"].as_bool().unwrap(),
        );
        let attendu = etat_attendu(e["texte"].as_str().unwrap(), resultat);
        assert_eq!(obtenu, attendu, "{contexte}");
    }
}

#[test]
fn verifier_hauteurs_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut precises, mut refusees) = (0, 0);
    for c in cas(&fichier, "verifier_hauteurs") {
        let photos: Vec<PhotoAvecHauteur> = c["entree"]["photos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| PhotoAvecHauteur {
                position: point_lon_lat(nombre(&p[0]), nombre(&p[1])),
                hauteur: nombre(&p[2]),
            })
            .collect();
        let r = verifier_hauteurs(&photos, source(c["entree"]["source"].as_str().unwrap()));
        comparer_resultat(&mut ecarts, &r, &c["sortie"], &c["entree"].to_string());
        if r.precise() {
            precises += 1;
        } else {
            refusees += 1;
        }
    }
    assert!(precises > 0 && refusees > 0);
    ecarts.afficher("precision::verifier_hauteurs");
}

#[test]
fn textes_comme_python() {
    let fichier = fichier();
    for c in cas(&fichier, "textes") {
        if c["entree"].is_null() {
            assert_eq!(c["sortie"]["degrade"], false);
            comparer_textes(None, &c["sortie"], "vérification pas faite");
            continue;
        }
        let r = resultat_ecrit(&c["entree"]);
        let degrade_python = c["sortie"]["degrade"].as_bool().unwrap();
        assert_eq!(
            r.degrade(),
            degrade_python || degrade_seulement_dans_visura(&r)
        );
        comparer_textes(Some(&r), &c["sortie"], &c["entree"].to_string());
    }
}

/// Journal des lectures du Python, dans l'ordre : ce que l'application lirait.
struct Journal<'a>(Iter<'a, Value>);

impl Journal<'_> {
    fn suivante(&mut self, genre: &str) -> &Value {
        let entree = self
            .0
            .next()
            .expect("le journal est épuisé : une lecture de trop");
        assert_eq!(entree["type"], genre, "lecture {entree}");
        entree
    }

    /// Altitudes du sol sous `points` (le Python a lu les mêmes points) ou l'erreur du service.
    fn sol(&mut self, points: &[LonLat]) -> Result<SolLu, String> {
        let entree = self.suivante("sol");
        let lus = entree["points"].as_array().unwrap();
        assert_eq!(lus.len(), points.len());
        for (lu, p) in lus.iter().zip(points) {
            assert!(
                (nombre(&lu[0]) - p.lon).abs() < 1e-12 && (nombre(&lu[1]) - p.lat).abs() < 1e-12
            );
        }
        if let Some(erreur) = entree["erreur"].as_str() {
            return Err(erreur.to_string());
        }
        Ok(SolLu {
            altitudes: entree["altitudes"]
                .as_array()
                .unwrap()
                .iter()
                .map(option_nombre)
                .collect(),
            source: entree["source"].as_str().map(source),
        })
    }

    /// Photos voisines de `centre` (le Python a cherché au même endroit, le même nombre de photos).
    fn voisines(&mut self, centre: LonLat, limite: usize) -> Result<Vec<PhotoVoisine>, String> {
        let entree = self.suivante("recherche");
        assert_eq!(entree["limite"].as_u64().unwrap() as usize, limite);
        let lu = &entree["centre"];
        assert!((nombre(&lu[0]) - centre.lon).abs() < TOLERANCE_CENTRE);
        assert!((nombre(&lu[1]) - centre.lat).abs() < TOLERANCE_CENTRE);
        if let Some(erreur) = entree["erreur"].as_str() {
            return Err(erreur.to_string());
        }
        Ok(entree["photos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| PhotoVoisine {
                position: lon_lat(p),
                altitude_ngf: option_nombre(&p["altitude"]),
                meme_sequence: p["meme_sequence"].as_bool().unwrap(),
            })
            .collect())
    }

    /// Vérification de la portion de séquence autour de `centre`.
    fn portion(&mut self, centre: LonLat) -> IssuePortion {
        let voisines = self.voisines(centre, NOMBRE_VOISINES);
        let photos = match choisir_photos_de_portion(voisines.as_deref().map_err(String::clone)) {
            Ok(photos) => photos,
            Err(issue) => return issue,
        };
        let points: Vec<LonLat> = photos.iter().map(|p| p.position).collect();
        verifier_portion(&photos, self.sol(&points))
    }

    /// Autres portions de la séquence, quand celle de la photo est refusée.
    fn autres_portions(&mut self, photo: LonLat, refusee: Resultat) -> Resultat {
        let Ok(voisines) = self.voisines(photo, NOMBRE_RECHERCHE_AUTRES) else {
            return refusee.en_provisoire();
        };
        let mut essayees = 0;
        for centre in centres_autres_portions(photo, &voisines) {
            let issue = self.portion(centre);
            if let Some(resultat) = apres_autre_portion(issue, &refusee, centre, photo) {
                return resultat;
            }
            essayees += 1;
        }
        sans_autre_portion(refusee, essayees)
    }
}

/// Ce que fera l'application : décider, lire, décider… jusqu'au résultat.
fn enchainer(e: &Value, journal: &mut Journal) -> Resultat {
    if e["position"].is_null() {
        return position_inconnue();
    }
    let position = lon_lat(&e["position"]);
    let depart = demarrer(
        option_nombre(&e["precision_declaree"]),
        e["differentielle"].as_bool().unwrap(),
        e["a_une_sequence"].as_bool().unwrap(),
        option_nombre(&e["altitude_camera"]),
    );
    match depart {
        Depart::PhotoSeule(a_lire) => a_lire.conclure(journal.sol(&[position])),
        Depart::PortionDeSequence => match apres_premiere_portion(journal.portion(position)) {
            SuiteSequence::Termine(resultat) => resultat,
            SuiteSequence::SolSousLaPhoto(a_lire) => a_lire.conclure(journal.sol(&[position])),
            SuiteSequence::AutresPortions(refusee) => journal.autres_portions(position, refusee),
        },
    }
}

#[test]
fn scenes_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for scene in cas(&fichier, "scenes") {
        let contexte = scene["genre"].as_str().unwrap();
        let mut journal = Journal(scene["journal"].as_array().unwrap().iter());
        let resultat = enchainer(&scene["entree"], &mut journal);
        assert!(
            journal.0.next().is_none(),
            "{contexte} : lectures du Python non faites"
        );
        comparer_resultat(&mut ecarts, &resultat, &scene["sortie"], contexte);
        comparer_textes(Some(&resultat), &scene["sortie"], contexte);
    }
    ecarts.afficher("precision (scènes complètes)");
}
