// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cache disque des réponses des services web avec garde-fou d'espace libre (au moins 3 Go libres).

use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::Application;

#[cfg(not(windows))]
static COMPTEUR_TMP: AtomicU64 = AtomicU64::new(0);

/// Espace libre minimal sur le disque du cache (règle absolue du projet : 3 Go).
pub const ESPACE_LIBRE_MINIMAL_OCTETS: u64 = 3 * 1024 * 1024 * 1024;

/// Durée de validité par défaut d'une entrée du cache (21 jours, alignée sur les tuiles IGN).
pub const AGE_MAXIMAL_CACHE: Duration = Duration::from_secs(21 * 24 * 3600);

/// Dossier du cache disque de l'application (`donnees`, `tuiles`…), ou la raison pour laquelle il n'est pas
/// utilisable (introuvable, non créable, moins de 3 Go libres).
pub fn dossier_cache(application: Application, sous_dossier: &str) -> Result<PathBuf, String> {
    let dossier = dirs::cache_dir()
        .ok_or("dossier de cache de l'utilisateur introuvable")?
        .join(application.dossier_cache)
        .join(sous_dossier);
    std::fs::create_dir_all(&dossier)
        .map_err(|erreur| format!("création de {} impossible : {erreur}", dossier.display()))?;
    let libre = fs4::available_space(&dossier)
        .map_err(|erreur| format!("espace libre de {} illisible : {erreur}", dossier.display()))?;
    if libre < ESPACE_LIBRE_MINIMAL_OCTETS {
        return Err(format!(
            "moins de 3 Go libres sur le disque de {}",
            dossier.display()
        ));
    }
    Ok(dossier)
}

fn chemin_entree(racine: &Path, sous_dossier: &str, cle: &str) -> PathBuf {
    racine.join(sous_dossier).join(format!("{cle}.json"))
}

/// Lit une entrée du cache si elle existe, n'est pas vide et date de moins de `age_max`.
pub fn lire_si_frais(
    racine: &Path,
    sous_dossier: &str,
    cle: &str,
    age_max: Duration,
) -> Option<String> {
    let octets = lire_fichier_si_frais(&chemin_entree(racine, sous_dossier, cle), age_max)?;
    String::from_utf8(octets).ok()
}

/// Lit un fichier du cache s'il existe, n'est pas vide et date de moins de `age_max`.
pub fn lire_fichier_si_frais(chemin: &Path, age_max: Duration) -> Option<Vec<u8>> {
    let age = std::fs::metadata(chemin)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|date| SystemTime::now().duration_since(date).ok())?;
    if age >= age_max {
        return None;
    }
    std::fs::read(chemin)
        .ok()
        .filter(|octets| !octets.is_empty())
}

/// Écrit une entrée dans le cache si l'espace libre reste d'au moins 3 Go ; retourne `true` si l'écriture a réussi.
pub fn ecrire_si_place(racine: &Path, sous_dossier: &str, cle: &str, contenu: &str) -> bool {
    ecrire_fichier_si_place(
        &chemin_entree(racine, sous_dossier, cle),
        contenu.as_bytes(),
    )
}

/// Écrit un fichier du cache (et ses dossiers) si l'espace libre reste d'au moins 3 Go.
///
/// Écrit dans un fichier temporaire puis renomme ; retourne `true` si l'écriture a réussi.
pub fn ecrire_fichier_si_place(chemin: &Path, contenu: &[u8]) -> bool {
    let Some(dossier) = chemin.parent().filter(|_| !contenu.is_empty()) else {
        return false;
    };
    if std::fs::create_dir_all(dossier).is_err() {
        return false;
    }
    let suffisant =
        fs4::available_space(dossier).is_ok_and(|libre| libre >= ESPACE_LIBRE_MINIMAL_OCTETS);
    if !suffisant {
        return false;
    }

    #[cfg(windows)]
    {
        std::fs::write(chemin, contenu).is_ok()
    }
    #[cfg(not(windows))]
    {
        let seq = COMPTEUR_TMP.fetch_add(1, Ordering::Relaxed);
        let temporaire = chemin.with_extension(format!("{}.{seq}.tmp", std::process::id()));
        let ecrit = std::fs::write(&temporaire, contenu)
            .and_then(|()| std::fs::rename(&temporaire, chemin));
        if ecrit.is_err() {
            let _ = std::fs::remove_file(&temporaire);
            return false;
        }
        true
    }
}

/// Supprime le contenu de `dossier` (fichiers et sous-dossiers) sans supprimer `dossier` lui-même.
pub fn vider_dossier(dossier: &Path) -> Result<(), String> {
    if !dossier.exists() {
        return Ok(());
    }
    let entrees = std::fs::read_dir(dossier)
        .map_err(|err| format!("lecture de {} impossible : {err}", dossier.display()))?;
    for entree in entrees {
        let entree = entree
            .map_err(|err| format!("parcours de {} impossible : {err}", dossier.display()))?;
        let chemin = entree.path();
        let res = if chemin.is_dir() {
            std::fs::remove_dir_all(&chemin)
        } else {
            std::fs::remove_file(&chemin)
        };
        if let Err(err) = res
            && err.kind() != std::io::ErrorKind::NotFound
        {
            return Err(format!(
                "suppression de {} impossible : {err}",
                chemin.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecriture_et_relecture_fraiche() {
        let racine = std::env::temp_dir().join(format!("visura-test-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);

        // Si le disque temporaire dispose d'au moins 3 Go libres, le cache écrit et relit.
        let ecrit = ecrire_si_place(&racine, "bdtopo", "cle_test", "{\"ok\":true}");
        if fs4::available_space(&racine).is_ok_and(|libre| libre >= ESPACE_LIBRE_MINIMAL_OCTETS) {
            assert!(ecrit);
            let relu = lire_si_frais(&racine, "bdtopo", "cle_test", Duration::from_secs(60));
            assert_eq!(relu.as_deref(), Some("{\"ok\":true}"));
            let expire = lire_si_frais(&racine, "bdtopo", "cle_test", Duration::ZERO);
            assert_eq!(expire, None);

            assert!(ecrire_si_place(&racine, "bdtopo", "cle_test", "{\"v\":2}"));
            let maj = lire_si_frais(&racine, "bdtopo", "cle_test", Duration::from_secs(60));
            assert_eq!(maj.as_deref(), Some("{\"v\":2}"));
        } else {
            assert!(!ecrit);
        }

        let _ = std::fs::remove_dir_all(&racine);
    }

    #[test]
    fn vider_dossier_supprime_contenu_et_conserve_racine() {
        let racine =
            std::env::temp_dir().join(format!("visura-test-vidage-{}", std::process::id()));
        let sous = racine.join("sous/imbrique");
        std::fs::create_dir_all(&sous).expect("création du dossier de test");
        std::fs::write(racine.join("a.txt"), "1").expect("écriture fichier racine");
        std::fs::write(sous.join("b.txt"), "2").expect("écriture fichier imbriqué");

        vider_dossier(&racine).expect("vidage réussi");
        assert!(racine.exists());
        assert_eq!(
            std::fs::read_dir(&racine).expect("lecture racine").count(),
            0
        );

        let _ = std::fs::remove_dir_all(&racine);
    }
}
