// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Trouver un panneau dans le catalogue : recherche par code ou par mot, panneaux proposés d'après ce qui est posé, et
//! noms courts.

use std::borrow::Cow;

use crate::simulation::modeles::{Famille, Format, Modele, Usage};
use crate::simulation::objets::{Dessin, Objet, ObjetPose};

/// Les cyclables, que les mots de l'usager ne nomment pas toujours comme l'IISR.
const VELOS: &[&str] = &[
    "C113",
    "C114",
    "C115",
    "C116",
    "B22a",
    "B40",
    "A21",
    "B9b",
    "C13d",
    "M9v1",
    "M9v2",
    "M12a",
    "M12b",
    "M12b droite",
    "M4d1",
];
const ANIMAUX: &[&str] = &["A15a1", "A15a2", "A15b", "A15c"];
const BALISES: &[&str] = &["J1", "J1 bis", "J3", "J5", "J6 droite", "J6 gauche"];
const CHEVRONS: &[&str] = &["J4 gauche", "J4 droite", "J4 mono gauche", "J4 mono droite"];
const LIMITATIONS: &[&str] = &[
    "B14 30", "B14 40", "B14 50", "B14 60", "B14 70", "B14 80", "B14 90", "B14 110",
];

/// Mots d'usage, sans accent, et les codes qu'ils désignent.
const SYNONYMES: &[(&str, &[&str])] = &[
    ("stop", &["AB4"]),
    ("cedez", &["AB3a"]),
    ("velo", VELOS),
    ("cycliste", VELOS),
    ("piste", VELOS),
    ("chevron", CHEVRONS),
    ("balise", BALISES),
    ("vitesse", LIMITATIONS),
    ("limitation", LIMITATIONS),
    ("chevreuil", &["A15b"]),
    ("sanglier", &["A15b"]),
    ("gibier", &["A15b"]),
    ("animaux", ANIMAUX),
    ("rondpoint", &["AB25"]),
];
/// Longueur d'un mot à partir de laquelle son début suffit à désigner un synonyme.
const DEBUT_DE_SYNONYME: usize = 3;

/// Panneaux utiles sur une route de rase campagne : choix de Visura.
const UTILES: [&str; 8] = [
    "B14 70",
    "B14 80",
    "AB4",
    "AB3a",
    "A1a",
    "J1",
    "J4 droite",
    "A15b",
];
const POUR_LA_BANDE: [&str; 2] = ["C113", "C114"];
const POUR_LE_VIRAGE: [&str; 5] = [
    "J1",
    "J4 gauche",
    "J4 droite",
    "J4 mono gauche",
    "J4 mono droite",
];

/// Les noms de la grille, plus courts que ceux de l'IISR, pour les panneaux les plus vus.
const NOMS_COURTS: [(&str, &str); 14] = [
    ("C113", "Bande cyclable conseillée"),
    ("C114", "Fin de bande cyclable"),
    ("B22a", "Bande cyclable obligatoire"),
    ("B40", "Fin de bande obligatoire"),
    ("AB4", "Arrêt au stop"),
    ("A15b", "Animaux sauvages"),
    ("J1", "Balise de virage"),
    ("J4 gauche", "Trois chevrons"),
    ("J4 droite", "Trois chevrons"),
    ("J4 mono gauche", "Un chevron"),
    ("J4 mono droite", "Un chevron"),
    ("AB25", "Sens giratoire"),
    ("AB6", "Route prioritaire"),
    ("AB7", "Fin de priorité"),
];

/// Le nom sous la vignette ; le nom entier se lit au survol.
pub fn nom_court(modele: Modele) -> Cow<'static, str> {
    let fiche = modele.fiche();
    if let Some(&(_, nom)) = NOMS_COURTS.iter().find(|(code, _)| *code == fiche.code) {
        return nom.into();
    }
    let vitesse = |prefixe: &str| fiche.code.strip_prefix(prefixe);
    if let Some(vitesse) = vitesse("B14 ") {
        format!("Limitation à {vitesse}").into()
    } else if let Some(vitesse) = vitesse("B33 ") {
        format!("Fin de limitation à {vitesse}").into()
    } else {
        fiche.nom.into()
    }
}

/// Minuscules sans accents ; tout ce qui n'est ni lettre ni chiffre devient une espace.
fn simplifier(texte: &str) -> String {
    let mut simple = String::with_capacity(texte.len());
    for c in texte.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' => simple.push('a'),
            'é' | 'è' | 'ê' | 'ë' => simple.push('e'),
            'î' | 'ï' => simple.push('i'),
            'ô' | 'ö' => simple.push('o'),
            'ù' | 'û' | 'ü' => simple.push('u'),
            'ç' => simple.push('c'),
            'œ' => simple.push_str("oe"),
            'æ' => simple.push_str("ae"),
            c if c.is_alphanumeric() => simple.push(c),
            _ => simple.push(' '),
        }
    }
    simple
}

