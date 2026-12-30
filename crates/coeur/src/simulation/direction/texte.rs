// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Règles de composition d'un texte (`texte.py`) : capitales, traits d'union, petits mots et exposants.

/// Unités gardées en minuscules après un nombre.
const UNITES: [&str; 7] = ["m", "km", "t", "h", "min", "mn", "s"];

/// Articles et prépositions d'un toponyme.
const PETITS_MOTS: [&str; 15] = [
    "DE", "DU", "DES", "LE", "LA", "LES", "LÈS", "LEZ", "EN", "ET", "À", "AU", "AUX", "SUR", "SOUS",
];

/// Apostrophes et espaces normalisés ; capitales, sauf les unités après un chiffre. Pas pour l'italique L4.
pub fn normaliser(texte: &str, italique: bool) -> String {
    let texte = texte
        .replace('\'', "’")
        .replace(['\u{a0}', '\u{202f}'], " ");
    if italique {
        return texte;
    }
    let mut sortie = String::new();
    let mut apres_chiffre = false;
    for morceau in texte.split_inclusive(char::is_whitespace) {
        let mot = morceau.trim_end_matches(char::is_whitespace);
        let blanc = &morceau[mot.len()..];
        if !mot.is_empty() {
            let bas = mot.to_lowercase();
            if apres_chiffre && UNITES.contains(&bas.as_str()) {
                sortie.push_str(&bas);
                apres_chiffre = false;
            } else {
                sortie.push_str(&mot.to_uppercase());
                apres_chiffre = mot.chars().any(|c| c.is_ascii_digit() || "²³¹".contains(c));
            }
        }
        sortie.push_str(blanc);
    }
    sortie
}

/// Remplace par un blanc les traits d'union que l'IISR interdit (« ARNAY-LE-DUC » ; 5e partie, art. 81-1 § A.a) : ceux
/// qui touchent un petit mot ou une abréviation. Ceux entre deux noms restent.
pub fn retirer_traits_union(texte: &str) -> String {
    let avant = remplacer_traits(texte, |gauche, droite| {
        let lie = gauche
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace() && c != '-');
        lie && suit_un_petit_mot(droite)
    });
    remplacer_traits(&avant, |gauche, droite| {
        droite.chars().next().is_some_and(|c| !c.is_whitespace()) && finit_par_un_petit_mot(gauche)
    })
}

