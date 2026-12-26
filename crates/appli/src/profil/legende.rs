// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Résultats et lecture du graphique, en clair.

use coeur::profil::{
    CASSURE_MIN_LONG, CASSURE_MIN_PCT, Cote, Devers, EnLong, Fond, GenreOuvrage, NaturePente,
    Origine, OrigineBord, OrigineSeparateur, SourceTablier, Talus,
};
use interface::theme::nombre;

use super::preferences::Element;
use super::scene::{Sujet, nom_des_voisins, nom_du_travers, noms_des_voies, valeur_du_devers};

/// Ligne de résultat.
#[derive(Clone, Debug, PartialEq)]
pub struct Ligne {
    /// Ce dont elle parle, en gras.
    pub titre: &'static str,
    pub texte: String,
    /// Mise en évidence avec ce qui la dessine.
    pub cote: Option<Cote>,
    pub vigilance: bool,
}

impl Ligne {
    fn new(titre: &'static str, texte: String) -> Self {
        Self {
            titre,
            texte,
            cote: None,
            vigilance: false,
        }
    }
}

/// Avertissements, plateforme, puis chaque côté.
pub fn resultats(sujet: &Sujet) -> Vec<Ligne> {
    let mut lignes = Vec::new();
    if let Some(carrefour) = sujet.carrefour {
        let sens = if carrefour.distance < 0.0 {
            "derrière"
        } else {
            "devant"
        };
        lignes.push(Ligne {
            vigilance: true,
            ..Ligne::new(
                "Carrefour",
                format!(
                    "avec {} à {} m {sens} la photo : bords peu sûrs",
                    noms_des_voies(&carrefour.voies),
                    nombre(carrefour.distance.abs(), 0)
                ),
            )
        });
    }
    if sujet.abords_de_pont && sujet.photo().is_none_or(|photo| photo.tablier.is_none()) {
        lignes.push(Ligne {
            vigilance: true,
            ..Ligne::new(
                "Abords d'un pont",
                "le terrain de l'IGN peut être celui du fond franchi".to_owned(),
            )
        });
    }
    if let Some(photo) = sujet.photo().filter(|photo| photo.tablier.is_some()) {
        let lecture = if photo.surface.is_empty() {
            "plateforme posée à l'altitude du tablier, chutes de bord et dévers non mesurés"
        } else {
            "bords et dévers lus dans le nuage LiDAR HD, chutes de bord non mesurées"
        };
        lignes.push(Ligne {
            vigilance: true,
            ..Ligne::new("Sur le tablier", lecture.to_owned())
        });
        if let (Some(tablier), Some((_, fond))) = (photo.tablier, photo.fond_sous_le_tablier()) {
            let texte = format!("{} m, jusqu'au fond franchi", nombre(tablier - fond, 1));
            lignes.push(Ligne::new("Hauteur de chute du tablier", texte));
        }
    }
    if let Some(largeur) = sujet.profil.largeur {
        let precision = match largeur.incertitude {
            Some(incertitude) => format!(" ± {} m", nombre(incertitude, 1)),
            None => " m, un bord au moins est supposé ou réglé".to_owned(),
        };
        let texte = format!("{}{precision}", nombre(largeur.valeur, 1));
        lignes.push(Ligne::new("Largeur de la plateforme", texte));
    }
    let sur_un_tablier = sujet.photo().is_some_and(|photo| photo.tablier.is_some());
    let devers = match sujet.profil.devers {
        Some(devers) => devers_en_clair(devers),
        None if sur_un_tablier => "non mesuré, le terrain lu est celui du fond franchi".to_owned(),
        None => "non calculé, le RGE ALTI n'est pas assez précis".to_owned(),
    };
    lignes.push(Ligne::new("Dévers de la plateforme", devers));
    for cote in Cote::TOUS {
        let titre = match cote {
            Cote::Gauche => "Côté gauche",
            Cote::Droit => "Côté droit",
        };
        lignes.push(Ligne {
            cote: Some(cote),
            ..Ligne::new(titre, cote_en_clair(sujet, cote))
        });
    }
    lignes
}