/// Sans rien entre les lettres et les chiffres : « B14 70 » devient « b1470 ».
fn serrer(texte: &str) -> String {
    simplifier(texte).replace(' ', "")
}

/// Les mots d'un nom ; « d'âne » donne aussi « dane », pour qui omet l'apostrophe.
fn mots_du_nom(nom: &str) -> Vec<String> {
    let mut mots = Vec::new();
    for bloc in nom.split(|c: char| c.is_whitespace() || c == '-') {
        let parts = simplifier(bloc);
        let parts: Vec<&str> = parts.split_whitespace().collect();
        if parts.len() > 1 {
            mots.push(parts.concat());
        }
        mots.extend(parts.into_iter().map(str::to_owned));
    }
    mots
}

fn par_synonyme(mot: &str, code: &str) -> bool {
    SYNONYMES.iter().any(|(cle, codes)| {
        (*cle == mot || (mot.len() >= DEBUT_DE_SYNONYME && cle.starts_with(mot)))
            && codes.contains(&code)
    })
}

/// Rang de ce panneau pour ce texte : 0 son code, 1 le début de son code, 2 des mots ; `None` : il n'en est pas.
fn pertinence(texte: &str, code: &str, nom: &str) -> Option<u8> {
    let tape = serrer(texte);
    if tape.is_empty() {
        return None;
    }
    let serre = serrer(code);
    if serre == tape {
        return Some(0);
    }
    if serre.starts_with(&tape) {
        return Some(1);
    }
    let noms = mots_du_nom(nom);
    simplifier(texte)
        .split_whitespace()
        .all(|mot| {
            serre.contains(mot)
                || noms.iter().any(|m| m.starts_with(mot))
                || par_synonyme(mot, code)
        })
        .then_some(2)
}

/// Ceux des `elements` (code, nom, usage) qui répondent au texte : les plus proches d'abord, et à égalité les courants
/// en rase campagne avant ceux d'agglomération puis les rares.
pub fn classer<'a, T>(
    texte: &str,
    elements: impl IntoIterator<Item = (&'a str, &'a str, Usage, T)>,
) -> Vec<T> {
    let mut trouves: Vec<((u8, u8), T)> = elements
        .into_iter()
        .filter_map(|(code, nom, usage, element)| {
            let rang = pertinence(texte, code, nom)?;
            Some(((rang, usage as u8), element))
        })
        .collect();
    // Tri stable : à égalité, l'ordre donné
    trouves.sort_by_key(|&(rang, _)| rang);
    trouves.into_iter().map(|(_, element)| element).collect()
}

/// Un groupe de panneaux proposés, sous son titre.
#[derive(Debug, PartialEq)]
pub struct Proposition {
    pub titre: &'static str,
    pub modeles: Vec<Modele>,
}

fn famille_posee(objets: &[ObjetPose], famille: Famille) -> bool {
    objets.iter().any(|pose| match pose.objet {
        Objet::Panneau(panneau) => panneau
            .dessins
            .iter()
            .flatten()
            .any(|d| matches!(d, Dessin::Modele(m) if m.fiche().famille == famille)),
        _ => false,
    })
}

