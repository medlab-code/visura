// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Accès aux services web libres (Géoplateforme de l'IGN, Panoramax) et cache disque local.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub mod admin;
pub mod altimetrie;
pub mod cache;
pub mod cadastre;
pub mod eau;
pub mod fichier;
pub mod lieu;
pub mod mvt;
pub mod nuage;
pub mod panoramax;
pub mod reponse;
pub mod requeteur;
pub mod voirie;

/// Service WFS de la Géoplateforme de l'IGN.
pub const URL_WFS: &str = "https://data.geopf.fr/wfs/ows";

/// Identité de l'application : dossier de son cache disque et agent HTTP (`User-Agent`) de ses requêtes.
#[derive(Clone, Copy)]
pub struct Application {
    pub dossier_cache: &'static str,
    pub agent: &'static str,
}

/// Téléchargement Panoramax terminé, réussi ou non.
pub struct Telechargement<'a> {
    pub url: &'a str,
    pub debut: Instant,
    /// Temps passé avant les envois : écart entre deux requêtes, refus « 429 », pauses avant une reprise.
    pub attente: Duration,
    /// Du début à la fin, attente comprise.
    pub duree: Duration,
    /// Octets reçus (0 : pas de contenu), ou l'erreur.
    pub resultat: Result<usize, &'a str>,
}

