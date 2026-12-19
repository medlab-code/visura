// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profil en travers comparé au Python de `web-measures` (cas de `tools/cas_profil.py`) : scènes tirées au sort, et photos
//! réelles avec leurs tronçons BD TOPO et leur terrain LiDAR HD.
//!
//! Les écarts voulus (`docs/PROFILS.md`, § 3) sont hors de la comparaison : chutes et talus quand un bord ou la fin de la
//! distance examinée tombe entre deux points lus, que Visura interpole et que le site arrondit.

mod commun;

use coeur::profil::{
    COUPES, Cote, Devers, Lecture, NaturePente, Origine, OrigineBord, OrigineSeparateur, PAS,
    ParCote, Pente, Profil, Reglages, Route, TalusManuel, Terrain, Troncon, calculer,
};
use coeur::repere::PointLocal;
use commun::{Ecarts, LONGUEUR, SANS_UNITE, cas, lire_cas, nombre, nombres, option_nombre};
use serde_json::Value;

/// Le site arrondit le dévers au centième de point.
const DEVERS: f64 = 0.005 + 1e-9;
/// Il arrondit au décimètre la distance d'un carrefour, et au centimètre l'endroit où le terrain remonte.
const CARREFOUR: f64 = 0.05 + 1e-9;
const ARRET: f64 = 0.005 + 1e-9;

fn texte(v: &Value) -> &str {
    v.as_str().expect("texte")
}

fn troncon(v: &Value) -> Troncon {
    Troncon {
        ligne: v["ligne"]
            .as_array()
            .expect("ligne")
            .iter()
            .map(|p| PointLocal {
                est: nombre(&p[0]),
                nord: nombre(&p[1]),
            })
            .collect(),
        nom: v["nom"].as_str().map(str::to_owned),
        nature: texte(&v["nature"]).to_owned(),
        importance: texte(&v["importance"]).to_owned(),
        niveau: i32::try_from(v["niveau"].as_i64().expect("niveau")).expect("niveau"),
        carrossable: v["carrossable"].as_bool().expect("booléen"),
    }
}

fn nom(cote: Cote) -> &'static str {
    match cote {
        Cote::Gauche => "gauche",
        Cote::Droit => "droit",
    }
}

/// Élément de `liste` pour ce travers et ce côté.
fn du_travers(liste: &Value, le_long: f64, cote: Cote) -> &Value {
    liste
        .as_array()
        .expect("liste")
        .iter()
        .find(|t| nombre(&t["le_long"]) == le_long && texte(&t["cote"]) == nom(cote))
        .unwrap_or_else(|| panic!("travers {le_long} {cote:?} absent du Python"))
}

fn reglages(entree: &Value) -> Reglages {
    let coupes = nombres(&entree["coupes"]);
    let talus = |cote| {
        let v = &entree["talus"][nom(cote)];
        (!v.is_null()).then(|| TalusManuel {
            haut: nombre(&v[0]),
            pied: nombre(&v[1]),
        })
    };
    Reglages {
        zone: nombre(&entree["zone"]),
        coupes: COUPES.map(|c| coupes.contains(&c)),
        bords: ParCote {
            gauche: option_nombre(&entree["bords"]["gauche"]),
            droit: option_nombre(&entree["bords"]["droit"]),
        },
        talus: ParCote {
            gauche: talus(Cote::Gauche),
            droit: talus(Cote::Droit),
        },
    }
}

/// Ce qui est compté pour s'assurer que la comparaison porte sur assez de cas.
#[derive(Debug, Default)]
struct Compte {
    bords: usize,
    chutes: usize,
    talus: usize,
    devers: usize,
    /// Chute égale sur deux travers : le site garde le premier, Visura le plus proche de la photo.
    egalites: usize,
}

#[derive(Default)]
struct Comparaison {
    ecarts: Ecarts,
    compte: Compte,
}