/// Remplace les traits d'union désignés par `refuse(ce qui précède, ce qui suit)`.
fn remplacer_traits(texte: &str, refuse: impl Fn(&str, &str) -> bool) -> String {
    texte
        .char_indices()
        .map(|(i, c)| {
            if c == '-' && refuse(&texte[..i], &texte[i + 1..]) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn est_de_mot(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn suit_un_petit_mot(droite: &str) -> bool {
    let mot_entier = PETITS_MOTS.into_iter().chain(["S/", "/S"]).any(|mot| {
        droite.strip_prefix(mot).is_some_and(|reste| {
            reste
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || c == '-')
        })
    });
    let saint = ["S^TE", "S^T"].iter().any(|abreviation| {
        droite
            .strip_prefix(abreviation)
            .is_some_and(|reste| !reste.chars().next().is_some_and(est_de_mot))
    });
    mot_entier || saint || ["D’", "L’", "_"].iter().any(|p| droite.starts_with(p))
}

fn finit_par_un_petit_mot(gauche: &str) -> bool {
    let mot_entier = PETITS_MOTS.into_iter().chain(["S/", "/S"]).any(|mot| {
        gauche
            .strip_suffix(mot)
            .is_some_and(|reste| reste.chars().next_back().is_none_or(char::is_whitespace))
    });
    let saint = ["S^T", "S^TE"].iter().any(|abreviation| {
        gauche
            .strip_suffix(abreviation)
            .is_some_and(|reste| !reste.chars().next_back().is_some_and(est_de_mot))
    });
    mot_entier || saint || gauche.ends_with('_')
}

/// Découpe aux exposants (« S^T ÉLOI ») : les rangs impairs sont les exposants, sans leur « ^ ».
pub fn decouper_exposants(texte: &str) -> Vec<&str> {
    let mut passages = Vec::new();
    let mut reste = texte;
    while let Some((avant, apres)) = reste.split_once('^') {
        let fin = apres
            .find(|c: char| c.is_whitespace() || c == '^')
            .unwrap_or(apres.len());
        passages.extend([avant, &apres[..fin]]);
        reste = &apres[fin..];
    }
    passages.push(reste);
    passages
}

/// Découpe autour des abréviations « S/ » (sur) et « /S » (sous), qui ont leur propre glyphe en L2.
pub fn decouper_sur_sous(texte: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let (mut debut, mut i) = (0, 0);
    while i < texte.len() {
        let abreviation = texte
            .get(i..i + 2)
            .filter(|a| a.eq_ignore_ascii_case("S/") || a.eq_ignore_ascii_case("/S"));
        if let Some(abreviation) = abreviation {
            segments.extend([&texte[debut..i], abreviation]);
            i += 2;
            debut = i;
        } else {
            i += 1;
        }
    }
    segments.push(&texte[debut..]);
    segments.retain(|s| !s.is_empty());
    segments
}

/// Morceau d'une ligne : texte, petit mot à réduire ou non, blanc réduit avant lui ou non.
pub struct Morceau<'a> {
    pub texte: &'a str,
    pub petit: bool,
    pub blanc_reduit: bool,
}

/// Petits mots marqués à la main (« _LES_ »), à réduire où qu'ils soient : (début, fin, mot).
fn petits_mots_marques(texte: &str) -> Vec<(usize, usize, &str)> {
    let mut trouves = Vec::new();
    let mut i = 0;
    while let Some(ouverture) = texte[i..].find('_').map(|p| i + p) {
        let Some(longueur) = texte[ouverture + 1..].find('_') else {
            break;
        };
        if longueur == 0 {
            i = ouverture + 1;
            continue;
        }
        let fermeture = ouverture + 1 + longueur;
        trouves.push((
            ouverture,
            fermeture + 1,
            texte[ouverture + 1..fermeture].trim(),
        ));
        i = fermeture + 1;
    }
    trouves
}

/// Articles et prépositions à l'intérieur d'un toponyme (« ÉLOI LES MINES »), jamais en tête (« LE PUY »).
fn petits_mots_interieurs(texte: &str) -> Vec<(usize, usize, &str)> {
    let mut trouves = Vec::new();
    let mut fin = 0;
    for (i, c) in texte.char_indices() {
        let apres_blanc = texte[..i]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        if i < fin || !apres_blanc {
            continue;
        }
        let ici = &texte[i..];
        let mot = PETITS_MOTS
            .into_iter()
            .find(|mot| {
                ici.strip_prefix(mot).is_some_and(|reste| {
                    reste.starts_with(char::is_whitespace) && !reste.trim_start().is_empty()
                })
            })
            .map(str::len);
        // « D’ » et « L’ » sont collés au nom.
        let elide = ((c == 'D' || c == 'L')
            && ici[1..]
                .strip_prefix('’')
                .is_some_and(|r| r.chars().next().is_some_and(|c| !c.is_whitespace())))
        .then_some(1 + '’'.len_utf8());
        if let Some(longueur) = mot.or(elide) {
            fin = i + longueur;
            trouves.push((i, fin, &texte[i..fin]));
        }
    }
    trouves
}

/// Découpe un texte en morceaux ; `automatique` : repérer les petits mots sans marque (L1 et L2).
pub fn separer_petits_mots(texte: &str, automatique: bool) -> Vec<Morceau<'_>> {
    let morceau = |texte, petit, blanc_reduit| Morceau {
        texte,
        petit,
        blanc_reduit,
    };
    let mut trouves = petits_mots_marques(texte);
    if automatique {
        trouves.extend(petits_mots_interieurs(texte));
    }
    if trouves.is_empty() {
        return vec![morceau(texte, false, false)];
    }
    trouves.sort_unstable();
    let mut morceaux = Vec::new();
    let mut debut = 0;
    for (deb, fin, mot) in trouves {
        let avant = texte.get(debut..deb).unwrap_or("");
        let plein = if debut > 0 {
            avant.trim()
        } else {
            avant.trim_end()
        };
        if !plein.is_empty() {
            let blanc = debut > 0 && avant.starts_with(char::is_whitespace);
            morceaux.push(morceau(plein, false, blanc));
        }
        morceaux.push(morceau(mot, true, avant.ends_with(char::is_whitespace)));
        debut = fin;
    }
    let reste = &texte[debut..];
    if !reste.trim().is_empty() {
        let blanc = reste.starts_with(char::is_whitespace);
        morceaux.push(morceau(reste.trim_start(), false, blanc));
    }
    morceaux
}
