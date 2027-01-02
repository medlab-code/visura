// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Association des fichiers `.visura` à ce programme sous Windows : double-clic et icône. Elle s'écrit dans le registre
//! de l'utilisateur, sans droits d'administrateur. Sous Linux, `tools/installer-bureau.sh` s'en charge.

use std::path::{Path, PathBuf};

use windows_registry::{CURRENT_USER, Key, Result};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

const CLASSES: &str = r"Software\Classes";
const EXTENSION: &str = ".visura";
const TYPE: &str = "Visura.Dossier";
const COMMANDE: &str = r"shell\open\command";
/// Numéro de l'icône des dossiers dans l'exécutable (`build.rs`) ; le signe moins le distingue d'un rang.
const ICONE: &str = "-2";

/// Vrai si un double-clic ouvre ce programme. Une association dont le programme a disparu (nouvelle version portable
/// dans un autre dossier) est refaite vers celui-ci.
pub fn retrouver() -> bool {
    let (Ok(classes), Ok(programme)) = (CURRENT_USER.open(CLASSES), std::env::current_exe()) else {
        return false;
    };
    match programme_associe(&classes) {
        Some(associe) if chemins_egaux(&associe, &programme) => true,
        Some(associe) if !associe.exists() => changer(true).is_ok(),
        _ => false,
    }
}

/// Compare deux chemins Windows sans sensibilité à la casse (et après canonisation si possible).
fn chemins_egaux(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca.to_string_lossy()
        .eq_ignore_ascii_case(&cb.to_string_lossy())
}

/// Associe les dossiers à ce programme, ou retire l'association.
pub fn changer(associer: bool) -> std::result::Result<(), String> {
    let programme = std::env::current_exe().map_err(|erreur| erreur.to_string())?;
    CURRENT_USER
        .create(CLASSES)
        .and_then(|classes| {
            if associer {
                ecrire(&classes, &programme)
            } else {
                retirer(&classes)
            }
        })
        .map_err(|erreur| erreur.message())?;
    // SAFETY: cet évènement n'utilise aucun des deux pointeurs, nuls comme le demande sa documentation.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    Ok(())
}

fn ecrire(classes: &Key, programme: &Path) -> Result<()> {
    let programme = programme.display();
    let type_de_fichier = classes.create(TYPE)?;
    type_de_fichier.set_string("", "Dossier de travail de Visura")?;
    type_de_fichier
        .create("DefaultIcon")?
        .set_string("", format!("\"{programme}\",{ICONE}"))?;
    type_de_fichier
        .create(COMMANDE)?
        .set_string("", format!("\"{programme}\" \"%1\""))?;
    classes.create(EXTENSION)?.set_string("", TYPE)
}

/// Retire ce que Visura a écrit ; une extension reprise par un autre programme est laissée.
fn retirer(classes: &Key) -> Result<()> {
    if est_a_visura(classes) {
        classes.remove_tree(EXTENSION)?;
    }
    if classes.open(TYPE).is_ok() {
        classes.remove_tree(TYPE)?;
    }
    Ok(())
}

fn est_a_visura(classes: &Key) -> bool {
    classes
        .open(EXTENSION)
        .and_then(|extension| extension.get_string(""))
        .is_ok_and(|valeur| valeur == TYPE)
}

/// Programme qu'ouvre un double-clic, si l'association est celle de Visura.
fn programme_associe(classes: &Key) -> Option<PathBuf> {
    let commande = classes
        .open(format!(r"{TYPE}\{COMMANDE}"))
        .and_then(|cle| cle.get_string(""))
        .ok()
        .filter(|_| est_a_visura(classes))?;
    let (programme, _) = commande.strip_prefix('"')?.split_once('"')?;
    Some(PathBuf::from(programme))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dans une clé à part : l'association du poste n'est pas touchée.
    #[test]
    fn l_association_s_ecrit_se_relit_et_se_retire() {
        let chemin = format!(r"Software\Visura-essai-{}", std::process::id());
        let classes = CURRENT_USER.create(&chemin).unwrap();
        assert_eq!(programme_associe(&classes), None);
        retirer(&classes).unwrap();

        let programme = Path::new(r"C:\Mes outils\é\visura.exe");
        ecrire(&classes, programme).unwrap();
        assert_eq!(programme_associe(&classes).as_deref(), Some(programme));
        let valeur = |cle: &str| {
            let cle = classes.open(format!(r"{TYPE}\{cle}")).unwrap();
            cle.get_string("").unwrap()
        };
        assert_eq!(
            valeur("DefaultIcon"),
            "\"C:\\Mes outils\\é\\visura.exe\",-2"
        );
        assert_eq!(valeur(COMMANDE), "\"C:\\Mes outils\\é\\visura.exe\" \"%1\"");

        retirer(&classes).unwrap();
        assert_eq!(classes.keys().unwrap().count(), 0);
        CURRENT_USER.remove_tree(&chemin).unwrap();
    }

    #[test]
    fn une_extension_reprise_par_un_autre_programme_lui_reste() {
        let chemin = format!(r"Software\Visura-essai-autre-{}", std::process::id());
        let classes = CURRENT_USER.create(&chemin).unwrap();
        ecrire(&classes, Path::new(r"C:\visura.exe")).unwrap();
        let extension = classes.create(EXTENSION).unwrap();
        extension.set_string("", "Autre.Type").unwrap();
        assert_eq!(programme_associe(&classes), None);
        retirer(&classes).unwrap();
        assert_eq!(extension.get_string("").unwrap(), "Autre.Type");
        CURRENT_USER.remove_tree(&chemin).unwrap();
    }
}
