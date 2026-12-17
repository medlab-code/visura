// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Accès aux services web libres (Géoplateforme de l'IGN, Panoramax) et cache disque local.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub mod admin;
pub mod altimetrie;
pub mod cache;
pub mod mvt;
pub mod panoramax;
pub mod requeteur;

/// Service WFS de la Géoplateforme de l'IGN.
pub const URL_WFS: &str = "https://data.geopf.fr/wfs/ows";

/// Identité de l'application : dossier de son cache disque et agent HTTP (`User-Agent`) de ses requêtes.
#[derive(Clone, Copy)]
pub struct Application {
    pub dossier_cache: &'static str,
    pub agent: &'static str,
}

/// Client HTTP et cache disque pour les services web (Géoplateforme de l'IGN, Panoramax).
pub struct ClientWeb {
    http: reqwest::blocking::Client,
    cache: Option<PathBuf>,
    prochaine_alti: Mutex<Instant>,
}

impl ClientWeb {
    /// Construit un client avec un dossier de cache disque optionnel.
    pub fn new(application: Application, cache: Option<PathBuf>) -> Self {
        let http = reqwest::blocking::Client::builder()
            .user_agent(application.agent)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("le client HTTP se construit");
        Self {
            http,
            cache,
            prochaine_alti: Mutex::new(Instant::now()),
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
        let attente = {
            let mut garde = self
                .prochaine_alti
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            let maintenant = Instant::now();
            let cible = (*garde).max(maintenant);
            *garde = cible + ecart;
            cible.saturating_duration_since(maintenant)
        };
        if !attente.is_zero() {
            std::thread::sleep(attente);
        }
    }

    pub(crate) fn repousser_altimetrie(&self, delai: Duration) {
        let mut garde = self
            .prochaine_alti
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let reprise = Instant::now() + delai;
        if *garde < reprise {
            *garde = reprise;
        }
    }
}
