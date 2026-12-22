// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Noms de la BD TOPO remis en français courant : ponts, routes et cours d'eau, avec leur article.

/// Mots laissés en minuscules dans un nom remis en forme, sauf au début : « Pont de France ».
const PETITS_MOTS: [&str; 12] = [
    "de", "du", "des", "la", "le", "les", "et", "en", "sur", "sous", "aux", "à",
];
/// Abréviations des voies de la BD TOPO (« R DE PARIS »), en clair avec leur article.
const RUES: [(&str, &str); 15] = [
    ("R", "la rue"),
    ("AV", "l'avenue"),
    ("BD", "le boulevard"),
    ("CHE", "le chemin"),
    ("CHEM", "le chemin"),
    ("RTE", "la route"),
    ("PL", "la place"),
    ("IMP", "l'impasse"),
    ("ALL", "l'allée"),
    ("QU", "le quai"),
    ("QUAI", "le quai"),
    ("CRS", "le cours"),
    ("PROM", "la promenade"),
    ("FG", "le faubourg"),
    ("VC", "la voie communale"),
];
/// Noms communs des cours d'eau que la BD TOPO donne sans article (« Canal de Bourgogne »).
const EAUX_MASCULINES: [&str; 12] = [
    "canal",
    "ruisseau",
    "bief",
    "fossé",
    "fleuve",
    "torrent",
    "ru",
    "rû",
    "bras",
    "déversoir",
    "aqueduc",
    "étang",
];
const EAUX_FEMININES: [&str; 6] = [
    "rivière",
    "rigole",
    "noue",
    "dérivation",
    "ravine",
    "source",
];

/// Nom de pont tiré du nom de la voie qui passe dessus (« PONT DE FRANCE » donne « Pont de France ») ; `None` si c'est
/// celui d'une rue.
pub fn pont_nomme_par_la_rue(rue: &str) -> Option<String> {
    let mots = mots_en_minuscules(rue);
    let ouvrage = ["pont", "viaduc", "passerelle"].contains(&mots.first()?.as_str());
    ouvrage.then(|| mettre_en_forme(&mots, true))
}

/// Numéro d'une route sans doublon (« D905/D905 » donne « D905 ») ; `None` si `nom` n'est pas un numéro.
pub fn numero_de_route(nom: &str) -> Option<String> {
    est_un_numero(nom).then(|| sans_doublon(nom))
}

/// « Pont Joly (D954) », « Pont de l'A38 », sinon « Pont ».
pub fn nom_complet(nom: Option<String>, route: Option<String>) -> String {
    match (nom, route) {
        (Some(nom), Some(route)) => format!("{nom} ({route})"),
        (Some(nom), None) => nom,
        (None, Some(route)) => format!("Pont {}", avec_de(&numero_avec_article(&route))),
        (None, None) => "Pont".to_owned(),
    }
}

/// Route franchie, avec son article : « l'A6 », « la D905 », « la rue de Paris » ; `None` si `nom` n'en donne pas.
pub fn route(nom: &str) -> Option<String> {
    let nom = sans_doublon(nom);
    if est_un_numero(&nom) {
        return Some(numero_avec_article(&nom));
    }
    let en_capitales = !nom.chars().any(char::is_lowercase);
    let mots = mots_en_minuscules(&nom);
    let premier = nom.split_whitespace().next()?;
    let (_, genre) = RUES
        .iter()
        .find(|(abrege, _)| en_capitales && mots.len() > 1 && *abrege == premier)?;
    Some(format!("{genre} {}", mettre_en_forme(&mots[1..], false)))
}

/// Voie franchie dont le nom est inconnu, d'après sa nature dans la BD TOPO.
pub fn voie_sans_nom(nature: &str) -> &'static str {
    match nature {
        "Chemin" | "Route empierrée" => "un chemin",
        "Sentier" => "un sentier",
        "Piste cyclable" => "une piste cyclable",
        _ => "une route",
    }
}

