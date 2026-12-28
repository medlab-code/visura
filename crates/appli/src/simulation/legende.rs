// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Textes des bandeaux de l'export : origine et licence de la photo, et mention de la retouche.

use services::panoramax::{Photo, mois_annee};

/// Ce que la fiche dit de l'origine de la photo ; un élément inconnu est omis, jamais inventé.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Origine {
    pub producteur: Option<String>,
    pub date: Option<String>,
    pub licence: Option<String>,
}

impl Origine {
    pub fn de(fiche: &Photo) -> Self {
        Self {
            producteur: fiche.producteur.clone(),
            date: fiche.date.clone(),
            licence: fiche.licence.clone(),
        }
    }
}

/// « Licence Ouverte 2.0 » pour `etalab-2.0`, « licence CC BY-SA 4.0 » pour `CC-BY-SA-4.0` ; les autres telles quelles.
fn mention_de_la_licence(licence: &str) -> String {
    match licence {
        "etalab-2.0" => "Licence Ouverte 2.0".to_owned(),
        "CC-BY-SA-4.0" => "licence CC BY-SA 4.0".to_owned(),
        autre => format!("licence {autre}"),
    }
}

/// Bandeau de l'image « avant ».
pub fn texte_avant(origine: &Origine) -> String {
    // Une date illisible est rendue telle quelle par `mois_annee` : elle est alors omise.
    let mois = origine
        .date
        .as_deref()
        .map(|date| (date, mois_annee(date)))
        .filter(|(date, mois)| date != mois)
        .map(|(_, mois)| mois);
    let licence = origine.licence.as_deref().map(mention_de_la_licence);
    let elements = [
        Some("Photo Panoramax".to_owned()),
        origine.producteur.clone(),
        mois,
        licence,
    ];
    elements
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" – ")
}

/// Bandeau de l'image « après ».
pub fn texte_apres(origine: &Origine) -> String {
    format!("Simulation, image retouchée – {}", texte_avant(origine))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete() -> Origine {
        Origine {
            producteur: Some("Département".to_owned()),
            date: Some("2025-06-03T10:00:00+02:00".to_owned()),
            licence: Some("etalab-2.0".to_owned()),
        }
    }

    #[test]
    fn le_bandeau_complet_donne_producteur_mois_et_licence() {
        let avant = "Photo Panoramax – Département – juin 2025 – Licence Ouverte 2.0";
        assert_eq!(texte_avant(&complete()), avant);
        assert_eq!(
            texte_apres(&complete()),
            format!("Simulation, image retouchée – {avant}")
        );
    }

    #[test]
    fn un_element_inconnu_est_omis() {
        let sans_producteur = Origine {
            producteur: None,
            licence: Some("CC-BY-SA-4.0".to_owned()),
            ..complete()
        };
        assert_eq!(
            texte_avant(&sans_producteur),
            "Photo Panoramax – juin 2025 – licence CC BY-SA 4.0"
        );
        let sans_licence = Origine {
            licence: None,
            date: Some("hier".to_owned()),
            ..complete()
        };
        assert_eq!(texte_avant(&sans_licence), "Photo Panoramax – Département");
        assert_eq!(texte_avant(&Origine::default()), "Photo Panoramax");
        assert_eq!(mention_de_la_licence("ODbL-1.0"), "licence ODbL-1.0");
    }
}