fn devers_en_clair(devers: Devers) -> String {
    let sens = |pente: f64| match pente {
        p if p.abs() < 0.5 => "",
        p if p > 0.0 => " vers la droite",
        _ => " vers la gauche",
    };
    let valeur = |pente: f64| format!("{}{}", valeur_du_devers(pente), sens(pente));
    match devers {
        Devers::Unique(pente) => valeur(pente),
        Devers::Toit(pente) => format!("en toit, {} en moyenne", valeur_du_devers(pente)),
        Devers::ParMoitie { gauche, droite } => {
            format!("à gauche {}, à droite {}", valeur(gauche), valeur(droite))
        }
        Devers::Indetermine => {
            "non déterminé, les travers diffèrent trop d'un endroit à l'autre".to_owned()
        }
    }
}

fn cote_en_clair(sujet: &Sujet, cote: Cote) -> String {
    if sujet.photo().is_some_and(|photo| photo.tablier.is_some()) {
        return "chute de bord non mesurée : le terrain lu est celui du fond franchi".to_owned();
    }
    let resultat = sujet.profil.cotes.du(cote);
    let Some(chute) = resultat.chute else {
        return match resultat.arret {
            Some(arret) => format!(
                "pas de chute avant que le terrain remonte, à {} m du bord",
                nombre(arret, 1)
            ),
            None => format!(
                "pas de chute de 0,5 m ou plus jusqu'à {} m du milieu de la chaussée",
                nombre(sujet.preferences.zone, 0)
            ),
        };
    };
    let de = if chute.au_moins { "d'au moins" } else { "de" };
    let place = if chute.depart >= 0.05 {
        format!(
            " (de {} à {} m du bord)",
            nombre(chute.depart, 1),
            nombre(chute.distance, 1)
        )
    } else {
        format!(", à {} m du bord", nombre(chute.distance, 1))
    };
    let recalee = if chute.manuel {
        ", recalée à la main"
    } else {
        ""
    };
    let mut texte = format!(
        "chute {de} {} m{place}{}{recalee}",
        nombre(chute.hauteur, 1),
        ailleurs(chute.le_long)
    );
    if let Some(talus) = resultat.talus {
        texte.push_str(" ; ");
        texte.push_str(&talus_en_clair(&talus));
    }
    texte
}

fn talus_en_clair(talus: &Talus) -> String {
    let parties = talus.parties.map_or(vec![talus.pente], Vec::from);
    let parties: Vec<String> = parties
        .iter()
        .map(|pente| {
            let hauteur = nombre(pente.hauteur(), 1);
            let pourcentage = nombre(100.0 * pente.valeur(), 0);
            let nom = match pente.nature() {
                NaturePente::ParoiVerticale => {
                    return format!("paroi quasi verticale de {hauteur} m de haut");
                }
                NaturePente::Paroi => "paroi",
                NaturePente::Talus => "talus",
            };
            let longueur = nombre(pente.pied.distance - pente.haut.distance, 1);
            format!("{nom} à {pourcentage} %, {hauteur} m de haut sur {longueur} m")
        })
        .collect();
    let recale = if talus.manuel {
        ", recalé à la main"
    } else {
        ""
    };
    format!(
        "{}{}{recale}",
        parties.join(", puis "),
        ailleurs(talus.le_long)
    )
}

/// Travers d'où vient la valeur, s'il n'est pas celui de la photo.
fn ailleurs(le_long: f64) -> String {
    if le_long == 0.0 {
        String::new()
    } else {
        format!(" ({})", nom_du_travers(le_long))
    }
}

