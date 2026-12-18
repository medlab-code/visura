// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Comparaison avec le banc de l'étude D4 sur de vraies photos (essai ignoré, compilé pour les tests seulement).
//!
//! `/tmp/etude-d4/exporter_cas.py` écrit, pour quelques photos affichées et leurs deux voisines, les images en gris de la
//! bande utile (HD), le terrain rééchantillonné sur la grille de 31 × 31 points de Visura, les poses de départ, et le
//! résultat de la méthode du banc (images HD, puis SD). Cet essai relit ces cas, lance le recalage de Visura sur les
//! mêmes données, affiche les deux résultats côte à côte et les durées. Le dossier vient de `VISURA_CAS_D4`.
//!
//! ```text
//! VISURA_CAS_D4=/tmp/etude-d4/cas cargo test --release -p coeur --lib cas_du_banc -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::Value;

use crate::dessus::contour::{CAPTUR, CLIO_5_BLANCHE, Contour};
use crate::dessus::pose::PoseDessus;
use crate::dessus::raccords::camera::{Correction, INCONNUES};
use crate::dessus::raccords::gris::Panorama;
use crate::dessus::raccords::{Calcul, Refus, calculer, recaler};
use crate::dessus::scenes::une_pose;
use crate::dessus::source::{PhotoDessus, Photos};
use crate::dessus::terrain::Grille;
use crate::repere::PointLocal;

/// Image HD du banc : 12 288 × 6 144 pixels, grille de tuiles de 512 × 512 (24 × 12).
const LARGEUR_HD: usize = 12_288;
const TUILE: usize = 512;
/// Image SD : un sixième de la HD.
const LARGEUR_SD: usize = LARGEUR_HD / 6;
const HAUTEUR_SD: usize = 6_144 / 6;

struct Cas {
    nom: String,
    grille: Grille,
    positions: Vec<PointLocal>,
    poses: Vec<PoseDessus>,
    contour: Contour,
    /// Lignes HD (première, dernière) de la bande et ses niveaux de gris, une image par photo.
    lignes: (usize, usize),
    images: Vec<Vec<u8>>,
}

fn nombres(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

fn lire_cas(dossier: &Path, nom: &str) -> Cas {
    let meta: Value =
        serde_json::from_slice(&std::fs::read(dossier.join(format!("{nom}.json"))).unwrap())
            .unwrap();
    let grille = Grille::nouvelle(31, nombres(&meta["terrain"])).unwrap();
    let contour = match meta["contour"].as_str().unwrap() {
        "clio5-blanche" => Contour::Releve(&CLIO_5_BLANCHE),
        _ => Contour::Releve(&CAPTUR),
    };
    let (mut positions, mut poses, mut images) = (Vec::new(), Vec::new(), Vec::new());
    let mut lignes = (0, 0);
    for photo in meta["photos"].as_array().unwrap() {
        let [est, nord, cap, niveau, hauteur] =
            ["est", "nord", "cap", "niveau", "hauteur"].map(|c| photo[c].as_f64().unwrap());
        let verticale = nombres(&photo["verticale"]);
        positions.push(PointLocal { est, nord });
        poses.push(PoseDessus {
            niveau_sol: Some(niveau),
            verticale_vraie: [verticale[0], verticale[1], verticale[2]],
            ..une_pose(hauteur, cap, 0.0, 0.0)
        });
        let l = nombres(&photo["lignes"]);
        lignes = (l[0] as usize, l[1] as usize);
        images.push(std::fs::read(dossier.join(photo["fichier"].as_str().unwrap())).unwrap());
    }
    Cas {
        nom: nom.to_owned(),
        grille,
        positions,
        poses,
        contour,
        lignes,
        images,
    }
}

fn rgba_gris(valeurs: impl Iterator<Item = u8>) -> Vec<u8> {
    valeurs.flat_map(|v| [v, v, v, 255]).collect()
}

/// Image de base SD du banc (`sd_image`) : moyenne de 6 × 6 pixels HD, sur les lignes SD entièrement dans la bande ; noir
/// ailleurs.
fn panorama_sd(cas: &Cas, hd: &[u8]) -> Panorama {
    let (premiere, derniere) = cas.lignes;
    let (a, b) = (premiere.div_ceil(6), (derniere + 1) / 6);
    let sd = (0..LARGEUR_SD * HAUTEUR_SD).map(|k| {
        let (l, c) = (k / LARGEUR_SD, k % LARGEUR_SD);
        if l < a || l >= b {
            return 0;
        }
        let somme: u32 = (0..36)
            .map(|i| u32::from(hd[(6 * l + i / 6 - premiere) * LARGEUR_HD + 6 * c + i % 6]))
            .sum();
        (f64::from(somme) / 36.0).round() as u8
    });
    Panorama::depuis_rgba(LARGEUR_SD, HAUTEUR_SD, &rgba_gris(sd)).unwrap()
}

/// Image SD, puis toutes les tuiles HD de la bande.
fn panorama_hd(cas: &Cas, hd: &[u8]) -> Panorama {
    let mut panorama = panorama_sd(cas, hd)
        .avec_grille_hd(LARGEUR_HD / TUILE, 6_144 / TUILE, TUILE, TUILE)
        .unwrap();
    let (premiere, derniere) = cas.lignes;
    for ligne in premiere / TUILE..=derniere / TUILE {
        for colonne in 0..LARGEUR_HD / TUILE {
            let tuile = rgba_gris((0..TUILE * TUILE).map(|k| {
                hd[(ligne * TUILE + k / TUILE - premiere) * LARGEUR_HD
                    + colonne * TUILE
                    + k % TUILE]
            }));
            assert!(panorama.ajouter_tuile(colonne, ligne, &tuile));
        }
    }
    panorama
}

fn photos_du_cas<'a>(cas: &'a Cas, voisines: &'a [PhotoDessus<'a>]) -> Photos<'a> {
    Photos {
        affichee: PhotoDessus::nouvelle(cas.positions[0], &cas.poses[0], &cas.contour),
        voisines,
        sol: Some(&cas.grille),
    }
}

