// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vérification de l'accès aux services web appelés par Visura (Panoramax et Géoplateforme de l'IGN).
//!
//! Un échec signale un proxy, un pare-feu ou une panne réseau ; chaque vérification est réessayée une
//! fois après 2 s avant d'être comptée en échec.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use eframe::egui::Context;
use services::ClientWeb;

/// Délai avant le nouvel essai en cas d'échec.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(2);

/// Services appelés par Visura, avec une petite requête par service (pas de cache disque).
pub const SERVICES: &[(&str, &str)] = &[
    (
        "Panoramax : recherche de photos",
        "https://api.panoramax.xyz/api/search?limit=1",
    ),
    (
        "Panoramax : filaire (tuiles)",
        "https://api.panoramax.xyz/api/map/14/8396/5876.mvt",
    ),
    (
        "Panoramax : photos de l'IGN",
        "https://panoramax.ign.fr/api/search?limit=1",
    ),
    (
        "Panoramax : fichiers des photos (stockage)",
        "https://panoramax.ign.fr/api/pictures/cd8cf3a0-6567-40f0-8805-94172a5dfc3c/thumb.jpg",
    ),
    (
        "IGN : fonds de carte (WMTS)",
        "https://data.geopf.fr/wmts?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0\
         &LAYER=GEOGRAPHICALGRIDSYSTEMS.PLANIGNV2&STYLE=normal&TILEMATRIXSET=PM\
         &TILEMATRIX=0&TILEROW=0&TILECOL=0&FORMAT=image/png",
    ),
    (
        "IGN : plan vectoriel (TMS)",
        "https://data.geopf.fr/tms/1.0.0/PLAN.IGN/12/2105/1433.pbf",
    ),
    (
        "IGN : altitudes du LiDAR HD",
        "https://data.geopf.fr/altimetrie/1.0/calcul/alti/rest/elevation.json\
         ?lon=4.55&lat=47.26&resource=ign_lidar_hd_mnt_mono_wld&zonly=true",
    ),
    (
        "IGN : altitudes du RGE ALTI (secours du LiDAR HD)",
        "https://data.geopf.fr/altimetrie/1.0/calcul/alti/rest/elevation.json\
         ?lon=4.55&lat=47.26&resource=ign_rge_alti_wld&zonly=true",
    ),
    (
        "IGN : BD TOPO (WFS)",
        "https://data.geopf.fr/wfs/ows?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES=BDTOPO_V3:commune&COUNT=1&PROPERTYNAME=nom_officiel&OUTPUTFORMAT=application/json",
    ),
    (
        "IGN : recherche de lieux (géocodage)",
        "https://data.geopf.fr/geocodage/completion?text=pouilly&maximumResponses=1",
    ),
];

/// État d'un service lors d'une vérification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EtatService {
    EnAttente,
    NouvelEssai(String),
    Accessible,
    Echec(String),
}

impl EtatService {
    /// Texte court affiché à droite du nom du service.
    pub fn libelle(&self) -> String {
        match self {
            Self::EnAttente => "…".to_owned(),
            Self::NouvelEssai(raison) => format!("{raison}, nouvel essai"),
            Self::Accessible => "accessible".to_owned(),
            Self::Echec(raison) => raison.clone(),
        }
    }

    /// Vrai tant que la vérification de ce service n'est pas terminée.
    pub fn est_en_cours(&self) -> bool {
        matches!(self, Self::EnAttente | Self::NouvelEssai(_))
    }
}

/// Suivi asynchrone de l'état d'accès aux services web.
pub struct VerificationServices {
    etats: Vec<EtatService>,
    generation: u64,
    recepteur: Option<mpsc::Receiver<(u64, usize, EtatService)>>,
}

impl Default for VerificationServices {
    fn default() -> Self {
        Self::new()
    }
}

impl VerificationServices {
    /// Initialise tous les services en attente.
    pub fn new() -> Self {
        Self {
            etats: vec![EtatService::EnAttente; SERVICES.len()],
            generation: 0,
            recepteur: None,
        }
    }

    /// Lance (ou relance) la vérification de tous les services en arrière-plan.
    pub fn lancer(&mut self, contexte: &Context, client: &Arc<ClientWeb>) {
        self.generation += 1;
        let generation = self.generation;
        self.etats.fill(EtatService::EnAttente);
        let (emetteur, recepteur) = mpsc::channel();
        self.recepteur = Some(recepteur);

        for (indice, &(_, url)) in SERVICES.iter().enumerate() {
            let emetteur = emetteur.clone();
            let contexte = contexte.clone();
            let client = Arc::clone(client);
            thread::spawn(move || {
                verifier_un_service(&client, url, generation, indice, &emetteur, &contexte)
            });
        }
    }