impl Comparaison {
    /// Profil de Visura pour l'entrée d'un cas, comparé à la sortie du Python. `lu` : entrée qui donne les tronçons et
    /// les altitudes.
    fn comparer(&mut self, cas: &Value, lu: &Value) -> Profil {
        let (entree, sortie) = (&cas["entree"], &cas["sortie"]);
        let troncons: Vec<Troncon> = lu["troncons"]
            .as_array()
            .expect("tronçons")
            .iter()
            .map(troncon)
            .collect();
        let route = Route::de_la_photo(&troncons, option_nombre(&entree["cap"])).expect("route");
        self.comparer_carrefour(&route, &sortie["carrefour"]);
        let origine = match texte(&entree["origine"]) {
            "camera" => Origine::Camera,
            _ => Origine::Axe,
        };
        let lecture = Lecture::preparer(&route, origine);
        let reglages = reglages(entree);
        let terrain = terrain(&lecture, &reglages, &lu["altitudes"]);
        let profil = calculer(&lecture, &terrain, &reglages).expect("profil");
        self.comparer_bords(&lecture, &profil, &sortie["travers"]);
        for cote in Cote::TOUS {
            let attendu = &sortie["cotes"][nom(cote)];
            if attendu["comparable"].as_bool().expect("booléen") {
                self.comparer_cote(&profil, cote, attendu);
            }
        }
        if sortie["bords_lus"].as_bool().expect("booléen") {
            self.comparer_devers(profil.devers, &sortie["devers"]);
        }
        profil
    }

    fn comparer_carrefour(&mut self, route: &Route, attendu: &Value) {
        let obtenu = route.carrefour_proche();
        self.ecarts.comparer_option(
            "carrefour",
            obtenu.map(|c| c.distance),
            &attendu["distance"],
            CARREFOUR,
        );
        if let Some(carrefour) = obtenu {
            let voies: Vec<&str> = attendu["voies"]
                .as_array()
                .expect("voies")
                .iter()
                .map(texte)
                .collect();
            assert_eq!(carrefour.voies, voies);
        }
    }

    fn comparer_bords(&mut self, lecture: &Lecture, profil: &Profil, attendus: &Value) {
        assert_eq!(
            profil.travers.len(),
            attendus.as_array().expect("travers").len()
        );
        for demi in &profil.travers {
            let attendu = du_travers(attendus, demi.le_long, demi.cote);
            let lu = lecture
                .travers
                .iter()
                .find(|t| t.le_long == demi.le_long && t.cote == demi.cote)
                .expect("travers lu");
            let e = &mut self.ecarts;
            e.comparer(
                "bord type",
                lu.bord_type,
                nombre(&attendu["bord_type"]),
                LONGUEUR,
            );
            e.comparer_option("autre axe", lu.autre_axe, &attendu["autre_axe"], LONGUEUR);
            let origine = match demi.bord.origine {
                OrigineBord::Relief => "relief",
                OrigineBord::Voisins => "voisins",
                OrigineBord::LargeurType => "largeur",
                OrigineBord::Manuel => "manuel",
            };
            assert_eq!(origine, texte(&attendu["origine"]));
            e.comparer(
                "bord",
                demi.bord.distance,
                nombre(&attendu["bord"]),
                LONGUEUR,
            );
            let separateur = &attendu["separateur"];
            assert_eq!(demi.separateur.is_none(), separateur.is_null());
            if let Some(obtenu) = demi.separateur {
                let origine = match obtenu.origine {
                    OrigineSeparateur::Marches => "marches",
                    OrigineSeparateur::Bosse => "bosse",
                    OrigineSeparateur::LargeurType => "largeur",
                };
                assert_eq!(origine, texte(&separateur[2]));
                e.comparer("séparateur", obtenu.debut, nombre(&separateur[0]), LONGUEUR);
                e.comparer("séparateur", obtenu.fin, nombre(&separateur[1]), LONGUEUR);
            }
            let pas = demi.bord.distance / PAS;
            if (pas - pas.round()).abs() < 1e-9 {
                e.comparer_option("arrêt", demi.arret, &attendu["arret"], ARRET);
            }
            self.compte.bords += 1;
        }
    }

