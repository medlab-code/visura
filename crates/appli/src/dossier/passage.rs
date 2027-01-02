// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Un seul Visura à la fois : deux écriraient les mêmes fichiers de séance, l'un effaçant l'autre. Un lancement de plus
//! passe son dossier de travail, s'il en a un, au Visura déjà ouvert, ramène sa fenêtre devant et s'arrête.
//!
//! Le Visura ouvert tient un verrou, que le système libère à sa fin même après une panne, et surveille un dossier où
//! chaque lancement dépose sa demande dans un fichier à lui.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{Context, ViewportCommand, ViewportId};
use services::fichier::ecrire_atomique;

const VERROU: &str = "visura.verrou";
const DEMANDES: &str = "demandes";
const EXTENSION: &str = "txt";
const INTERVALLE: Duration = Duration::from_millis(300);
/// Au-delà, le Visura ouvert ne répond pas.
const ATTENTE: Duration = Duration::from_secs(3);

/// Ce que ce lancement doit faire.
pub enum Lancement {
    /// S'ouvrir ; sans réception si le dossier de données ne permet pas de verrou.
    Ouvrir(Option<Reception>),
    /// S'arrêter : le Visura déjà ouvert a pris la demande.
    Transmis,
    /// Le Visura déjà ouvert ne répond pas.
    SansReponse,
}

/// Demandes d'autres lancements, tant que ce Visura tient le verrou.
pub struct Reception {
    /// Fenêtre à ramener devant, une fois créée. Le fil des demandes s'arrête quand elle n'est plus là : libérée avant le
    /// verrou, pour qu'il ne prenne pas les demandes du Visura suivant.
    contexte: Arc<OnceLock<Context>>,
    dossiers: Receiver<PathBuf>,
    _verrou: File,
}

/// Prend le verrou ou passe `dossier` au Visura qui le tient. `donnees` : dossier de données de l'application.
pub fn lancer(donnees: &Path, dossier: Option<&Path>) -> Lancement {
    let Ok(verrou) = ouvrir_le_verrou(donnees) else {
        return Lancement::Ouvrir(None);
    };
    match verrou.try_lock() {
        Ok(()) => Lancement::Ouvrir(Some(Reception::commencer(donnees, verrou))),
        Err(TryLockError::WouldBlock) if transmettre(donnees, dossier) => Lancement::Transmis,
        Err(TryLockError::WouldBlock) => Lancement::SansReponse,
        Err(TryLockError::Error(_)) => Lancement::Ouvrir(None),
    }
}

impl Reception {
    fn commencer(donnees: &Path, verrou: File) -> Self {
        let (envoi, dossiers) = mpsc::channel();
        let contexte = Arc::new(OnceLock::<Context>::new());
        let (demandes, fenetre) = (donnees.join(DEMANDES), Arc::downgrade(&contexte));
        thread::spawn(move || {
            while let Some(fenetre) = fenetre.upgrade() {
                for (chemin_demande, dossier) in prendre_les_demandes(&demandes) {
                    if let Some(dossier) = dossier
                        && envoi.send(dossier).is_err()
                    {
                        // Instance en cours de fermeture : le fichier reste en place pour ne pas perdre la demande.
                        return;
                    }
                    let _ = fs::remove_file(&chemin_demande);
                    if let Some(contexte) = fenetre.get() {
                        ramener_devant(contexte);
                    }
                }
                drop(fenetre);
                thread::sleep(INTERVALLE);
            }
        });
        Self {
            contexte,
            dossiers,
            _verrou: verrou,
        }
    }

    /// Donne la fenêtre à ramener devant à chaque demande.
    pub fn suivre(&self, contexte: &Context) {
        let _ = self.contexte.set(contexte.clone());
    }

    /// Prochain dossier à ouvrir.
    pub fn prendre(&self) -> Option<PathBuf> {
        self.dossiers.try_recv().ok()
    }
}

fn ramener_devant(contexte: &Context) {
    for commande in [ViewportCommand::Minimized(false), ViewportCommand::Focus] {
        contexte.send_viewport_cmd_to(ViewportId::ROOT, commande);
    }
    contexte.request_repaint();
}

fn ouvrir_le_verrou(donnees: &Path) -> io::Result<File> {
    fs::create_dir_all(donnees)?;
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(donnees.join(VERROU))
}