    /// Applique les réponses arrivées depuis l'image précédente.
    pub fn relever(&mut self) {
        let mut deconnecte = false;
        if let Some(recepteur) = &self.recepteur {
            loop {
                match recepteur.try_recv() {
                    Ok((generation, indice, etat)) => {
                        if generation == self.generation && indice < self.etats.len() {
                            self.etats[indice] = etat;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        deconnecte = true;
                        break;
                    }
                }
            }
        }
        if deconnecte {
            // Tous les fils ont fini : un service encore attendu ne répondra plus, le sien a paniqué.
            for etat in self.etats.iter_mut().filter(|etat| etat.est_en_cours()) {
                *etat = EtatService::Echec("vérification interrompue".to_owned());
            }
        }
        if deconnecte || !self.en_cours() {
            self.recepteur = None;
        }
    }

    /// Retourne `(accessibles, en_echec, total)`.
    pub fn bilan(&self) -> (usize, usize, usize) {
        let total = self.etats.len();
        let accessibles = self
            .etats
            .iter()
            .filter(|etat| matches!(etat, EtatService::Accessible))
            .count();
        let en_echec = self
            .etats
            .iter()
            .filter(|etat| matches!(etat, EtatService::Echec(_)))
            .count();
        (accessibles, en_echec, total)
    }

    /// Vrai si au moins un service est encore en attente ou en cours de nouvel essai.
    pub fn en_cours(&self) -> bool {
        self.etats.iter().any(EtatService::est_en_cours)
    }

    /// Vrai si au moins un service est en échec définitif (après nouvel essai).
    pub fn a_un_echec(&self) -> bool {
        self.etats
            .iter()
            .any(|etat| matches!(etat, EtatService::Echec(_)))
    }

    /// Résumé lisible affiché en tête de l'onglet « Application ».
    pub fn resume(&self) -> String {
        let (accessibles, _, total) = self.bilan();
        let en_cours = self.etats.iter().filter(|etat| etat.est_en_cours()).count();
        let s = if accessibles > 1 { "s" } else { "" };
        if accessibles == total {
            "Tous les services répondent".to_owned()
        } else if en_cours == total {
            "Vérification en cours".to_owned()
        } else if en_cours > 0 {
            format!("{accessibles} service{s} sur {total} accessible{s} · {en_cours} en cours")
        } else {
            format!("{accessibles} service{s} sur {total} accessible{s}")
        }
    }

    /// Itère sur chaque service avec son état courant.
    pub fn lignes(&self) -> impl Iterator<Item = (&'static str, &EtatService)> {
        SERVICES.iter().map(|&(nom, _)| nom).zip(self.etats.iter())
    }
}

fn verifier_un_service(
    client: &ClientWeb,
    url: &str,
    generation: u64,
    indice: usize,
    emetteur: &mpsc::Sender<(u64, usize, EtatService)>,
    contexte: &Context,
) {
    for tentative in 0..2 {
        if tentative > 0 {
            thread::sleep(DELAI_NOUVEL_ESSAI);
        }
        let raison = match client.http().get(url).send() {
            Ok(reponse) if reponse.status().is_success() => {
                let _ = emetteur.send((generation, indice, EtatService::Accessible));
                contexte.request_repaint();
                return;
            }
            Ok(reponse) => format!("HTTP {}", reponse.status().as_u16()),
            Err(erreur) => {
                if erreur.is_timeout() {
                    "pas de réponse".to_owned()
                } else {
                    "bloqué".to_owned()
                }
            }
        };
        let etat = if tentative == 0 {
            EtatService::NouvelEssai(raison)
        } else {
            EtatService::Echec(raison)
        };
        let _ = emetteur.send((generation, indice, etat));
        contexte.request_repaint();
    }
}

#[cfg(test)]
impl VerificationServices {
    /// Construit un suivi avec tous les services accessibles, pour les tests d'interface.
    pub fn avec_etats_pour_essai() -> Self {
        Self {
            etats: vec![EtatService::Accessible; SERVICES.len()],
            generation: 1,
            recepteur: None,
        }
    }

    /// Le premier service est bloqué, les autres répondent.
    pub fn avec_un_echec_pour_essai() -> Self {
        let mut services = Self::avec_etats_pour_essai();
        services.etats[0] = EtatService::Echec("bloqué".to_owned());
        services
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liste_des_services_valide() {
        assert!(!SERVICES.is_empty());
        for &(nom, url) in SERVICES {
            assert!(!nom.trim().is_empty());
            assert!(url.starts_with("https://"), "URL invalide : {url}");
        }
    }

    #[test]
    fn un_service_dont_le_fil_s_arrete_ne_reste_pas_en_attente() {
        let mut verif = VerificationServices::new();
        let (emetteur, recepteur) = mpsc::channel();
        verif.recepteur = Some(recepteur);
        emetteur.send((0, 0, EtatService::Accessible)).unwrap();
        verif.relever();
        assert!(verif.en_cours());
        drop(emetteur);
        verif.relever();
        assert!(!verif.en_cours());
        assert_eq!(verif.bilan(), (1, SERVICES.len() - 1, SERVICES.len()));
    }

    #[test]
    fn bilan_et_resume_suivent_les_etats() {
        let mut verif = VerificationServices::new();
        let total = SERVICES.len();
        assert_eq!(verif.bilan(), (0, 0, total));
        assert!(verif.en_cours());
        assert!(!verif.a_un_echec());
        assert_eq!(verif.resume(), "Vérification en cours");

        verif.etats[0] = EtatService::NouvelEssai("HTTP 503".to_owned());
        assert_eq!(verif.bilan(), (0, 0, total));
        assert!(!verif.a_un_echec());
        assert_eq!(verif.etats[0].libelle(), "HTTP 503, nouvel essai");

        verif.etats[0] = EtatService::Accessible;
        verif.etats[1] = EtatService::Echec("bloqué".to_owned());
        assert_eq!(verif.bilan(), (1, 1, total));
        assert!(verif.a_un_echec());
        assert_eq!(
            verif.resume(),
            format!("1 service sur {total} accessible · {} en cours", total - 2)
        );

        verif.etats.fill(EtatService::Accessible);
        assert!(!verif.en_cours());
        assert!(!verif.a_un_echec());
        assert_eq!(verif.resume(), "Tous les services répondent");
    }
}
