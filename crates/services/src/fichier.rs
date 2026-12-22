// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Écriture d'un fichier entier, sans jamais laisser de fichier tronqué.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Écrit dans un fichier temporaire du même dossier puis le renomme : en cas d'échec, l'ancien fichier reste entier.
/// Le renommage remplace un fichier existant, sous Linux comme sous Windows.
pub fn ecrire_atomique(chemin: &Path, octets: &[u8]) -> Result<(), String> {
    let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
    let temporaire = chemin.with_file_name(format!(".{}.{numero}.tmp", std::process::id()));
    std::fs::write(&temporaire, octets)
        .and_then(|()| std::fs::rename(&temporaire, chemin))
        .map_err(|erreur| {
            // Le fichier temporaire n'existe peut-être pas : l'échec du retrait ne dit rien de plus.
            let _ = std::fs::remove_file(&temporaire);
            format!("écriture de {} impossible : {erreur}", chemin.display())
        })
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

        // Un dossier occupe la place : échec, sans fichier temporaire oublié.
        let occupe = dossier.join("occupe");
        std::fs::create_dir_all(occupe.join("plein")).unwrap();
        assert!(ecrire_atomique(&occupe, b"x").is_err());
        assert_eq!(std::fs::read_dir(&dossier).unwrap().count(), 2);
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