/// Voie ferrée franchie, d'après sa nature dans la BD TOPO.
pub fn voie_ferree(nature: Option<&str>) -> &'static str {
    match nature {
        Some("LGV") => "la ligne à grande vitesse",
        Some("Tramway") => "le tramway",
        Some("Sans objet") => "une ancienne voie ferrée",
        _ => "la voie ferrée",
    }
}

/// Cours d'eau franchi, avec son article : « l'Armançon », « le canal de Bourgogne » ; sans nom commun connu, le nom tel
/// quel (« Ouche »). Un second nom, après « / », passe entre parenthèses.
pub fn cours_d_eau(nom: &str) -> String {
    if let Some((nom, autre)) = nom.split_once('/') {
        return format!(
            "{} ({})",
            cours_d_eau(nom.trim()),
            cours_d_eau(autre.trim())
        );
    }
    for article in ["l'", "la ", "le ", "les "] {
        let debut = nom.get(..article.len());
        if debut.is_some_and(|debut| debut.eq_ignore_ascii_case(article)) {
            return format!("{article}{}", &nom[article.len()..]);
        }
    }
    let (premier, reste) = nom.split_once(' ').unwrap_or((nom, ""));
    let commun = premier.to_lowercase();
    let article = if EAUX_MASCULINES.contains(&commun.as_str()) {
        "le "
    } else if EAUX_FEMININES.contains(&commun.as_str()) {
        "la "
    } else {
        return nom.to_owned();
    };
    let article = if commence_par_une_voyelle(&commun) {
        "l'"
    } else {
        article
    };
    format!("{article}{commun} {reste}").trim_end().to_owned()
}

/// « Au-dessus du canal, de l'Armançon et de la Brenne » : noms avec article, sans doublon ; `None` sans nom.
pub fn au_dessus_de(noms: Vec<String>) -> Option<String> {
    let mut uniques: Vec<String> = Vec::new();
    for nom in noms {
        let nom = avec_de(&nom);
        if !uniques.contains(&nom) {
            uniques.push(nom);
        }
    }
    let dernier = uniques.pop()?;
    Some(if uniques.is_empty() {
        format!("Au-dessus {dernier}")
    } else {
        format!("Au-dessus {} et {dernier}", uniques.join(", "))
    })
}

/// « de » devant un nom avec article : « de l'Armançon », « du chemin », « d'une route » ; « d'Ouche » sans article.
fn avec_de(nom: &str) -> String {
    for (article, de) in [
        ("le ", "du "),
        ("les ", "des "),
        ("un ", "d'un "),
        ("une ", "d'une "),
    ] {
        if let Some(reste) = nom.strip_prefix(article) {
            return format!("{de}{reste}");
        }
    }
    if commence_par_une_voyelle(&nom.to_lowercase()) {
        format!("d'{nom}")
    } else {
        format!("de {nom}")
    }
}

/// « l'A6 », « la D905 ».
fn numero_avec_article(numero: &str) -> String {
    let article = if numero.starts_with(['A', 'E', 'I', 'O', 'U', 'Y']) {
        "l'"
    } else {
        "la "
    };
    format!("{article}{numero}")
}

/// Des capitales puis un chiffre : « D905 », « VC12 ».
fn est_un_numero(nom: &str) -> bool {
    let chiffres = nom.trim_start_matches(|c: char| c.is_ascii_uppercase());
    chiffres.len() < nom.len() && chiffres.starts_with(|c: char| c.is_ascii_digit())
}

fn sans_doublon(nom: &str) -> String {
    let mut parties: Vec<&str> = Vec::new();
    for partie in nom.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        if !parties.contains(&partie) {
            parties.push(partie);
        }
    }
    parties.join("/")
}

fn commence_par_une_voyelle(minuscules: &str) -> bool {
    minuscules.starts_with(['a', 'e', 'i', 'o', 'u', 'y', 'é', 'è', 'ê', 'h'])
}

fn mots_en_minuscules(nom: &str) -> Vec<String> {
    nom.split_whitespace().map(str::to_lowercase).collect()
}

/// Capitales remises aux mots en minuscules, sauf aux petits mots ; `au_debut` : le premier en prend une quand même.
fn mettre_en_forme(mots: &[String], au_debut: bool) -> String {
    let mots: Vec<String> = mots
        .iter()
        .enumerate()
        .map(|(rang, mot)| capitaliser(mot, au_debut && rang == 0))
        .collect();
    mots.join(" ")
}