    fn comparer_cote(&mut self, profil: &Profil, cote: Cote, attendu: &Value) {
        let obtenu = profil.cotes.du(cote);
        self.ecarts
            .comparer_option("arrêt médian", obtenu.arret, &attendu["arret"], LONGUEUR);
        assert_eq!(obtenu.chute.is_none(), attendu["chute"].is_null());
        let Some(chute) = obtenu.chute else { return };
        let chute_attendue = &attendu["chute"];
        let hauteur = nombre(&chute_attendue["hauteur"]);
        self.ecarts
            .comparer("hauteur de chute", chute.hauteur, hauteur, LONGUEUR);
        self.compte.chutes += 1;
        if chute.le_long != nombre(&chute_attendue["le_long"]) {
            assert!(chute.le_long.abs() <= nombre(&chute_attendue["le_long"]).abs());
            self.compte.egalites += 1;
            return;
        }
        self.ecarts.comparer(
            "distance de chute",
            chute.distance,
            nombre(&chute_attendue["distance"]),
            LONGUEUR,
        );
        assert_eq!(
            chute.au_moins,
            chute_attendue["au_moins"].as_bool().expect("booléen")
        );
        assert_eq!(obtenu.talus.is_none(), attendu["talus"].is_null());
        if let Some(talus) = obtenu.talus {
            let attendu = &attendu["talus"];
            assert_eq!(talus.le_long, nombre(&attendu["le_long"]));
            assert_eq!(talus.manuel, attendu["manuel"].as_bool().expect("booléen"));
            let valeurs = ["pente", "haut", "pied", "hauteur"].map(|cle| nombre(&attendu[cle]));
            self.comparer_pente(&talus.pente, &valeurs);
            let parties = attendu["parties"].as_array().expect("parties");
            assert_eq!(talus.parties.is_some(), !parties.is_empty());
            for (partie, attendue) in talus.parties.iter().flatten().zip(parties) {
                self.comparer_pente(partie, &nombres(attendue));
            }
            self.compte.talus += 1;
        }
    }

    /// `attendue` : pente, haut, pied et hauteur.
    fn comparer_pente(&mut self, pente: &Pente, attendue: &[f64]) {
        let e = &mut self.ecarts;
        e.comparer("pente du talus", pente.valeur(), attendue[0], SANS_UNITE);
        e.comparer("haut du talus", pente.haut.distance, attendue[1], LONGUEUR);
        e.comparer("pied du talus", pente.pied.distance, attendue[2], LONGUEUR);
        e.comparer("hauteur du talus", pente.hauteur(), attendue[3], LONGUEUR);
    }

    fn comparer_devers(&mut self, obtenu: Option<Devers>, attendu: &Value) {
        let mut comparer = |obtenu: f64, cle: &str| {
            self.ecarts
                .comparer("dévers", obtenu, nombre(&attendu[cle]), DEVERS);
        };
        let genre = match obtenu.expect("LiDAR HD") {
            Devers::Unique(pente) => {
                comparer(pente, "pente");
                "sens"
            }
            Devers::Toit(pente) => {
                comparer(pente, "pente");
                "toit"
            }
            Devers::ParMoitie { gauche, droite } => {
                comparer(gauche, "gauche");
                comparer(droite, "droite");
                "demi"
            }
            Devers::Indetermine => "indetermine",
        };
        assert_eq!(genre, texte(&attendu["type"]));
        self.compte.devers += 1;
    }
}