/// Dépose la demande et attend qu'elle soit prise ; vrai si elle l'est. Une demande vide ramène seulement la fenêtre.
fn transmettre(donnees: &Path, dossier: Option<&Path>) -> bool {
    let demandes = donnees.join(DEMANDES);
    let demande = demandes.join(format!("{}.{EXTENSION}", std::process::id()));
    // Le Visura ouvert n'a pas forcément le même dossier courant.
    let absolu = dossier.map(|dossier| std::path::absolute(dossier).unwrap_or(dossier.to_owned()));
    let texte = absolu.map_or(String::new(), |absolu| {
        absolu.to_string_lossy().into_owned()
    });
    let deposee = fs::create_dir_all(&demandes)
        .is_ok_and(|()| ecrire_atomique(&demande, texte.as_bytes()).is_ok());
    if !deposee {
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

/// Demandes déposées : `(chemin_du_fichier_demande, dossier_ou_none)`. Le fichier n'est retiré qu'après envoi réussi.
fn prendre_les_demandes(demandes: &Path) -> Vec<(PathBuf, Option<PathBuf>)> {
    let Ok(fichiers) = fs::read_dir(demandes) else {
        return Vec::new();
    };
    fichiers
        .flatten()
        .map(|fichier| fichier.path())
        // Un fichier en cours d'écriture porte un autre nom.
        .filter(|chemin| chemin.extension().is_some_and(|e| e == EXTENSION))
        .filter_map(|chemin| {
            let texte = fs::read_to_string(&chemin).ok()?;
            let dossier = (!texte.is_empty()).then(|| PathBuf::from(texte));
            Some((chemin, dossier))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn donnees(nom: &str) -> PathBuf {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-passage-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        dossier
    }

    fn ouvrir(donnees: &Path) -> Reception {
        match lancer(donnees, None) {
            Lancement::Ouvrir(Some(reception)) => reception,
            _ => panic!("le premier Visura s'ouvre"),
        }
    }

    #[test]
    fn un_second_lancement_s_arrete_avec_ou_sans_dossier() {
        let donnees = donnees("second");
        let reception = ouvrir(&donnees);
        assert!(matches!(lancer(&donnees, None), Lancement::Transmis));
        assert!(reception.prendre().is_none(), "rien à ouvrir");

        let dossier = std::env::temp_dir().join("ponts é.visura");
        assert!(matches!(
            lancer(&donnees, Some(&dossier)),
            Lancement::Transmis
        ));
        assert_eq!(reception.dossiers.recv_timeout(ATTENTE), Ok(dossier));
        assert!(reception.prendre().is_none());

        // Une fois fermé, le suivant s'ouvre
        drop(reception);
        drop(ouvrir(&donnees));
        let _ = fs::remove_dir_all(&donnees);
    }

    #[test]
    fn un_visura_ferme_ne_prend_plus_les_demandes() {
        let donnees = donnees("ferme");
        drop(ouvrir(&donnees));
        let demande = donnees.join(DEMANDES).join("1.txt");
        fs::create_dir_all(donnees.join(DEMANDES)).unwrap();
        // Le fil peut finir le tour commencé avant la fermeture
        thread::sleep(INTERVALLE / 3);
        fs::write(&demande, "/a.visura").unwrap();
        thread::sleep(INTERVALLE * 2);
        assert!(demande.exists(), "elle attend le Visura suivant");
        fs::remove_dir_all(&donnees).unwrap();
    }

    #[test]
    fn deux_demandes_deposees_ensemble_arrivent_toutes_les_deux() {
        let demandes = donnees("ensemble").join(DEMANDES);
        fs::create_dir_all(&demandes).unwrap();
        for (nom, texte) in [
            ("1.txt", "/a.visura"),
            ("2.txt", "/b.visura"),
            (".3.0.tmp", "/"),
        ] {
            fs::write(demandes.join(nom), texte).unwrap();
        }
        let mut prises: Vec<_> = prendre_les_demandes(&demandes)
            .into_iter()
            .map(|(chemin, dossier)| {
                fs::remove_file(chemin).unwrap();
                dossier
            })
            .collect();
        prises.sort();
        assert_eq!(prises, [Some("/a.visura".into()), Some("/b.visura".into())]);
        assert!(prendre_les_demandes(&demandes).is_empty());
        fs::remove_dir_all(demandes.parent().unwrap()).unwrap();
    }

    #[test]
    fn un_visura_qui_ne_repond_pas_est_signale() {
        let donnees = donnees("muet");
        let verrou = ouvrir_le_verrou(&donnees).unwrap();
        verrou.try_lock().unwrap();
        assert!(matches!(
            lancer(&donnees, Some(Path::new("/a.visura"))),
            Lancement::SansReponse
        ));
        let restantes = fs::read_dir(donnees.join(DEMANDES)).unwrap().count();
        assert_eq!(restantes, 0, "la demande est retirée");
        drop(verrou);
        fs::remove_dir_all(&donnees).unwrap();
    }
}