/// Comment lire le graphique : une phrase par élément dessiné ; `canopee` : la canopée coupe le haut
/// du cadre et y est nommée.
pub fn lecture(sujet: &Sujet, canopee: bool) -> Vec<String> {
    lecture_avec_long(sujet, canopee, true)
}

/// Lecture du graphique en travers seul (sans le profil en long, 1re page du PDF).
pub fn lecture_travers(sujet: &Sujet, canopee: bool) -> Vec<String> {
    lecture_avec_long(sujet, canopee, false)
}

/// Lecture du profil en long seul (2e page du PDF), si ce profil en contient un.
pub fn lecture_du_long(sujet: &Sujet) -> Option<String> {
    sujet
        .profil
        .en_long
        .as_ref()
        .map(|long| lecture_en_long(sujet, long))
}

fn lecture_avec_long(sujet: &Sujet, canopee: bool, avec_long: bool) -> Vec<String> {
    let (depuis, sous) = match sujet.origine {
        Origine::Camera => ("la caméra", "sous la caméra"),
        Origine::Axe => (
            "l'axe de la route (position de la photo non vérifiée)",
            "dans l'axe",
        ),
    };
    let sur_un_tablier = sujet.photo().is_some_and(|photo| photo.tablier.is_some());
    let mut lignes = vec![
        format!(
            "Coupe du terrain vue dans le sens de la photo, distances depuis {depuis} ; hauteur 0 : la plateforme {sous}."
        ),
        "Hauteurs et distances à la même échelle.".to_owned(),
    ];
    if let Some(voisins) = nom_des_voisins(sujet) {
        // Sur un tablier, ni chute de bord ni talus : aucun travers en gris plein
        let gris_plein = if sur_un_tablier {
            ""
        } else {
            " ; gris plein : celui où la chute ou le talus a été mesuré"
        };
        lignes.push(format!(
            "Trait brun : terrain sous la photo. Gris pointillé : {voisins}, devant et derrière{gris_plein}."
        ));
    }
    if sujet.montre(Element::Bords) {
        lignes.push(phrase_des_bords(sujet));
    }
    let du_nuage = sujet.nuage.is_some_and(|n| n.separateur.is_some());
    let calcule = sujet.photo().and_then(|c| c.separateur);
    if sujet.montre(Element::Separateur) && (du_nuage || calcule.is_some()) {
        let origine = if du_nuage {
            "trouvé dans le nuage LiDAR : bande non revêtue (herbe, gravillons, glissières) entre les deux chaussées".to_owned()
        } else {
            match calcule.map(|s| s.origine) {
                Some(OrigineSeparateur::Marches) => "placé entre deux marches du terrain".to_owned(),
                Some(OrigineSeparateur::Bosse) => "placé sur une bosse étroite du terrain".to_owned(),
                Some(OrigineSeparateur::LargeurType) | None => {
                    "placé d'après les largeurs types des deux chaussées, le relief ne le montre pas"
                        .to_owned()
                }
            }
        };
        lignes.push(format!(
            "Séparateur de chaussée {origine} ; la plateforme va jusqu'au bord de l'autre chaussée."
        ));
    }
    if let Some(nuage) = sujet.nuage {
        lignes.push(if sujet.montre(Element::Peinture) {
            format!(
                "Analyse fine (nuage LiDAR HD, {} points du sol) : carrés blancs, lignes blanches lues à \
                 l'intensité du retour laser.",
                nuage.points_sol
            )
        } else {
            format!("Analyse fine (nuage LiDAR HD, {} points du sol).", nuage.points_sol)
        });
    }
    if sujet.montre(Element::Herbe)
        && let Some(nuage) = sujet.nuage
        && !nuage.herbe.is_empty()
    {
        let mut texte = "Pointillé vert clair sur le terrain : herbe au sol (surface non revêtue très claire au laser \
             infrarouge ; gravillons et béton, moins clairs, n'y sont pas)"
            .to_owned();
        for cote in Cote::TOUS {
            let (nom, signe) = match cote {
                Cote::Gauche => ("gauche", -1.0),
                Cote::Droit => ("droit", 1.0),
            };
            let de = nuage
                .herbe
                .iter()
                .filter(|&&(a, b)| signe * (a + b) > 0.0)
                .map(|&(a, b)| a.abs().min(b.abs()))
                .reduce(f64::min);
            if let Some(de) = de {
                texte.push_str(&format!(" ; {nom} : dès {} m", nombre(de, 0)));
            }
        }
        texte.push('.');
        lignes.push(texte);
    }
    if sujet.montre(Element::Vegetation)
        && let Some(nuage) = sujet.nuage
        && !nuage.vegetation.is_empty()
    {
        let mut texte = "Ligne vert forêt : hauteur maximale de la végétation (herbe haute, arbustes, arbres, classés par \
             l'IGN) sur ±1 m le long de la route, coupée en haut du graphique"
            .to_owned();
        if let Some(photo) = sujet.photo() {
            for cote in Cote::TOUS {
                let nom = match cote {
                    Cote::Gauche => "gauche",
                    Cote::Droit => "droit",
                };
                let vues: Vec<(f64, f64)> = nuage
                    .vegetation
                    .iter()
                    .filter(|&&(x, _)| cote.signe() * x > 0.0)
                    .copied()
                    .collect();
                if vues.is_empty() {
                    continue;
                }
                let au_dessus_du_sol = |&(x, z): &(f64, f64)| z - photo.altitude(x).unwrap_or(z);
                let plus_haute = vues
                    .iter()
                    .copied()
                    .max_by(|a, b| au_dessus_du_sol(a).total_cmp(&au_dessus_du_sol(b)))
                    .expect("non vide");
                let premiere = vues
                    .iter()
                    .copied()
                    .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
                    .expect("non vide");
                texte.push_str(&format!(
                    " ; {nom} : dès {} m, jusqu'à {} m au-dessus du sol",
                    nombre(premiere.0.abs(), 0),
                    nombre(au_dessus_du_sol(&plus_haute), 0)
                ));
            }
        }
        if canopee {
            texte.push_str(" (« canopée +… m » : sa hauteur au-dessus de la plateforme)");
        }
        texte.push('.');
        lignes.push(texte);
    }
    if sur_un_tablier {
        if sujet.montre(Element::Chute) {
            lignes.push(
                "Chute : du tablier au point le plus bas du fond franchi dessous.".to_owned(),
            );
        }
    } else if sujet.montre(Element::Chute) || sujet.montre(Element::Talus) {
        lignes.push(
            "Chute et talus lus à partir du bord, jusqu'à ce que le terrain remonte de 1 m au-dessus de lui.".to_owned(),
        );
    }
    if sujet.montre(Element::Camera) {
        lignes.push(format!(
            "Point bleu : la caméra, {} m au-dessus de la plateforme.",
            nombre(sujet.hauteur_camera, 2)
        ));
    }
    if avec_long && let Some(long) = &sujet.profil.en_long {
        lignes.push(lecture_en_long(sujet, long));
    }
    if sujet.montre(Element::Eau) {
        let eau_bd = !sujet.profil.eau.cours.is_empty() || !sujet.profil.eau.traverses.is_empty();
        let eau_du_nuage = sujet.nuage.is_some_and(|n| !n.eau.is_empty());
        if eau_bd || eau_du_nuage {
            let mut ligne = if eau_bd {
                lecture_de_l_eau(sujet)
            } else {
                "Bleu :".to_owned()
            };
            if eau_du_nuage {
                ligne.push_str(if eau_bd {
                    " Surface de l'eau lue dans le nuage LiDAR (ligne bleue), au niveau du jour du relevé."
                } else {
                    " surface de l'eau lue dans le nuage LiDAR (ligne bleue), au niveau du jour du relevé."
                });
            }
            lignes.push(ligne);
        }
    }
    lignes.push(format!(
        "Terrain {} de l'IGN, hauteurs à ±{} m (deux écarts-types).",
        sujet.profil.source.nom(),
        nombre(sujet.profil.incertitude_hauteur, 1)
    ));
    lignes
}

