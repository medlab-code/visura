// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Écriture d'un fichier entier, sans jamais laisser de fichier tronqué.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Écrit un fichier de l'utilisateur : dans un fichier temporaire du même dossier, envoyé sur le disque puis renommé.
/// En cas d'échec ou de coupure de courant, l'ancien fichier reste entier. Le renommage remplace un fichier existant, sous
/// Linux comme sous Windows.
pub fn ecrire_atomique(chemin: &Path, octets: &[u8]) -> Result<(), String> {
    ecrire_puis_renommer(chemin, octets, File::sync_all)
}

/// Comme [`ecrire_atomique`], sans attendre le disque : pour le cache, qui se retélécharge.
pub fn ecrire_atomique_sans_synchroniser(chemin: &Path, octets: &[u8]) -> Result<(), String> {
    ecrire_puis_renommer(chemin, octets, |_| Ok(()))
}

fn ecrire_puis_renommer(
    chemin: &Path,
    octets: &[u8],
    avant_de_renommer: fn(&File) -> std::io::Result<()>,
) -> Result<(), String> {
    let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
    let temporaire = chemin.with_file_name(format!(".{}.{numero}.tmp", std::process::id()));
    ecrire_nouveau(&temporaire, octets)
        .and_then(|fichier| avant_de_renommer(&fichier))
        .and_then(|()| std::fs::rename(&temporaire, chemin))
        .map_err(|erreur| {
            // Le fichier temporaire n'existe peut-être pas : l'échec du retrait ne dit rien de plus.
            let _ = std::fs::remove_file(&temporaire);
            format!("écriture de {} impossible : {erreur}", chemin.display())
        })
}

/// Écrit un fichier qui n'existe pas encore : un reste d'une séance interrompue, ou un lien posé là pour détourner
/// l'écriture, est retiré et non suivi.
fn ecrire_nouveau(chemin: &Path, octets: &[u8]) -> std::io::Result<File> {
    let _ = std::fs::remove_file(chemin);
    let mut fichier = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(chemin)?;
    fichier.write_all(octets)?;
    Ok(fichier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remplace_un_fichier_sans_laisser_de_temporaire() {
        let dossier =
            std::env::temp_dir().join(format!("visura-test-fichier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        std::fs::create_dir_all(&dossier).unwrap();
        let chemin = dossier.join("a.json");
        ecrire_atomique(&chemin, b"ancien").unwrap();
        ecrire_atomique(&chemin, b"nouveau").unwrap();
        assert_eq!(std::fs::read(&chemin).unwrap(), b"nouveau");
        ecrire_atomique_sans_synchroniser(&chemin, b"du cache").unwrap();
        assert_eq!(std::fs::read(&chemin).unwrap(), b"du cache");

        // Un dossier occupe la place : échec, sans fichier temporaire oublié.
        let occupe = dossier.join("occupe");
        std::fs::create_dir_all(occupe.join("plein")).unwrap();
        assert!(ecrire_atomique(&occupe, b"x").is_err());
        assert_eq!(std::fs::read_dir(&dossier).unwrap().count(), 2);
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn un_lien_deja_en_place_n_est_pas_suivi() {
        let dossier = std::env::temp_dir().join(format!("visura-test-lien-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        std::fs::create_dir_all(&dossier).unwrap();
        let (cible, lien) = (dossier.join("cible"), dossier.join("lien"));
        std::fs::write(&cible, b"intact").unwrap();
        std::os::unix::fs::symlink(&cible, &lien).unwrap();
        ecrire_nouveau(&lien, b"nouveau").unwrap();
        assert_eq!(std::fs::read(&cible).unwrap(), b"intact");
        assert_eq!(std::fs::read(&lien).unwrap(), b"nouveau");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
