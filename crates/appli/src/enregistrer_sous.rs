// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fin commune des exports, sur un fil de fond : fenêtre « Enregistrer sous », extension du nom et écriture du fichier.

use std::path::{Path, PathBuf};

use rfd::FileDialog;
use services::fichier::ecrire_atomique;

/// Dossier proposé : Téléchargements, à défaut le dossier personnel.
pub fn dossier_propose() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

/// Demande où enregistrer, puis écrit ce que rend `encoder`. Nom du fichier écrit ; `None` si c'est annulé.
pub fn enregistrer_sous(
    dialogue: FileDialog,
    extension: &str,
    encoder: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Option<String>, String> {
    // `rfd` ne distingue pas l'annulation d'un portail absent ou en échec : les deux rendent `None`.
    let Some(chemin) = dialogue.save_file() else {
        return Ok(None);
    };
    let chemin = avec_extension(chemin, extension)?;
    ecrire_atomique(&chemin, &encoder()?)?;
    Ok(Some(nom_du_fichier(&chemin)))
}

/// Chemin choisi, avec `extension` ajoutée si le nom n'en a pas. Erreur si ce nom complété existe déjà : la fenêtre n'a
/// demandé de confirmer le remplacement que pour le nom saisi.
fn avec_extension(choisi: PathBuf, extension: &str) -> Result<PathBuf, String> {
    if choisi.extension().is_some() {
        return Ok(choisi);
    }
    let complet = choisi.with_extension(extension);
    if complet.exists() {
        return Err(format!("{} existe déjà", nom_du_fichier(&complet)));
    }
    Ok(complet)
}

fn nom_du_fichier(chemin: &Path) -> String {
    chemin.file_name().map_or_else(
        || chemin.display().to_string(),
        |nom| nom.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn un_nom_sans_extension_la_recoit_les_autres_restent() {
        for (choisi, attendu) in [
            ("/a/b/vue", "/a/b/vue.tif"),
            ("/a/b/vue.tiff", "/a/b/vue.tiff"),
            ("/a/b/vue.TIF", "/a/b/vue.TIF"),
            ("/a/b/v2.0", "/a/b/v2.0"),
        ] {
            assert_eq!(avec_extension(choisi.into(), "tif"), Ok(attendu.into()));
        }
    }

    #[test]
    fn un_fichier_existant_n_est_pas_remplace_sans_confirmation() {
        let dossier = std::env::temp_dir().join(format!(
            "visura-test-enregistrer-sous-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dossier);
        fs::create_dir_all(&dossier).unwrap();
        let existant = dossier.join("vue.tif");
        fs::write(&existant, b"ancien").unwrap();
        // Nom saisi sans extension : la fenêtre n'a rien demandé pour « vue.tif »
        let erreur = avec_extension(dossier.join("vue"), "tif").unwrap_err();
        assert_eq!(erreur, "vue.tif existe déjà");
        // Nom complet : le remplacement a été confirmé dans la fenêtre
        assert_eq!(avec_extension(existant.clone(), "tif"), Ok(existant));
        fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn le_nom_du_fichier_est_celui_de_son_dernier_element() {
        assert_eq!(nom_du_fichier(Path::new("/a/b/vue.tif")), "vue.tif");
    }
}