type Observateur = Box<dyn Fn(&Telechargement<'_>) + Send + Sync>;

/// Client HTTP et cache disque pour les services web (Géoplateforme de l'IGN, Panoramax).
pub struct ClientWeb {
    http: reqwest::blocking::Client,
    cache: Option<PathBuf>,
    prochaine_alti: Mutex<Instant>,
    prochaine_panoramax: Mutex<Instant>,
    /// Images de Panoramax : à part, pour qu'elles n'attendent pas derrière les requêtes de l'API.
    prochaine_image: Mutex<Instant>,
    /// Tuiles du filaire : à part aussi, car la carte qui suit la photo en demande sans cesse.
    prochain_filaire: Mutex<Instant>,
    prochaine_nuage: Mutex<Instant>,
    prochaine_wfs: Mutex<Instant>,
    /// Prévenu de chaque téléchargement Panoramax, pour en mesurer les durées.
    observateur: Option<Observateur>,
}

impl ClientWeb {
    /// Construit un client avec un dossier de cache disque optionnel.
    pub fn new(application: Application, cache: Option<PathBuf>) -> Self {
        let http = reglages_http(application.agent)
            // Une adresse d'image ou une redirection ne doit mener ni en clair, ni au réseau local en `http`.
            .https_only(true)
            .build()
            .expect("le client HTTP se construit");
        Self {
            http,
            cache,
            prochaine_alti: Mutex::new(Instant::now()),
            prochaine_panoramax: Mutex::new(Instant::now()),
            prochaine_image: Mutex::new(Instant::now()),
            prochain_filaire: Mutex::new(Instant::now()),
            prochaine_nuage: Mutex::new(Instant::now()),
            prochaine_wfs: Mutex::new(Instant::now()),
            observateur: None,
        }
    }

    /// Appelle `observateur` à la fin de chaque téléchargement Panoramax, depuis le fil qui l'a fait.
    pub fn observe_par(
        mut self,
        observateur: impl Fn(&Telechargement<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.observateur = Some(Box::new(observateur));
        self
    }

    pub(crate) fn signaler(&self, telechargement: &Telechargement<'_>) {
        if let Some(observateur) = &self.observateur {
            observateur(telechargement);
        }
    }

    /// Construit un client avec le cache disque par défaut (désactivé si l'espace libre est < 3 Go).
    pub fn avec_cache_defaut(application: Application) -> (Self, Option<String>) {
        match cache::dossier_cache(application, "donnees") {
            Ok(dossier) => (Self::new(application, Some(dossier)), None),
            Err(raison) => (
                Self::new(application, None),
                Some(format!("Cache disque désactivé : {raison}.")),
            ),
        }
    }

    pub fn http(&self) -> &reqwest::blocking::Client {
        &self.http
    }

    pub fn cache(&self) -> Option<&Path> {
        self.cache.as_deref()
    }

    pub(crate) fn cadencer_altimetrie(&self, ecart: Duration) {
        cadencer(&self.prochaine_alti, ecart);
    }

    pub(crate) fn repousser_altimetrie(&self, delai: Duration) {
        repousser(&self.prochaine_alti, delai);
    }

    pub(crate) fn cadencer_panoramax(&self, ecart: Duration) {
        cadencer(&self.prochaine_panoramax, ecart);
    }

    pub(crate) fn repousser_panoramax(&self, delai: Duration) {
        repousser(&self.prochaine_panoramax, delai);
    }

    /// Attend la fin d'un éventuel refus « 429 » ; les images n'ont pas d'écart minimal entre elles.
    pub(crate) fn cadencer_image(&self) {
        cadencer(&self.prochaine_image, Duration::ZERO);
    }

    pub(crate) fn repousser_image(&self, delai: Duration) {
        repousser(&self.prochaine_image, delai);
    }

    pub(crate) fn cadencer_filaire(&self, ecart: Duration) {
        cadencer(&self.prochain_filaire, ecart);
    }

    pub(crate) fn repousser_filaire(&self, delai: Duration) {
        repousser(&self.prochain_filaire, delai);
    }

    pub(crate) fn cadencer_nuage(&self, ecart: Duration) {
        cadencer(&self.prochaine_nuage, ecart);
    }

    pub(crate) fn repousser_nuage(&self, delai: Duration) {
        repousser(&self.prochaine_nuage, delai);
    }

    pub(crate) fn cadencer_wfs(&self, ecart: Duration) {
        cadencer(&self.prochaine_wfs, ecart);
    }

    pub(crate) fn repousser_wfs(&self, delai: Duration) {
        repousser(&self.prochaine_wfs, delai);
    }
}

/// Réglages du client HTTP : identité de l'application et délais. Séparés de [`ClientWeb::new`] pour que le test de
/// compression puisse les reprendre sans imposer `https_only`.
fn reglages_http(agent: &str) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .user_agent(agent)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
}

/// Attente par défaut après un « 429 » sans `Retry-After` (valeur de départ, à ajuster à l'essai).
const ATTENTE_429_DEFAUT: Duration = Duration::from_secs(5);
/// Marge ajoutée à l'attente demandée par le serveur (valeur de départ, à ajuster à l'essai).
const MARGE_429: Duration = Duration::from_millis(200);
/// Attente la plus longue acceptée du serveur : au-delà, l'application semblerait figée.
const ATTENTE_429_MAX_S: f64 = 60.0;

/// Durée à attendre après un « 429 » : les secondes de `Retry-After`, ou la valeur par défaut, plus une marge.
fn duree_attente_429(retry_after: Option<&str>) -> Duration {
    let base = retry_after
        .and_then(|valeur| valeur.trim().parse::<f64>().ok())
        .filter(|&secondes| secondes.is_finite() && secondes > 0.0)
        .map(|secondes| Duration::from_secs_f64(secondes.min(ATTENTE_429_MAX_S)))
        .unwrap_or(ATTENTE_429_DEFAUT);
    base + MARGE_429
}

/// Durée à attendre après la réponse « 429 » `reponse`.
pub(crate) fn attente_apres_429(reponse: &reqwest::blocking::Response) -> Duration {
    duree_attente_429(
        reponse
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|valeur| valeur.to_str().ok()),
    )
}

/// Texte encodé pour une adresse : tout octet autre qu'une lettre, un chiffre, `-`, `.`, `_` ou `~` devient `%XX`.
pub(crate) fn encoder_pour_adresse(texte: &str) -> String {
    texte
        .bytes()
        .map(|octet| match octet {
            b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'-' | b'.' | b'_' | b'~' => {
                char::from(octet).to_string()
            }
            _ => format!("%{octet:02X}"),
        })
        .collect()
}

/// Attend l'échéance du service, puis la reporte de `ecart` pour l'appel suivant.
fn cadencer(echeance: &Mutex<Instant>, ecart: Duration) {
    let attente = {
        let mut garde = echeance.lock().unwrap_or_else(|err| err.into_inner());
        let maintenant = Instant::now();
        let cible = (*garde).max(maintenant);
        *garde = cible + ecart;
        cible.saturating_duration_since(maintenant)
    };
    if !attente.is_zero() {
        std::thread::sleep(attente);
    }
}

