// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cache disque des réponses des services web avec garde-fou d'espace libre (au moins 3 Go libres).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::Application;
use crate::fichier::ecrire_atomique_sans_synchroniser;

/// Espace libre minimal sur le disque du cache (règle absolue du projet : 3 Go).
pub const ESPACE_LIBRE_MINIMAL_OCTETS: u64 = 3 * 1024 * 1024 * 1024;

/// Durée de validité par défaut d'une entrée du cache (21 jours, alignée sur les tuiles IGN).
pub const AGE_MAXIMAL_CACHE: Duration = Duration::from_secs(21 * 24 * 3600);

/// Emplacement du cache disque de l'application, qu'il soit utilisable ou non.
pub fn emplacement_cache(application: Application, sous_dossier: &str) -> Option<PathBuf> {
    Some(
        dirs::cache_dir()?
            .join(application.dossier_cache)
            .join(sous_dossier),
    )
}

/// Dossier du cache disque de l'application (`donnees`, `tuiles`…), ou la raison pour laquelle il n'est pas
/// utilisable (introuvable, non créable, moins de 3 Go libres).
pub fn dossier_cache(application: Application, sous_dossier: &str) -> Result<PathBuf, String> {
    let dossier = emplacement_cache(application, sous_dossier)
        .ok_or("dossier de cache de l'utilisateur introuvable")?;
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

/// Assainit un segment de chemin de cache afin qu'il ne puisse pas sortir de son dossier parent.
pub(crate) fn assainir_segment(segment: &str) -> String {
    let nettoye: String = segment
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let nettoye = nettoye.replace("..", "_");
    if nettoye.is_empty() || nettoye == "." {
        "_".to_owned()
    } else {
        nettoye
    }
}

fn chemin_entree(racine: &Path, sous_dossier: &str, cle: &str) -> PathBuf {
    racine
        .join(assainir_segment(sous_dossier))
        .join(format!("{}.json", assainir_segment(cle)))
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

/// Écrit un fichier du cache (et ses dossiers) s'il reste ensuite au moins 3 Go libres.
///
/// Écrit dans un fichier temporaire puis renomme ; retourne `true` si l'écriture a réussi.
pub fn ecrire_fichier_si_place(chemin: &Path, contenu: &[u8]) -> bool {
    let Some(dossier) = chemin.parent().filter(|_| !contenu.is_empty()) else {
        return false;
    };
    if std::fs::create_dir_all(dossier).is_err() {
        return false;
    }
    let necessaire = ESPACE_LIBRE_MINIMAL_OCTETS + contenu.len() as u64;
    let suffisant = fs4::available_space(dossier).is_ok_and(|libre| libre >= necessaire);
    suffisant && ecrire_atomique_sans_synchroniser(chemin, contenu).is_ok()
}

/// Nom du fichier de verrou inter-processus pour la maintenance du cache.
const FICHIER_VERROU: &str = ".verrou";
/// Âge minimal d'un fichier temporaire `.tmp` avant de le considérer orphelin (10 minutes).
const AGE_TMP_ORPHELIN: Duration = Duration::from_secs(600);

/// Ouvre le fichier de verrou du dossier (sans jamais bloquer l'appelant si `bloquant` est faux).
fn ouvrir_verrou(dossier: &Path, bloquant: bool) -> Option<std::fs::File> {
    if !dossier.exists() {
        return None;
    }
    let fichier = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dossier.join(FICHIER_VERROU))
        .ok()?;
    if bloquant {
        fichier.lock().ok()?;
    } else {
        fichier.try_lock().ok()?;
    }
    Some(fichier)
}

fn est_temporaire(chemin: &Path) -> bool {
    chemin
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|nom| nom.starts_with('.') && nom.ends_with(".tmp"))
}