/// Comment lire l'eau du graphique : où elle est, d'après la BD TOPO.
fn lecture_de_l_eau(sujet: &Sujet) -> String {
    let cote = |x: f64| if x < 0.0 { "à gauche" } else { "à droite" };
    let mut parties: Vec<String> = sujet
        .profil
        .eau
        .cours
        .iter()
        .map(|cours| {
            let nom = cours
                .nom
                .clone()
                .or_else(|| (!cours.nature.is_empty()).then(|| cours.nature.to_lowercase()))
                .unwrap_or_else(|| "cours d'eau".to_owned());
            format!("{} à {} m {}", nom, nombre(cours.x.abs(), 1), cote(cours.x))
        })
        .collect();
    parties.extend(sujet.profil.eau.traverses.iter().map(|traversee| {
        let nom = traversee
            .nom
            .clone()
            .or_else(|| (!traversee.nature.is_empty()).then(|| traversee.nature.to_lowercase()))
            .unwrap_or_else(|| "plan d'eau".to_owned());
        let (de, a) = (traversee.de.min(traversee.a), traversee.de.max(traversee.a));
        let portee = if de < 0.0 && a > 0.0 {
            format!(
                "de {} m à gauche à {} m à droite",
                nombre(de.abs(), 1),
                nombre(a.abs(), 1)
            )
        } else {
            let (d0, d1) = (de.abs(), a.abs());
            format!(
                "de {} à {} m {}",
                nombre(d0.min(d1), 1),
                nombre(d0.max(d1), 1),
                cote((de + a) / 2.0)
            )
        };
        format!("{nom} {portee} (bande bleue sur le terrain, au niveau de l'eau)")
    }));
    format!("Bleu : eau de la BD TOPO ({}).", parties.join(", "))
}