/// Ce qu'on propose d'après les objets du projet, visibles ou non ; `dessous` : à poser sous un autre panneau.
pub fn proposer(objets: &[ObjetPose], dessous: bool) -> Vec<Proposition> {
    if dessous {
        let modeles = Modele::tous()
            .filter(|m| m.fiche().format == Format::Panonceau && m.usage() == Usage::Courant)
            .collect();
        return vec![Proposition {
            titre: "Les panonceaux courants",
            modeles,
        }];
    }
    let bande = objets
        .iter()
        .any(|pose| matches!(pose.objet, Objet::Bande(_)));
    let groupes: [(bool, &str, &[&str]); 3] = [
        (bande, "Pour votre bande cyclable", &POUR_LA_BANDE),
        (
            famille_posee(objets, Famille::Virages),
            "Pour votre virage",
            &POUR_LE_VIRAGE,
        ),
        (true, "Les plus utiles en rase campagne", &UTILES),
    ];
    let mut deja = Vec::new();
    groupes
        .into_iter()
        .filter(|&(voulu, ..)| voulu)
        .map(|(_, titre, codes)| {
            let modeles: Vec<Modele> = codes
                .iter()
                .filter_map(|code| Modele::par_code(code))
                .filter(|m| !deja.contains(m))
                .collect();
            deja.extend_from_slice(&modeles);
            Proposition { titre, modeles }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::objets::{BandeCyclable, Panneau};

    fn chercher(texte: &str) -> Vec<&'static str> {
        let elements = Modele::tous().map(|m| {
            let fiche = m.fiche();
            (fiche.code, fiche.nom, m.usage(), fiche.code)
        });
        classer(texte, elements)
    }

    #[test]
    fn le_code_exact_puis_son_debut_puis_les_mots() {
        assert_eq!(chercher("b1470"), ["B14 70"]);
        assert_eq!(chercher(" B14  70 "), ["B14 70"]);
        let trouves = chercher("B1");
        assert_eq!(trouves[0], "B1");
        assert!(trouves[1].starts_with("B1"), "{trouves:?}");
        assert_eq!(chercher("a1a")[0], "A1a");
    }

    #[test]
    fn ni_accent_ni_casse_ni_apostrophe() {
        assert!(chercher("CEDEZ").contains(&"AB3a"));
        assert!(chercher("cédez").contains(&"AB3a"));
        for texte in ["dos d'ane", "dos-d’âne", "dos dane"] {
            assert_eq!(chercher(texte), ["A2a", "A2b"], "{texte}");
        }
    }

    #[test]
    fn chaque_mot_doit_se_trouver_courants_d_abord() {
        assert_eq!(chercher("virage droite")[0], "A1a");
        assert!(!chercher("virage droite").contains(&"A1b"));
        assert_eq!(chercher("limitation 70")[..2], ["B14 70", "B33 70"]);
        let pietons = chercher("pietons");
        let rang = |code| pietons.iter().position(|&c| c == code).expect("trouvé");
        // « Accès interdit aux piétons » est d'agglomération
        assert!(rang("M4p") < rang("B9a"), "{pietons:?}");
    }

    #[test]
    fn les_mots_d_usage_trouvent_leur_panneau() {
        for (texte, code) in [
            ("stop", "AB4"),
            ("vélo", "C113"),
            ("piste", "C115"),
            ("cycliste", "B22a"),
            ("chevron", "J4 droite"),
            ("balise", "J6 gauche"),
            ("vitesse", "B14 80"),
            ("chevreuil", "A15b"),
            ("animaux", "A15b"),
        ] {
            let trouves = chercher(texte);
            assert!(trouves.contains(&code), "{texte} : {trouves:?}");
        }
        assert_eq!(chercher("rondpoint"), ["AB25"]);
        for (mot, codes) in SYNONYMES {
            for code in *codes {
                assert!(Modele::par_code(code).is_some(), "{mot} : {code}");
            }
        }
    }

    #[test]
    fn rien_quand_rien_ne_va() {
        assert!(chercher("").is_empty());
        assert!(chercher(" - ").is_empty());
        assert!(chercher("zzz").is_empty());
        assert!(chercher("stop zzz").is_empty());
    }

    #[test]
    fn les_codes_nommes_ici_sont_au_catalogue() {
        let courts = NOMS_COURTS.iter().map(|(code, _)| *code);
        for code in courts
            .chain(UTILES)
            .chain(POUR_LA_BANDE)
            .chain(POUR_LE_VIRAGE)
        {
            assert!(Modele::par_code(code).is_some(), "{code}");
        }
        let court = |code| nom_court(Modele::par_code(code).expect("modèle"));
        assert_eq!(court("B14 70"), "Limitation à 70");
        assert_eq!(court("A1a"), "Virage à droite");
    }

    fn pose(objet: Objet) -> ObjetPose {
        ObjetPose {
            objet,
            visible: false,
            gardees: Default::default(),
        }
    }

    fn codes(propositions: &[Proposition]) -> Vec<(&str, Vec<&str>)> {
        propositions
            .iter()
            .map(|p| (p.titre, p.modeles.iter().map(|m| m.fiche().code).collect()))
            .collect()
    }

    #[test]
    fn les_proposes_suivent_ce_qui_est_pose_sans_se_repeter() {
        let rien = proposer(&[], false);
        assert_eq!(
            codes(&rien),
            [("Les plus utiles en rase campagne", UTILES.to_vec())]
        );
        let virage = Panneau {
            dessins: [Modele::par_code("A1a").map(Dessin::Modele), None, None],
            ..Panneau::default()
        };
        let objets = [
            pose(Objet::Bande(BandeCyclable::default())),
            pose(Objet::Panneau(virage)),
        ];
        let proposes = proposer(&objets, false);
        assert_eq!(
            codes(&proposes),
            [
                ("Pour votre bande cyclable", POUR_LA_BANDE.to_vec()),
                ("Pour votre virage", POUR_LE_VIRAGE.to_vec()),
                (
                    "Les plus utiles en rase campagne",
                    vec!["B14 70", "B14 80", "AB4", "AB3a", "A1a", "A15b"]
                ),
            ]
        );
        let dessous = proposer(&objets, true);
        assert_eq!(dessous.len(), 1);
        assert!(!dessous[0].modeles.is_empty());
        assert!(
            dessous[0]
                .modeles
                .iter()
                .all(|m| m.fiche().format == Format::Panonceau)
        );
    }
}
