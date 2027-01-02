// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tâche de fond : un fil, un canal et un rafraîchissement de l'interface à la fin du calcul.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::Context;

/// Redessine l'interface quand il est lâché, à la fin du fil (calcul fini ou paniqué).
struct RedessinALaFin(Context);

impl Drop for RedessinALaFin {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// Calcul lancé sur un fil à part. L'abandonner (la remplacer ou la jeter) ignore son résultat : le fil va au bout de
/// son calcul, mais personne ne l'attend.
pub struct Tache<T> {
    reception: Receiver<T>,
    terminee: bool,
}

impl<T: Send + 'static> Tache<T> {
    /// Lance `calcul` ; l'interface est redessinée quand il a fini.
    pub fn lancer(contexte: &Context, calcul: impl FnOnce() -> T + Send + 'static) -> Self {
        let (envoi, reception) = mpsc::channel();
        let contexte = contexte.clone();
        std::thread::spawn(move || {
            // Redessine aussi quand le calcul panique : l'interface voit alors la tâche terminée sans résultat.
            let _redessin = RedessinALaFin(contexte);
            // Sans récepteur (tâche abandonnée), l'envoi échoue : c'est voulu.
            let _ = envoi.send(calcul());
        });
        Self {
            reception,
            terminee: false,
        }
    }

    /// Résultat, une seule fois, quand le calcul a fini.
    pub fn relever(&mut self) -> Option<T> {
        match self.reception.try_recv() {
            Ok(resultat) => {
                self.terminee = true;
                Some(resultat)
            }
            Err(TryRecvError::Empty) => None,
            // Le fil a paniqué avant d'envoyer : plus rien à attendre.
            Err(TryRecvError::Disconnected) => {
                self.terminee = true;
                None
            }
        }
    }

    /// Vrai tant que le résultat n'a pas été relevé.
    pub fn en_cours(&self) -> bool {
        !self.terminee
    }
}

impl<T: Send + 'static> Tache<Result<T, String>> {
    /// Issue du calcul, une seule fois : son résultat, ou une erreur s'il a paniqué avant de répondre. Rend toujours
    /// quelque chose à la fin, si bien que l'appelant peut alors oublier la tâche.
    pub fn relever_l_issue(&mut self) -> Option<Result<T, String>> {
        if self.terminee {
            return None;
        }
        let resultat = self.relever();
        if resultat.is_none() && self.terminee {
            return Some(Err("L'opération s'est interrompue".to_owned()));
        }
        resultat
    }
}

/// Résultat de `calcul`, ou `None` s'il a paniqué : un fil qui sert plusieurs demandes continue avec la suivante.
pub(crate) fn sans_panique<T>(calcul: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(calcul)).ok()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn attendre<T: Send + 'static>(tache: &mut Tache<T>) -> Option<T> {
        let limite = Instant::now() + Duration::from_secs(5);
        while Instant::now() < limite {
            if let Some(resultat) = tache.relever() {
                return Some(resultat);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn le_resultat_est_releve_une_seule_fois() {
        let mut tache = Tache::lancer(&Context::default(), || 6 * 7);
        assert_eq!(attendre(&mut tache), Some(42));
        assert!(!tache.en_cours());
        assert_eq!(tache.relever(), None);
    }

    #[test]
    fn en_cours_tant_que_rien_n_est_releve() {
        let (feu_vert, attente) = mpsc::channel::<()>();
        let mut tache = Tache::lancer(&Context::default(), move || {
            attente.recv().expect("signal");
            "fini"
        });
        assert!(tache.en_cours());
        assert_eq!(tache.relever(), None);
        feu_vert.send(()).expect("fil vivant");
        assert_eq!(attendre(&mut tache), Some("fini"));
    }

    #[test]
    fn remplacer_une_tache_ignore_l_ancienne() {
        let (feu_vert, attente) = mpsc::channel::<()>();
        let mut courante = Tache::lancer(&Context::default(), move || {
            let _ = attente.recv();
            "ancienne"
        });
        assert!(courante.en_cours());
        courante = Tache::lancer(&Context::default(), || "nouvelle");
        // L'ancienne est lâchée : son résultat n'arrive jamais ici, même une fois son calcul fini.
        let _ = feu_vert.send(());
        assert_eq!(attendre(&mut courante), Some("nouvelle"));
    }

    #[test]
    fn un_calcul_qui_panique_redessine_l_interface() {
        let contexte = Context::default();
        let (redessins, recu) = mpsc::channel();
        contexte.set_request_repaint_callback(move |_| {
            let _ = redessins.send(());
        });
        let _tache: Tache<u8> = Tache::lancer(&contexte, || panic!("essai"));
        assert!(recu.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn un_calcul_qui_panique_ne_bloque_pas_l_attente() {
        let mut tache: Tache<u8> = Tache::lancer(&Context::default(), || panic!("essai"));
        let limite = Instant::now() + Duration::from_secs(5);
        while tache.en_cours() && Instant::now() < limite {
            let _ = tache.relever();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!tache.en_cours());
    }

    fn attendre_l_issue(tache: &mut Tache<Result<u8, String>>) -> Option<Result<u8, String>> {
        let limite = Instant::now() + Duration::from_secs(5);
        while Instant::now() < limite {
            if let Some(issue) = tache.relever_l_issue() {
                return Some(issue);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn l_issue_d_un_calcul_qui_panique_est_une_erreur_rendue_une_fois() {
        let contexte = Context::default();
        let mut reussie = Tache::lancer(&contexte, || Ok(3));
        assert_eq!(attendre_l_issue(&mut reussie), Some(Ok(3)));
        assert_eq!(reussie.relever_l_issue(), None);
        let mut paniquee = Tache::lancer(&contexte, || panic!("essai"));
        assert!(matches!(attendre_l_issue(&mut paniquee), Some(Err(_))));
        assert_eq!(paniquee.relever_l_issue(), None);
    }
}
