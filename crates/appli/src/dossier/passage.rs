// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Un double-clic sur un dossier de travail alors que Visura est déjà ouvert : le nouveau programme passe le chemin à
//! celui qui tourne, puis s'arrête. Deux Visura écriraient les mêmes fichiers de séance, l'un effaçant l'autre.
//!
//! Le Visura ouvert tient un verrou, que le système libère à sa fin même après une panne, et surveille un fichier où le
//! chemin est déposé.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{Context, ViewportCommand, ViewportId};
use services::fichier::ecrire_atomique;

const VERROU: &str = "visura.verrou";
const DEMANDE: &str = "dossier-a-ouvrir.txt";
const INTERVALLE: Duration = Duration::from_millis(300);
/// Au-delà, le Visura ouvert ne répond pas : le nouveau ouvre le dossier lui-même.
const ATTENTE: Duration = Duration::from_secs(3);

/// Dossiers passés par d'autres lancements, tant que ce Visura tient le verrou.
pub struct Reception {
    _verrou: File,
    chemins: Receiver<PathBuf>,
}

impl Reception {
    /// `None` si un autre Visura reçoit déjà les dossiers. `donnees` : dossier de données de l'application.
    pub fn commencer(donnees: &Path, contexte: &Context) -> Option<Self> {
        fs::create_dir_all(donnees).ok()?;
        let verrou = ouvrir_le_verrou(donnees)?;
        verrou.try_lock().ok()?;
        // Reste d'un lancement que personne n'a servi.
        let _ = fs::remove_file(donnees.join(DEMANDE));
        let (envoi, chemins) = mpsc::channel();
        let (donnees, contexte) = (donnees.to_owned(), contexte.clone());
        thread::spawn(move || {
            loop {
                thread::sleep(INTERVALLE);
                let Some(chemin) = prendre_la_demande(&donnees) else {
                    continue;
                };
                if envoi.send(chemin).is_err() {
                    return;
                }
                for commande in [ViewportCommand::Minimized(false), ViewportCommand::Focus] {
                    contexte.send_viewport_cmd_to(ViewportId::ROOT, commande);
                }
                contexte.request_repaint();
            }
        });
        Some(Self {
            _verrou: verrou,
            chemins,
        })
    }

    /// Prochain dossier à ouvrir.
    pub fn prendre(&self) -> Option<PathBuf> {
        self.chemins.try_recv().ok()
    }
}

/// Passe `dossier` au Visura déjà ouvert ; vrai s'il l'a pris.
pub fn passer_au_visura_ouvert(donnees: &Path, dossier: &Path) -> bool {
    let ouvert = ouvrir_le_verrou(donnees)
        .is_some_and(|verrou| matches!(verrou.try_lock(), Err(TryLockError::WouldBlock)));
    let demande = donnees.join(DEMANDE);
    // Le Visura ouvert n'a pas forcément le même dossier courant. Un chemin qui n'est pas de l'Unicode ne s'écrit pas.
    let absolu = std::path::absolute(dossier).ok();
    let Some(texte) = absolu.as_deref().and_then(Path::to_str) else {
        return false;
    };
    if !ouvert || ecrire_atomique(&demande, texte.as_bytes()).is_err() {
        return false;
    }
    let debut = Instant::now();
    while debut.elapsed() < ATTENTE {
        if !demande.exists() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    // Retirée ici, elle n'a pas été prise.
    fs::remove_file(&demande).is_err()
}

fn ouvrir_le_verrou(donnees: &Path) -> Option<File> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(donnees.join(VERROU))
        .ok()
}

/// Chemin déposé, retiré pour n'être servi qu'une fois.
fn prendre_la_demande(donnees: &Path) -> Option<PathBuf> {
    let demande = donnees.join(DEMANDE);
    let texte = fs::read_to_string(&demande).ok()?;
    fs::remove_file(&demande).ok()?;
    Some(PathBuf::from(texte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn donnees(nom: &str) -> PathBuf {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-passage-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        fs::create_dir_all(&dossier).unwrap();
        dossier
    }

    #[test]
    fn sans_visura_ouvert_le_dossier_n_est_pas_passe() {
        let donnees = donnees("seul");
        assert!(!passer_au_visura_ouvert(&donnees, Path::new("/a/é.visura")));
        assert!(!donnees.join(DEMANDE).exists());
        fs::remove_dir_all(&donnees).unwrap();
    }

    #[test]
    fn le_visura_ouvert_recoit_le_dossier_une_seule_fois() {
        let donnees = donnees("ouvert");
        // Reste d'un ancien lancement : jamais servi
        fs::write(donnees.join(DEMANDE), "/ancien.visura").unwrap();
        let contexte = Context::default();
        let reception = Reception::commencer(&donnees, &contexte).unwrap();
        assert!(Reception::commencer(&donnees, &contexte).is_none());

        let dossier = std::env::temp_dir().join("ponts é.visura");
        assert!(passer_au_visura_ouvert(&donnees, &dossier));
        assert_eq!(
            reception.chemins.recv_timeout(ATTENTE),
            Ok(dossier),
            "le chemin arrive entier"
        );
        assert!(reception.prendre().is_none());
        drop(reception);
        assert!(!passer_au_visura_ouvert(&donnees, Path::new("/a.visura")));
        let _ = fs::remove_dir_all(&donnees);
    }

    #[test]
    fn un_visura_qui_ne_repond_pas_n_empeche_pas_d_ouvrir() {
        let donnees = donnees("muet");
        let verrou = ouvrir_le_verrou(&donnees).unwrap();
        verrou.try_lock().unwrap();
        assert!(!passer_au_visura_ouvert(&donnees, Path::new("/a.visura")));
        assert!(!donnees.join(DEMANDE).exists());
        drop(verrou);
        fs::remove_dir_all(&donnees).unwrap();
    }
}