/// Supprime les temporaires orphelins (plus de 10 min) puis les fichiers les plus anciens de `dossier` jusqu'à ce qu'il
/// pèse au plus `maximum` octets.
pub fn limiter_taille(dossier: &Path, maximum: u64) {
    let Some(_verrou) = ouvrir_verrou(dossier, false) else {
        return;
    };
    let mut fichiers = Vec::new();
    lister_fichiers(dossier, &mut fichiers);
    let maintenant = SystemTime::now();
    let mut restants = Vec::with_capacity(fichiers.len());
    for (date, taille, chemin) in fichiers {
        let orphelin = est_temporaire(&chemin)
            && maintenant
                .duration_since(date)
                .is_ok_and(|age| age >= AGE_TMP_ORPHELIN);
        if orphelin {
            let _ = std::fs::remove_file(&chemin);
        } else {
            restants.push((date, taille, chemin));
        }
    }
    let mut total: u64 = restants.iter().map(|(_, taille, _)| taille).sum();
    restants.sort_by_key(|&(date, _, _)| date);
    for (_, taille, chemin) in restants {
        if total <= maximum {
            break;
        }
        if std::fs::remove_file(&chemin).is_ok() {
            total -= taille;
        }
    }
}

/// Date, taille et chemin des fichiers de `dossier` et de ses sous-dossiers ; ce qui est illisible est passé.
fn lister_fichiers(dossier: &Path, fichiers: &mut Vec<(SystemTime, u64, PathBuf)>) {
    let Ok(entrees) = std::fs::read_dir(dossier) else {
        return;
    };
    for entree in entrees.flatten() {
        // `DirEntry::metadata` ne suit pas les liens : on ne sort pas du cache.
        let Ok(infos) = entree.metadata() else {
            continue;
        };
        if infos.is_dir() {
            lister_fichiers(&entree.path(), fichiers);
        } else if entree.file_name() != FICHIER_VERROU
            && let Ok(date) = infos.modified()
        {
            fichiers.push((date, infos.len(), entree.path()));
        }
    }
}

/// Supprime le contenu de `dossier` (fichiers et sous-dossiers) sans supprimer `dossier` lui-même.
pub fn vider_dossier(dossier: &Path) -> Result<(), String> {
    if !dossier.exists() {
        return Ok(());
    }
    let _verrou = ouvrir_verrou(dossier, true);
    let entrees = std::fs::read_dir(dossier)
        .map_err(|err| format!("lecture de {} impossible : {err}", dossier.display()))?;
    for entree in entrees {
        let entree = entree
            .map_err(|err| format!("parcours de {} impossible : {err}", dossier.display()))?;
        if entree.file_name() == FICHIER_VERROU {
            continue;
        }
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
    fn la_limite_de_taille_retire_les_plus_anciens() {
        let racine =
            std::env::temp_dir().join(format!("visura-test-limite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        std::fs::create_dir_all(racine.join("sous")).unwrap();
        for (nom, age_s) in [("a", 30), ("sous/b", 20), ("c", 10)] {
            let fichier = std::fs::File::create(racine.join(nom)).unwrap();
            fichier.set_len(100).unwrap();
            fichier
                .set_modified(SystemTime::now() - Duration::from_secs(age_s))
                .unwrap();
        }
        limiter_taille(&racine, 300);
        assert!(racine.join("a").exists(), "sous la limite : rien à retirer");
        limiter_taille(&racine, 150);
        assert!(!racine.join("a").exists());
        assert!(!racine.join("sous/b").exists());
        assert!(racine.join("c").exists());

        // Temporaire ancien : purgé ; temporaire récent : conservé.
        let vieux = std::fs::File::create(racine.join(".1234.0.tmp")).unwrap();
        vieux
            .set_modified(SystemTime::now() - Duration::from_secs(900))
            .unwrap();
        std::fs::File::create(racine.join(".1234.1.tmp")).unwrap();
        limiter_taille(&racine, 10_000);
        assert!(!racine.join(".1234.0.tmp").exists());
        assert!(racine.join(".1234.1.tmp").exists());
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
        let restants: Vec<_> = std::fs::read_dir(&racine)
            .expect("lecture racine")
            .flatten()
            .filter(|e| e.file_name() != FICHIER_VERROU)
            .collect();
        assert!(restants.is_empty(), "restants={restants:?}");

        let _ = std::fs::remove_dir_all(&racine);
    }

    #[test]
    fn chemin_entree_est_confine_dans_la_racine() {
        let racine = Path::new("/tmp/cache-test");
        assert_eq!(
            chemin_entree(racine, "pr", "pr_47.32_5.04"),
            racine.join("pr").join("pr_47.32_5.04.json")
        );
        let echappe = chemin_entree(racine, "..", "../secret/cle");
        assert!(echappe.starts_with(racine));
        assert!(!echappe.to_string_lossy().contains(".."));
    }
}
