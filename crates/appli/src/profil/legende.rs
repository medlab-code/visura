// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Résultats et lecture du graphique, en clair.

use coeur::profil::{Cote, Devers, NaturePente, Origine, OrigineBord, OrigineSeparateur, Talus};
use interface::theme::nombre;

use super::preferences::Element;
use super::scene::{Sujet, nom_des_voisins, nom_du_travers, valeur_du_devers};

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
                    carrefour.voies.join(", "),
                    nombre(carrefour.distance.abs(), 0)
                ),
            )
        });
    }
    if sujet.abords_de_pont {
        lignes.push(Ligne {
            vigilance: true,
            ..Ligne::new(
                "Abords d'un pont",
                "le terrain de l'IGN peut être celui du fond franchi".to_owned(),
            )
        });
    }
    if let Some(largeur) = sujet.profil.largeur {
        let precision = match largeur.incertitude {
            Some(incertitude) => format!(" ± {} m", nombre(incertitude, 1)),
            None => " m, un bord au moins est supposé ou réglé".to_owned(),
        };
        let texte = format!("{}{precision}", nombre(largeur.valeur, 1));
        lignes.push(Ligne::new("Largeur de la plateforme", texte));
    }
    let devers = sujet.profil.devers.map_or(
        "non calculé, le RGE ALTI n'est pas assez précis".to_owned(),
        devers_en_clair,
    );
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
    let mut texte = format!(
        "chute {de} {} m, à {} m du bord{}",
        nombre(chute.hauteur, 1),
        nombre(chute.distance, 1),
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

/// Comment lire le graphique : une phrase par élément dessiné.
pub fn lecture(sujet: &Sujet) -> Vec<String> {
    let (depuis, sous) = match sujet.origine {
        Origine::Camera => ("la caméra", "sous la caméra"),
        Origine::Axe => (
            "l'axe de la route (position de la photo non vérifiée)",
            "dans l'axe",
        ),
    };
    let mut lignes = vec![
        format!(
            "Coupe du terrain vue dans le sens de la photo, distances depuis {depuis} ; hauteur 0 : la plateforme {sous}."
        ),
        "Hauteurs et distances à la même échelle.".to_owned(),
    ];
    if let Some(voisins) = nom_des_voisins(sujet) {
        lignes.push(format!(
            "Trait brun : terrain sous la photo. Gris pointillé : {voisins}, devant et derrière ; gris plein : celui où \
             la chute ou le talus a été mesuré."
        ));
    }
    if sujet.montre(Element::Bords) {
        lignes.push(phrase_des_bords(sujet));
    }
    if sujet.montre(Element::Separateur)
        && let Some(separateur) = sujet.photo().and_then(|c| c.separateur)
    {
        let origine = match separateur.origine {
            OrigineSeparateur::Marches => "entre deux marches du terrain",
            OrigineSeparateur::Bosse => "sur une bosse étroite du terrain",
            OrigineSeparateur::LargeurType => {
                "d'après les largeurs types des deux chaussées, le relief ne le montre pas"
            }
        };
        lignes.push(format!(
            "Séparateur de chaussée placé {origine} ; la plateforme va jusqu'au bord de l'autre chaussée."
        ));
    }
    if sujet.montre(Element::Chute) || sujet.montre(Element::Talus) {
        lignes.push(
            "Chute et talus lus à partir du bord, jusqu'à ce que le terrain remonte de 1 m au-dessus de lui.".to_owned(),
        );
    }
    if sujet.montre(Element::Camera) && sujet.origine == Origine::Camera {
        lignes.push(format!(
            "Point bleu : la caméra, {} m au-dessus de la plateforme.",
            nombre(sujet.hauteur_camera, 2)
        ));
    }
    lignes.push(format!(
        "Terrain {} de l'IGN, hauteurs à ±{} m (deux écarts-types).",
        sujet.profil.source.nom(),
        nombre(sujet.profil.incertitude_hauteur, 1)
    ));
    lignes
}

fn phrase_des_bords(sujet: &Sujet) -> String {
    let origines: Vec<OrigineBord> = sujet.photo().map_or(Vec::new(), |photo| {
        Cote::TOUS
            .iter()
            .filter_map(|&cote| photo.bords.du(cote).map(|b| b.origine))
            .collect()
    });
    let mut texte =
        "Bord en trait plein : lu à la rupture de pente. En tirets : supposé".to_owned();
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

    #[test]
    fn la_lecture_ne_parle_que_de_ce_qui_est_dessine() {
        let mut cas = Cas::en_remblai();
        let contient = |cas: &Cas, mot: &str| lecture(&cas.sujet()).iter().any(|l| l.contains(mot));
        assert!(contient(&cas, "Point bleu") && contient(&cas, "Bord en trait plein"));
        assert!(!contient(&cas, "Séparateur"));
        cas.preferences.montrer(Element::Camera, false);
        cas.preferences.montrer(Element::Bords, false);
        assert!(!contient(&cas, "Point bleu") && !contient(&cas, "Bord en trait plein"));
    }
}
