// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Où et sous quel nom vont les images enregistrées sans rien demander (captures de la photo, vue du dessus en GeoTIFF) :
//! `[route]_PR_[numéro]_[distance]_[commune]`, dans le dossier Images de l'utilisateur.

use std::path::{Path, PathBuf};

use services::lieu::Lieu;

use crate::horloge::DateHeure;

/// Sous-dossier du dossier Images de l'utilisateur.
const SOUS_DOSSIER: &str = "Visura";
/// Caractères refusés par Windows dans un nom de fichier.
const INTERDITS: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// Dossier `Visura` du dossier Images de l'utilisateur, à défaut de son dossier personnel ; créé au besoin.
pub fn dossier() -> Result<PathBuf, String> {
    let dossier = dirs::picture_dir()
        .or_else(dirs::home_dir)
        .ok_or("dossier Images de l'utilisateur introuvable")?
        .join(SOUS_DOSSIER);
    std::fs::create_dir_all(&dossier)
        .map_err(|e| format!("dossier {} : {e}", dossier.display()))?;
    Ok(dossier)
}

/// « D16_PR_27_0185_Pouilly-en-Auxois » : éléments connus parmi la route, le PR et la commune ; `None` si aucun ne l'est.
pub fn nom_du_lieu(lieu: &Lieu) -> Option<String> {
    let pr = lieu
        .pr
        .map(|(numero, distance)| nom_du_pr(numero, distance));
    let elements: Vec<String> = [lieu.voie.clone(), pr, lieu.commune.clone()]
        .into_iter()
        .flatten()
        .filter(|element| !element.is_empty())
        .collect();
    (!elements.is_empty()).then(|| elements.join("_").replace(INTERDITS, "_"))
}

/// « PR_4_0185 », et « PR_4_moins_0185 » avant le PR : sans signe, les deux endroits auraient le même nom.
fn nom_du_pr(numero: u32, distance_m: f64) -> String {
    let metres = distance_m.round() as i64;
    let avant = if metres < 0 { "moins_" } else { "" };
    format!("PR_{numero}_{avant}{:04}", metres.abs())
}

/// Nom d'une image dont le lieu n'est pas connu : `visura-AAAA-MM-JJ-HHMMSS-<identifiant entier de la photo>` (date et
/// heure de France).
pub fn nom_sans_lieu(date: DateHeure, id: &str) -> String {
    let [an, mois, jour, heure, minute, seconde] = date;
    format!("visura-{an:04}-{mois:02}-{jour:02}-{heure:02}{minute:02}{seconde:02}-{id}")
}

/// `nom.extension`, ou le premier libre de `nom_2.extension`, `nom_3.extension`… : aucune image n'en remplace une autre.
pub fn nom_libre(dossier: &Path, nom: &str, extension: &str) -> String {
    let mut fichier = format!("{nom}.{extension}");
    let mut rang = 2;
    while dossier.join(&fichier).exists() {
        fichier = format!("{nom}_{rang}.{extension}");
        rang += 1;
    }
    fichier
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lieu(voie: Option<&str>, pr: Option<(u32, f64)>, commune: Option<&str>) -> Lieu {
        Lieu {
            voie: voie.map(str::to_owned),
            pr,
            rue: Some("7 Route de Créancey".to_owned()),
            lieudit: Some("Solle".to_owned()),
            commune: commune.map(str::to_owned),
            ..Lieu::default()
        }
    }

    #[test]
    fn le_nom_donne_la_route_le_pr_et_la_commune() {
        let pouilly = Some("Pouilly-en-Auxois");
        for (lieu, attendu) in [
            (
                lieu(Some("D114D"), Some((0, 241.2)), Some("Commarin")),
                "D114D_PR_0_0241_Commarin",
            ),
            (
                lieu(Some("D16"), Some((27, 185.0)), pouilly),
                "D16_PR_27_0185_Pouilly-en-Auxois",
            ),
            (
                lieu(Some("D16"), Some((4, -185.0)), pouilly),
                "D16_PR_4_moins_0185_Pouilly-en-Auxois",
            ),
            (lieu(Some("D16"), None, pouilly), "D16_Pouilly-en-Auxois"),
            (lieu(None, None, pouilly), "Pouilly-en-Auxois"),
            (
                lieu(Some("A6/A31"), None, pouilly),
                "A6_A31_Pouilly-en-Auxois",
            ),
        ] {
            assert_eq!(nom_du_lieu(&lieu).as_deref(), Some(attendu));
        }
        assert_eq!(nom_du_lieu(&lieu(None, None, None)), None);
    }

    #[test]
    fn sans_lieu_le_nom_porte_la_date_et_l_identifiant_entier() {
        let id = "0a1b2c3d-1111-2222-3333-444455556666";
        assert_eq!(
            nom_sans_lieu([2026, 12, 18, 13, 5, 9], id),
            format!("visura-2026-12-18-130509-{id}")
        );
    }

    #[test]
    fn un_nom_deja_pris_recoit_un_numero() {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-nom-libre-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        std::fs::create_dir_all(&dossier).unwrap();
        for attendu in ["D1.png", "D1_2.png", "D1_3.png"] {
            let nom = nom_libre(&dossier, "D1", "png");
            assert_eq!(nom, attendu);
            std::fs::write(dossier.join(nom), b"").unwrap();
        }
        assert_eq!(nom_libre(&dossier, "D1", "tif"), "D1.tif");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
