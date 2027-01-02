// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fin commune des exports, sur un fil de fond : fenêtre « Enregistrer sous », extension du nom et écriture du fichier.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use eframe::egui::{Id, Label, RichText, Ui};
use interface::theme::COULEUR_DANGER;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::FileDialog;
use services::fichier::ecrire_atomique;

/// Fenêtre de choix de fichier destinée à s'exécuter sur un fil de fond.
/// Sous Linux et macOS, elle est rattachée à `fenetre` (portail XDG / Wayland). Sous Windows, `IFileDialog::Show`
/// appelé depuis un autre fil que celui propriétaire du `HWND` expose à des blocages COM inter-threads : on
/// n'attache donc pas de parent.
pub fn dialogue_fichier(fenetre: &(impl HasWindowHandle + HasDisplayHandle)) -> FileDialog {
    #[cfg(not(target_os = "windows"))]
    {
        FileDialog::new().set_parent(fenetre)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = fenetre;
        FileDialog::new()
    }
}

/// Dossier proposé : Téléchargements, à défaut le dossier personnel.
pub fn dossier_propose() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

/// Demande où enregistrer, puis écrit ce que rend `encoder`. Chemin du fichier écrit ; `None` si c'est annulé.
pub fn enregistrer_sous(
    dialogue: FileDialog,
    extension: &str,
    encoder: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Option<PathBuf>, String> {
    // `rfd` ne distingue pas l'annulation d'un portail absent ou en échec : les deux rendent `None`.
    let Some(chemin) = dialogue.save_file() else {
        return Ok(None);
    };
    let chemin = avec_extension(chemin, extension)?;
    ecrire_atomique(&chemin, &encoder()?)?;
    Ok(Some(chemin))
}

/// Chemin choisi, avec `extension` ajoutée s'il ne finit pas par elle : « PR 12.5 » n'a pas d'extension. Erreur si ce nom
/// complété existe déjà : la fenêtre n'a demandé de confirmer le remplacement que pour le nom saisi.
pub fn avec_extension(choisi: PathBuf, extension: &str) -> Result<PathBuf, String> {
    let presente = choisi
        .extension()
        .is_some_and(|saisie| saisie.eq_ignore_ascii_case(extension));
    if presente {
        return Ok(choisi);
    }
    let mut complet = choisi.into_os_string();
    complet.push(format!(".{extension}"));
    let complet = PathBuf::from(complet);
    if complet.exists() {
        return Err(format!("{} existe déjà", nom_du_fichier(&complet)));
    }
    Ok(complet)
}

pub fn nom_du_fichier(chemin: &Path) -> String {
    chemin.file_name().map_or_else(
        || chemin.display().to_string(),
        |nom| nom.to_string_lossy().into_owned(),
    )
}

/// Dossier parent non vide de `chemin` (`Path::new("x.pdf").parent()` vaut `Some("")`, écarté ici).
pub fn dossier_parent(chemin: &Path) -> Option<PathBuf> {
    chemin
        .parent()
        .filter(|dossier| !dossier.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// Commande qui ouvre `dossier` dans l'explorateur de fichiers du système. Pas de `--` devant le chemin : `xdg-open` le
/// refuse.
fn commande_d_ouverture(dossier: &Path) -> Command {
    #[cfg(target_os = "windows")]
    let mut commande = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut commande = Command::new("open");
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let mut commande = Command::new("xdg-open");
    commande.arg(dossier);
    commande
}

/// Ouvre `dossier` dans l'explorateur de fichiers du système sans bloquer l'interface.
pub fn ouvrir_dossier(dossier: &Path) -> Result<(), String> {
    if !dossier.is_dir() {
        return Err(format!("Dossier introuvable : {}", dossier.display()));
    }
    commande_d_ouverture(dossier)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut enfant| {
            // Récolte le processus enfant (évite les processus zombies sous Linux).
            std::thread::spawn(move || {
                let _ = enfant.wait();
            });
        })
        .map_err(|erreur| format!("Impossible d'ouvrir {} : {erreur}", dossier.display()))
}

/// Lien discret « Ouvrir le dossier » affiché sous un message d'export réussi.
pub fn lien_ouvrir_dossier(ui: &mut Ui, dossier: &Path) {
    let cle = Id::unique(("ouvrir_dossier_erreur", dossier));
    if ui
        .link(RichText::new("Ouvrir le dossier").small())
        .on_hover_text(dossier.display().to_string())
        .clicked()
    {
        match ouvrir_dossier(dossier) {
            Ok(()) => ui.data_mut(|d| d.remove::<String>(cle)),
            Err(erreur) => ui.data_mut(|d| {
                d.insert_temp(cle, erreur);
            }),
        }
    }
    if let Some(erreur) = ui.data(|d| d.get_temp::<String>(cle)) {
        ui.add(Label::new(RichText::new(erreur).small().color(COULEUR_DANGER)).wrap());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn un_nom_sans_l_extension_attendue_la_recoit() {
        for (choisi, attendu) in [
            ("/a/b/vue", "/a/b/vue.visura"),
            ("/a/b/vue.VISURA", "/a/b/vue.VISURA"),
            ("/a/b/D974 PR 12.5", "/a/b/D974 PR 12.5.visura"),
            ("/a/b/releve 24.12.2026", "/a/b/releve 24.12.2026.visura"),
        ] {
            assert_eq!(avec_extension(choisi.into(), "visura"), Ok(attendu.into()));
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

    #[test]
    fn dossier_parent_ecarte_un_chemin_sans_dossier_et_ouvrir_refuse_un_absent() {
        assert_eq!(dossier_parent(Path::new("vue.tif")), None);
        assert_eq!(
            dossier_parent(Path::new("/a/b/vue.tif")),
            Some(PathBuf::from("/a/b"))
        );
        let absent = std::env::temp_dir().join("visura-dossier-introuvable-test");
        assert!(ouvrir_dossier(&absent).is_err());
    }

    #[test]
    fn le_dossier_a_ouvrir_est_le_seul_argument() {
        let dossier = Path::new("/a/b");
        let commande = commande_d_ouverture(dossier);
        assert!(commande.get_args().eq([dossier.as_os_str()]));
    }
}