/// Comment lire le graphique du profil en long, sous celui du travers (sans les ouvrages : lot P5).
fn lecture_en_long(sujet: &Sujet, long: &EnLong) -> String {
    let mut texte = if sujet.montre(Element::Pentes) {
        format!(
            "Profil en long : pente moyenne de {} % ({}). Pente en violet : une seule valeur ajustée par moindres \
             carrés sur tout le profil (rien si elle est inférieure à 0,5 %), ou une par partie{}, si deux profils \
             nets se dessinent (écart de pente d'au moins {} points, parties d'au moins {} m, pas du bruit).",
            nombre(long.pente.abs(), 1),
            if long.pente >= 0.0 {
                "montée"
            } else {
                "descente"
            },
            if sujet.montre(Element::Cassure) {
                ", avec un petit trait à leur limite"
            } else {
                ""
            },
            nombre(CASSURE_MIN_PCT, 0),
            nombre(CASSURE_MIN_LONG, 0),
        )
    } else {
        "Profil en long.".to_owned()
    };
    let reach = sujet
        .coupes
        .iter()
        .map(|c| c.le_long.abs())
        .fold(0.0, f64::max);
    if reach > 0.0 {
        texte.push_str(&format!(
            " Bande grise : les {} travers du graphique du dessus (−{} à +{} m, la photo à 0).",
            sujet.coupes.len(),
            nombre(reach, 0),
            nombre(reach, 0)
        ));
    }
    let ouvrages = &long.ouvrages;
    if sujet.montre(Element::Ouvrages) {
        // Pont à tablier : d'où vient l'altitude posée, et ce que montre le remplissage dessous
        let tabliers: Vec<_> = ouvrages
            .iter()
            .filter(|o| o.genre == GenreOuvrage::Pont && !o.relief.is_empty())
            .collect();
        if !tabliers.is_empty() {
            let mut phrase = "pont : tablier en trait plein".to_owned();
            if sujet.montre(Element::Fond) {
                let mut fonds: Vec<&str> = tabliers
                    .iter()
                    .map(|o| match o.fond {
                        Some(Fond::Eau) => "surface de l'eau (LiDAR)",
                        _ => "terrain naturel (LiDAR)",
                    })
                    .collect();
                fonds.sort();
                fonds.dedup();
                phrase = format!(
                    "pont : tablier en trait plein, {} en remplissage plus clair",
                    fonds.join(" ou ")
                );
            }
            let mut sources: Vec<&str> = tabliers
                .iter()
                .filter_map(|o| match o.tablier.as_ref().map(|t| t.source) {
                    Some(SourceTablier::Nuage) => Some("nuage LiDAR HD"),
                    Some(SourceTablier::Rtk) => Some("altitude RTK de la photo"),
                    Some(SourceTablier::Droite) => Some("droite entre les culées"),
                    Some(SourceTablier::Pente) => Some("pente de l'approche prolongée"),
                    None => None,
                })
                .collect();
            sources.sort();
            sources.dedup();
            if !sources.is_empty() {
                phrase.push_str(&format!(" (tablier : {})", sources.join(", ")));
            }
            texte.push_str(&format!(" {phrase}."));
        }
        if ouvrages.iter().any(|o| o.genre == GenreOuvrage::Creux) {
            texte.push_str(
                " creux comblé : creux du terrain sous la route, sans doute un pont absent de la BD TOPO.",
            );
        }
        if ouvrages.iter().any(|o| o.genre == GenreOuvrage::Tunnel) {
            texte.push_str(" tunnel : route tracée de bout en bout (tirets).");
        }
    }
    let mut marques: Vec<&str> = Vec::new();
    if sujet.montre(Element::Carrefours) {
        marques.extend(["carrefours", "fins de route"]);
    }
    if sujet.montre(Element::Ouvrages) && ouvrages.iter().any(|o| o.de < 50.0 && o.a > -50.0) {
        marques.push("ponts");
    }
    if !marques.is_empty() {
        texte.push_str(&format!(" Repères pointillés : {}.", marques.join(", ")));
    }
    if sujet.montre(Element::Eau)
        && sujet
            .profil
            .eau
            .franchissements
            .iter()
            .any(|f| (-50.0..=50.0).contains(&f.le_long))
    {
        texte.push_str(
            " Triangle bleu : cours d'eau que la route franchit, nom écrit en bleu au-dessus.",
        );
    }
    texte
}