/// Reporte l'échéance du service à maintenant + `delai`, si c'est plus tard que l'échéance actuelle.
fn repousser(echeance: &Mutex<Instant>, delai: Duration) {
    let mut garde = echeance.lock().unwrap_or_else(|err| err.into_inner());
    let reprise = Instant::now() + delai;
    if *garde < reprise {
        *garde = reprise;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attente_429_respecte_retry_after_ou_defaut() {
        assert_eq!(duree_attente_429(Some("4")), Duration::from_millis(4200));
        assert_eq!(duree_attente_429(None), Duration::from_millis(5200));
        assert_eq!(
            duree_attente_429(Some("1e30")),
            Duration::from_millis(60_200)
        );
        assert_eq!(
            duree_attente_429(Some("invalide")),
            Duration::from_millis(5200)
        );
    }

    #[test]
    fn la_cadence_espace_deux_appels() {
        let echeance = Mutex::new(Instant::now());
        let ecart = Duration::from_millis(40);
        let debut = Instant::now();
        cadencer(&echeance, ecart);
        cadencer(&echeance, ecart);
        assert!(debut.elapsed() >= ecart);
    }

    #[test]
    fn un_report_retarde_l_appel_suivant() {
        let echeance = Mutex::new(Instant::now());
        repousser(&echeance, Duration::from_millis(60));
        let debut = Instant::now();
        cadencer(&echeance, Duration::ZERO);
        assert!(debut.elapsed() >= Duration::from_millis(50));
    }

    /// Corps de la réponse gzip du serveur d'essai.
    const TEXTE_DE_LA_REPONSE: &str = "{\"fait\": \"la compression fonctionne\"}";

    /// En-têtes bruts d'une requête, lus jusqu'à la ligne vide qui les termine.
    fn lire_entetes(flux: &mut std::net::TcpStream) -> String {
        use std::io::Read;
        let mut brut = Vec::new();
        let mut octet = [0u8; 1];
        while !brut.ends_with(b"\r\n\r\n") {
            match flux.read(&mut octet) {
                Ok(0) | Err(_) => break,
                Ok(_) => brut.push(octet[0]),
            }
        }
        String::from_utf8_lossy(&brut).into_owned()
    }

    #[test]
    fn le_client_annonce_la_compression_et_lect_les_reponses_gzip() {
        // Un serveur local qui note les en-têtes de la requête et répond en gzip.
        let serveur = std::net::TcpListener::bind("127.0.0.1:0").expect("un port local est libre");
        let adresse = serveur.local_addr().expect("adresse du serveur");
        let (envoi, reception) = std::sync::mpsc::channel();
        let fil = std::thread::spawn(move || {
            use std::io::Write;
            let (mut flux, _) = serveur.accept().expect("une connexion arrive");
            envoi
                .send(lire_entetes(&mut flux))
                .expect("les en-têtes sont renvoyés");
            let mut compresse = Vec::new();
            {
                let mut encodeur =
                    flate2::write::GzEncoder::new(&mut compresse, flate2::Compression::default());
                encodeur
                    .write_all(TEXTE_DE_LA_REPONSE.as_bytes())
                    .expect("le corps se compresse");
                encodeur.finish().expect("le gzip est achevé");
            }
            write!(
                flux,
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                compresse.len()
            )
            .expect("la réponse part");
            flux.write_all(&compresse).expect("le corps gzip part");
        });

        let client = reglages_http("essai")
            .build()
            .expect("le client se construit");
        let reponse = client
            .get(format!("http://{adresse}/"))
            .send()
            .expect("le serveur local répond");
        let corps = crate::reponse::octets(reponse).expect("le corps se lit");
        assert_eq!(
            corps,
            TEXTE_DE_LA_REPONSE.as_bytes(),
            "la réponse gzip est décompressée"
        );

        let entetes = reception.recv().expect("les en-têtes du serveur");
        let entetes = entetes.to_lowercase();
        assert!(
            entetes.contains("accept-encoding"),
            "la requête n'annonce pas la compression : {entetes}"
        );
        for annonce in ["gzip", "deflate"] {
            assert!(
                entetes.contains(annonce),
                "« {annonce} » n'est pas annoncé : {entetes}"
            );
        }
        fil.join().expect("le serveur se termine");
    }
}
