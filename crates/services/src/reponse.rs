// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture du corps d'une réponse, bornée en taille et en durée : un serveur défaillant ou malveillant ne doit ni remplir
//! la mémoire, ni retenir un fil.

use std::io::Read;
use std::time::{Duration, Instant};

/// Taille au plus d'une réponse binaire : bien plus que la plus grande photo HD ou qu'une dalle de contours.
const TAILLE_MAX: usize = 256 * 1024 * 1024;
/// Taille au plus d'une réponse textuelle (JSON / GeoJSON / XML).
const TAILLE_MAX_TEXTE: usize = 32 * 1024 * 1024;
/// Durée au plus de la lecture ; le délai du client, lui, repart à chaque morceau reçu.
const DUREE_MAX: Duration = Duration::from_secs(15);
const TAILLE_MORCEAU: usize = 64 * 1024;

/// Erreur d'une lecture abandonnée à cause de sa durée.
pub const TROP_LENTE: &str = "réponse trop lente";

/// Corps de la réponse `corps`.
pub fn octets(corps: impl Read) -> Result<Vec<u8>, String> {
    lire(corps, TAILLE_MAX, DUREE_MAX)
}

/// Corps de la réponse `corps`, en UTF-8 ; les octets invalides sont remplacés.
pub fn texte(corps: impl Read) -> Result<String, String> {
    lire(corps, TAILLE_MAX_TEXTE, DUREE_MAX)
        .map(|octets| String::from_utf8_lossy(&octets).into_owned())
}

fn lire(mut corps: impl Read, taille_max: usize, duree_max: Duration) -> Result<Vec<u8>, String> {
    let debut = Instant::now();
    let mut lus = Vec::new();
    let mut morceau = vec![0; TAILLE_MORCEAU];
    loop {
        let nombre = match corps.read(&mut morceau) {
            Ok(0) => return Ok(lus),
            Ok(nombre) => nombre,
            Err(erreur) if erreur.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(erreur) if delai_depasse(&erreur) => return Err(TROP_LENTE.to_owned()),
            Err(erreur) => return Err(erreur.to_string()),
        };
        if lus.len() + nombre > taille_max {
            return Err("réponse trop volumineuse".to_owned());
        }
        if debut.elapsed() > duree_max {
            return Err(TROP_LENTE.to_owned());
        }
        lus.extend_from_slice(&morceau[..nombre]);
    }
}

/// Le délai du client a passé sans rien recevoir.
fn delai_depasse(erreur: &std::io::Error) -> bool {
    erreur
        .get_ref()
        .and_then(|source| source.downcast_ref::<reqwest::Error>())
        .is_some_and(reqwest::Error::is_timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_reponse_est_lue_en_entier_jusqu_a_la_taille_permise() {
        let corps = vec![7u8; 3 * TAILLE_MORCEAU + 5];
        let lus = lire(&corps[..], corps.len(), DUREE_MAX);
        assert_eq!(lus.as_ref(), Ok(&corps));
        assert!(lire(&corps[..], corps.len() - 1, DUREE_MAX).is_err());
        assert!(
            lire(std::io::repeat(0), 1_000_000, DUREE_MAX).is_err(),
            "sans fin"
        );
        assert_eq!(texte(&b"bonjour"[..]).as_deref(), Ok("bonjour"));
        const { assert!(TAILLE_MAX_TEXTE < TAILLE_MAX) };
    }

    #[test]
    fn un_serveur_qui_s_arrete_en_cours_de_reponse_est_trop_lent() {
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").expect("port libre");
        let adresse = format!("http://{}", ecoute.local_addr().expect("adresse"));
        let serveur = std::thread::spawn(move || {
            let (mut flux, _) = ecoute.accept().expect("connexion");
            let _ = flux.read(&mut [0; 1024]);
            std::io::Write::write_all(
                &mut flux,
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc",
            )
            .expect("début de réponse");
            std::thread::sleep(Duration::from_millis(500));
        });
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(100))
            .build()
            .expect("client");
        let reponse = client.get(adresse).send().expect("en-têtes");
        assert_eq!(octets(reponse), Err(TROP_LENTE.to_owned()));
        serveur.join().expect("serveur");
    }

    #[test]
    fn une_reponse_au_compte_gouttes_est_abandonnee() {
        struct Goutte;
        impl Read for Goutte {
            fn read(&mut self, sortie: &mut [u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_millis(5));
                sortie[0] = 0;
                Ok(1)
            }
        }
        let erreur = lire(Goutte, TAILLE_MAX, Duration::from_millis(50)).expect_err("trop lent");
        assert!(erreur.contains("lente"), "{erreur}");
    }
}