/// Altitudes lues par le Python, dans l'ordre des points de Visura : zéro sur les travers que le cas ne retient pas.
fn terrain(lecture: &Lecture, reglages: &Reglages, altitudes: &Value) -> Terrain {
    let mut lidar_hd: Vec<Option<f64>> = Vec::new();
    for travers in &lecture.travers {
        let rang = COUPES.iter().position(|&c| c == travers.le_long);
        if reglages.coupes[rang.expect("coupe")] {
            let lues = &du_travers(altitudes, travers.le_long, travers.cote)["z"];
            assert_eq!(lues.as_array().expect("altitudes").len(), travers.nombre());
            lidar_hd.extend(lues.as_array().into_iter().flatten().map(option_nombre));
        } else {
            lidar_hd.extend(vec![Some(0.0); travers.nombre()]);
        }
    }
    Terrain {
        lidar_hd,
        rge_alti: None,
    }
}

#[test]
fn scenes_tirees_au_sort() {
    let fichier = lire_cas(include_str!("references/profil.json"));
    let mut comparaison = Comparaison::default();
    for cas in cas(&fichier, "calculer") {
        comparaison.comparer(cas, &cas["entree"]);
    }
    comparaison.ecarts.afficher("scènes");
    let compte = comparaison.compte;
    eprintln!("{compte:?}");
    assert!(compte.chutes >= 50 && compte.talus >= 40 && compte.devers >= 30);
}

/// Photos citées dans le code du site. Aucune n'a de mesure de terrain : la comparaison montre la fidélité au site, pas
/// l'exactitude. Affiche les résultats côte à côte (`cargo test -p coeur --test profil -- --nocapture`).
#[test]
fn photos_reelles() {
    let fichier = lire_cas(include_str!("references/profil_photos.json"));
    let mut comparaison = Comparaison::default();
    let mut lu = &Value::Null;
    for cas in cas(&fichier, "calculer") {
        let entree = &cas["entree"];
        if !entree["troncons"].is_null() {
            lu = entree; // tronçons et altitudes sont écrits une fois pour les cas qui suivent
        }
        let profil = comparaison.comparer(cas, lu);
        eprintln!(
            "{} depuis {}, {} m, {} travers : plateforme {:.2} m, {:?}",
            texte(&cas["photo"]),
            texte(&entree["origine"]),
            nombre(&entree["zone"]),
            nombres(&entree["coupes"]).len(),
            profil.largeur.map_or(f64::NAN, |l| l.valeur),
            profil.devers,
        );
        for cote in Cote::TOUS {
            let attendu = &cas["sortie"]["cotes"][nom(cote)];
            eprintln!("    {:<6} {}", nom(cote), resume(&profil, cote, attendu));
        }
    }
    comparaison.ecarts.afficher("photos");
    eprintln!("{:?}", comparaison.compte);
}

/// Chute et talus de Visura, puis du site.
fn resume(profil: &Profil, cote: Cote, attendu: &Value) -> String {
    let obtenu = profil.cotes.du(cote);
    let ici = obtenu.chute.map_or("pas de chute".to_owned(), |c| {
        format!(
            "chute {}{:.2} m à {:.2} m",
            if c.au_moins { "≥ " } else { "" },
            c.hauteur,
            c.distance
        )
    });
    let talus = obtenu.talus.map_or(String::new(), |t| {
        let mur = t.pente.nature() == NaturePente::ParoiVerticale;
        format!(
            ", talus {:.0} %{}",
            100.0 * t.pente.valeur(),
            if mur { " (mur)" } else { "" }
        )
    });
    let chute = &attendu["chute"];
    let site = if chute.is_null() {
        "pas de chute".to_owned()
    } else {
        format!(
            "chute {:.2} m à {:.2} m, talus {:.0} %",
            nombre(&chute["hauteur"]),
            nombre(&chute["distance"]),
            100.0 * attendu["talus"]["pente"].as_f64().unwrap_or(f64::NAN)
        )
    };
    format!("{ici}{talus} | site : {site}")
}