fn capitaliser(mot: &str, au_debut: bool) -> String {
    if let Some((article, reste)) = mot.split_once('\'') {
        let article = if au_debut {
            majuscule(article)
        } else {
            article.to_owned()
        };
        return format!("{article}'{}", capitaliser(reste, false));
    }
    if !au_debut && PETITS_MOTS.contains(&mot) {
        return mot.to_owned();
    }
    let parties: Vec<String> = mot.split('-').map(majuscule).collect();
    parties.join("-")
}

fn majuscule(mot: &str) -> String {
    let mut lettres = mot.chars();
    lettres.next().map_or_else(String::new, |premiere| {
        premiere.to_uppercase().chain(lettres).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valeurs rendues par `web_ponts.py` pour les mêmes entrées.
    #[test]
    fn les_routes_prennent_leur_article() {
        for (nom, attendu) in [
            ("D905/D905", "la D905"),
            ("D905/D980", "la D905/D980"),
            ("A6", "l'A6"),
            ("R DE PARIS", "la rue de Paris"),
            ("AV DU GENERAL-DE GAULLE", "l'avenue du General-De Gaulle"),
            ("CHE DE L'ETANG D'OR", "le chemin de l'Etang d'Or"),
        ] {
            assert_eq!(route(nom).unwrap(), attendu);
        }
        assert_eq!(route("LE BOURG"), None);
        assert_eq!(route(""), None);
        assert_eq!(voie_sans_nom("Route empierrée"), "un chemin");
        assert_eq!(voie_sans_nom("Route à 1 chaussée"), "une route");
    }

    #[test]
    fn les_cours_d_eau_prennent_leur_article() {
        for (nom, attendu) in [
            ("l'Armançon", "l'Armançon"),
            ("L'Ouche", "l'Ouche"),
            ("Canal de Bourgogne", "le canal de Bourgogne"),
            ("Étang de Marcenay", "l'étang de Marcenay"),
            ("Rivière la Tille", "la rivière la Tille"),
            ("Bief", "le bief"),
            ("Ouche", "Ouche"),
            (
                "Ruisseau du Larrey/la Malaise",
                "le ruisseau du Larrey (la Malaise)",
            ),
        ] {
            assert_eq!(cours_d_eau(nom), attendu);
        }
    }

    #[test]
    fn les_ponts_sont_nommes_avec_leur_route() {
        assert_eq!(
            pont_nomme_par_la_rue("PONT DE FRANCE").unwrap(),
            "Pont de France"
        );
        assert_eq!(pont_nomme_par_la_rue("R DU PONT"), None);
        assert_eq!(pont_nomme_par_la_rue(""), None);
        assert_eq!(numero_de_route("D905/D905").unwrap(), "D905");
        assert_eq!(numero_de_route("R DE PARIS"), None);
        let texte = |nom: Option<&str>, route: Option<&str>| {
            nom_complet(nom.map(str::to_owned), route.map(str::to_owned))
        };
        assert_eq!(texte(Some("Pont Joly"), Some("D954")), "Pont Joly (D954)");
        assert_eq!(texte(None, Some("A38")), "Pont de l'A38");
        assert_eq!(texte(None, Some("D111")), "Pont de la D111");
        assert_eq!(texte(None, None), "Pont");
    }

    #[test]
    fn l_enumeration_met_les_prepositions() {
        let au_dessus =
            |noms: &[&str]| au_dessus_de(noms.iter().map(|n| (*n).to_owned()).collect());
        assert_eq!(au_dessus(&["Ouche"]).unwrap(), "Au-dessus d'Ouche");
        assert_eq!(
            au_dessus(&[
                "le canal",
                "l'Armançon",
                "les Tilles",
                "une route",
                "l'Armançon"
            ])
            .unwrap(),
            "Au-dessus du canal, de l'Armançon, des Tilles et d'une route"
        );
        assert_eq!(au_dessus(&[]), None);
    }
}