fn phrase_des_bords(sujet: &Sujet) -> String {
    let origines: Vec<OrigineBord> = sujet.photo().map_or(Vec::new(), |photo| {
        Cote::TOUS
            .iter()
            .filter_map(|&cote| photo.bords.du(cote).map(|b| b.origine))
            .collect()
    });
    let lu = if origines.contains(&OrigineBord::Tablier) {
        "à la bordure du tablier, ou à sa fin, dans le nuage LiDAR HD"
    } else {
        "à la rupture de pente"
    };
    let mut texte = format!("Bord en trait plein : lu {lu}. En tirets : supposé");
    if origines.contains(&OrigineBord::Voisins) {
        texte.push_str(", ici d'après les travers voisins");
    }
    if origines.contains(&OrigineBord::LargeurType) {
        texte.push_str(", ici d'après la largeur type de cette catégorie de route");
    }
    texte.push('.');
    texte
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::Cas;
    use coeur::profil::AnalyseFine;

    #[test]
    fn chaque_cote_a_son_resultat_meme_sans_chute() {
        let cas = Cas::en_remblai();
        let lignes = resultats(&cas.sujet());
        let du_cote = |cote| {
            lignes
                .iter()
                .find(|l| l.cote == Some(cote))
                .map(|l| l.texte.as_str())
                .expect("une ligne par côté")
        };
        assert!(du_cote(Cote::Droit).starts_with("chute de 2,"));
        assert!(du_cote(Cote::Droit).contains("talus à 50 %"));
        assert!(du_cote(Cote::Gauche).starts_with("pas de chute de 0,5 m"));
        assert!(
            lignes
                .iter()
                .any(|l| l.texte.contains("3 % vers la droite"))
        );
    }

    /// Sur un pont, « pas de chute » serait faux : elle n'est pas cherchée.
    #[test]
    fn sur_un_tablier_les_chutes_sont_dites_non_mesurees() {
        let cas = Cas::sur_le_tablier();
        let lignes = resultats(&cas.sujet());
        let cotes: Vec<&str> = lignes
            .iter()
            .filter(|l| l.cote.is_some())
            .map(|l| l.texte.as_str())
            .collect();
        assert_eq!(cotes.len(), 2);
        assert!(
            cotes
                .iter()
                .all(|t| t.starts_with("chute de bord non mesurée"))
        );
        let texte = |titre: &str| {
            let ligne = lignes.iter().find(|l| l.titre == titre);
            ligne.expect(titre).texte.as_str()
        };
        // Le LiDAR HD est assez précis : c'est le fond franchi qui empêche de lire le dévers
        assert!(!texte("Dévers de la plateforme").contains("RGE ALTI"));
        assert!(texte("Hauteur de chute du tablier").starts_with("10,"));
        let lecture = lecture(&cas.sujet(), false);
        assert!(!lecture.iter().any(|l| l.starts_with("Chute et talus")));
        assert!(!lecture.iter().any(|l| l.contains("gris plein")));
    }

    #[test]
    fn la_lecture_ne_parle_que_de_ce_qui_est_dessine() {
        let mut cas = Cas::en_remblai();
        let contient =
            |cas: &Cas, mot: &str| lecture(&cas.sujet(), false).iter().any(|l| l.contains(mot));
        assert!(contient(&cas, "Point bleu") && contient(&cas, "Bord en trait plein"));
        assert!(!contient(&cas, "Séparateur"));
        cas.preferences.montrer(Element::Camera, false);
        cas.preferences.montrer(Element::Bords, false);
        assert!(!contient(&cas, "Point bleu") && !contient(&cas, "Bord en trait plein"));
    }

    #[test]
    fn la_legende_dit_le_separateur_trouve_dans_le_nuage_seul() {
        let cas = Cas::en_remblai();
        let nuage = AnalyseFine {
            separateur: Some((1.0, 2.0)),
            ..AnalyseFine::default()
        };
        let sujet = crate::profil::scene::Sujet {
            nuage: Some(&nuage),
            ..cas.sujet()
        };
        assert!(
            sujet
                .photo()
                .is_some_and(|photo| photo.separateur.is_none())
        );
        let lignes = lecture(&sujet, false);
        assert!(
            lignes
                .iter()
                .any(|l| l.starts_with("Séparateur de chaussée trouvé dans le nuage LiDAR"))
        );
    }

    #[test]
    fn la_legende_dit_la_canopee_quand_le_graphique_la_nomme() {
        let cas = Cas::en_remblai();
        let nuage = AnalyseFine {
            points_sol: 100,
            reference: 100.0,
            lignes: Vec::new(),
            herbe: Vec::new(),
            separateur: None,
            // Végétation de part et d'autre, une canopée à 6 m au-dessus de la plateforme.
            vegetation: vec![(-5.0, 256.0), (5.0, 256.0)],
            eau: Vec::new(),
        };
        let sujet = crate::profil::scene::Sujet {
            nuage: Some(&nuage),
            ..cas.sujet()
        };
        let nommee = lecture(&sujet, true);
        assert!(nommee.iter().any(|l| l.contains("canopée +… m")));
        assert!(!lecture(&sujet, false).iter().any(|l| l.contains("canopée")));
    }
}