/// Calcule le cas trois fois et rend le dernier résultat, la meilleure durée (s) et la décision de [`recaler`].
fn calculer_le_cas(cas: &Cas, panoramas: &[Panorama]) -> (Result<Calcul, Refus>, f64, String) {
    let voisines: Vec<PhotoDessus> = (1..3)
        .map(|k| PhotoDessus::nouvelle(cas.positions[k], &cas.poses[k], &cas.contour))
        .collect();
    let photos = photos_du_cas(cas, &voisines);
    let references: Vec<&Panorama> = panoramas.iter().collect();
    // Meilleure de trois durées : la première touche des pages mémoire et des caches
    let mut meilleure = f64::INFINITY;
    let mut resultat = None;
    for _ in 0..3 {
        let t = Instant::now();
        resultat = Some(calculer(&photos, &references, false));
        meilleure = meilleure.min(t.elapsed().as_secs_f64());
    }
    let decision = match recaler(&photos, &references, false) {
        Ok(r) => format!("retenu, {} écarts restants", r.ecarts_restants.len()),
        Err(refus) => format!("refusé : {}", refus.texte()),
    };
    (resultat.unwrap(), meilleure, decision)
}

fn en_cm(valeur: Option<f64>) -> String {
    valeur.map_or("  --".to_owned(), |v| format!("{:5.1}", v * 100.0))
}

fn lire_python(dossier: &Path, nom: &str) -> Value {
    serde_json::from_slice(&std::fs::read(dossier.join(format!("{nom}.python.json"))).unwrap())
        .unwrap()
}

/// Écart maximal (par inconnue) entre les corrections de Visura et celles du banc, sur les trois photos.
fn ecart_aux_corrections_du_banc(rust: &[Correction], banc: &Value) -> Correction {
    let mut ecart = [0.0_f64; INCONNUES];
    for (k, photo) in banc.as_array().unwrap().iter().enumerate() {
        for (q, valeur) in nombres(photo).iter().enumerate() {
            ecart[q] = ecart[q].max((rust[k][q] - valeur).abs());
        }
    }
    ecart
}

#[test]
#[ignore = "demande les cas exportés par /tmp/etude-d4/exporter_cas.py (VISURA_CAS_D4)"]
fn cas_du_banc() {
    let Some(dossier) = std::env::var_os("VISURA_CAS_D4").map(PathBuf::from) else {
        panic!("VISURA_CAS_D4 : dossier des cas du banc");
    };
    let mut noms: Vec<String> = std::fs::read_dir(&dossier)
        .unwrap()
        .filter_map(|f| f.unwrap().file_name().into_string().ok())
        .filter_map(|f| f.strip_suffix(".json").map(str::to_owned))
        .filter(|f| !f.ends_with(".python"))
        .collect();
    noms.sort();
    eprintln!(
        "cas      image | bord avant, après (cm) : Visura | banc | corrections : Visura (tang. aff., roul. aff.) | écart max au banc (m, m, °, °, m, °) | mesures | durée"
    );
    for nom in noms {
        let cas = lire_cas(&dossier, &nom);
        let banc = lire_python(&dossier, &nom);
        for (mode, fabrique) in [
            ("SD", panorama_sd as fn(&Cas, &[u8]) -> Panorama),
            ("HD", panorama_hd),
        ] {
            let panoramas: Vec<Panorama> = cas.images.iter().map(|hd| fabrique(&cas, hd)).collect();
            let (calcul, duree, decision) = calculer_le_cas(&cas, &panoramas);
            let b = &banc[mode.to_lowercase()];
            let banc_avant = b["avant"][0].as_f64();
            let banc_apres = b["apres"][0].as_f64();
            match calcul {
                Ok(c) => {
                    let ecart =
                        ecart_aux_corrections_du_banc(&c.ajuste.corrections, &b["corrections"]);
                    eprintln!(
                        "{:8} {mode} | {} {} | {} {} | {:+.2} {:+.2} | {:.3} {:.3} {:.2} {:.2} {:.3} {:.2} | {}/{} sd {:.1} cm | {:.2} s",
                        cas.nom,
                        en_cm(Some(c.ecart_avant)),
                        en_cm(Some(c.ecart_apres)),
                        en_cm(banc_avant),
                        en_cm(banc_apres),
                        c.ajuste.corrections[0][2],
                        c.ajuste.corrections[0][5],
                        ecart[0],
                        ecart[1],
                        ecart[2],
                        ecart[3],
                        ecart[4],
                        ecart[5],
                        c.ajuste.retenues,
                        c.ajuste.faites,
                        c.ajuste.dispersion * 100.0,
                        duree
                    );
                    eprintln!("          décision : {decision}");
                    eprintln!("          banc : {:?}", b["corrections"]);
                    eprintln!("          visura : {:?}", c.ajuste.corrections);
                }
                Err(refus) => eprintln!("{:8} {mode} | refus : {}", cas.nom, refus.texte()),
            }
        }
    }
}
