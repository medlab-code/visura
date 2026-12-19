// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Territoire couvert : la Côte-d'Or. Son contour réel (Géoplateforme) sert à masquer le reste de la carte et à refuser
//! les photos prises hors du département. Celui de Dijon Métropole n'est que visuel (voile léger et contour) : il ne
//! filtre rien ; tant qu'il charge, l'emprise du département en tient lieu.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use geo::geodesie::LonLat;
use geo::territoire::EMPRISE_COTE_DOR;
use interface::masque::{
    FiltreTerritoire, MasqueMaillage, construire_masque_exterieur, construire_masque_interieur,
};
use interface::tache::Tache;
use services::ClientWeb;
use services::admin::{LimitesTerritoire, charger_limites_cote_dor};

/// Message affiché quand une photo est hors du territoire.
pub const MESSAGE_HORS_TERRITOIRE: &str =
    "Cette photo est hors de la Côte-d'Or. Visura se limite à ce département pour l'instant.";
/// Attente avant de réessayer un chargement du contour qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(30);

/// Contour de la Côte-d'Or et ce qu'on en tire.
pub struct Contour {
    pub anneaux: Vec<Vec<LonLat>>,
    pub masque: MasqueMaillage,
    /// Dijon Métropole : affichage seulement, sans effet sur le filtre des photos.
    pub metropole: Vec<Vec<LonLat>>,
    pub masque_metropole: MasqueMaillage,
    pub filtre: Arc<FiltreTerritoire>,
}

impl Contour {
    fn depuis_anneaux(anneaux: Vec<Vec<LonLat>>, metropole: Vec<Vec<LonLat>>) -> Self {
        Self {
            masque: construire_masque_exterieur(&anneaux),
            masque_metropole: construire_masque_interieur(&metropole),
            metropole,
            filtre: Arc::new(FiltreTerritoire::depuis_anneaux(&anneaux, &[])),
            anneaux,
        }
    }
}

pub struct Territoire {
    client: Arc<ClientWeb>,
    contour: Option<Contour>,
    chargement: Option<Tache<Result<LimitesTerritoire, String>>>,
    prochain_essai: Instant,
}

impl Territoire {
    pub fn new(client: Arc<ClientWeb>) -> Self {
        Self {
            client,
            contour: None,
            chargement: None,
            prochain_essai: Instant::now(),
        }
    }

    /// Lance le chargement du contour, le relève, et le relance après un échec.
    pub fn avancer(&mut self, contexte: &Context) {
        if let Some(tache) = &mut self.chargement
            && let Some(resultat) = tache.relever()
        {
            self.chargement = None;
            match resultat {
                Ok(limites) => {
                    self.contour = Some(Contour::depuis_anneaux(
                        limites.cote_dor,
                        limites.dijon_metropole,
                    ));
                }
                Err(_) => self.prochain_essai = Instant::now() + DELAI_NOUVEL_ESSAI,
            }
        }
        if self.contour.is_some() || self.chargement.is_some() {
            return;
        }
        let maintenant = Instant::now();
        if maintenant < self.prochain_essai {
            contexte.request_repaint_after(self.prochain_essai - maintenant);
            return;
        }
        let client = Arc::clone(&self.client);
        self.chargement = Some(Tache::lancer(contexte, move || {
            charger_limites_cote_dor(&client)
        }));
    }

    pub fn contour(&self) -> Option<&Contour> {
        self.contour.as_ref()
    }

    /// Vrai si `position` est dans la Côte-d'Or (d'après l'emprise du département tant que le contour charge).
    pub fn contient(&self, position: LonLat) -> bool {
        match &self.contour {
            Some(contour) => contour.filtre.contient_point(position),
            None => EMPRISE_COTE_DOR.contient(position),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carre(lon0: f64, lat0: f64, cote: f64) -> Vec<LonLat> {
        [(0.0, 0.0), (cote, 0.0), (cote, cote), (0.0, cote)]
            .map(|(dx, dy)| LonLat {
                lon: lon0 + dx,
                lat: lat0 + dy,
            })
            .to_vec()
    }

    fn client() -> Arc<ClientWeb> {
        Arc::new(ClientWeb::new(
            services::Application {
                dossier_cache: "essai",
                agent: "essai",
            },
            None,
        ))
    }

    #[test]
    fn sans_contour_l_emprise_du_departement_decide() {
        let territoire = Territoire::new(client());
        assert!(territoire.contient(LonLat {
            lon: 4.79,
            lat: 47.46
        }));
        assert!(!territoire.contient(LonLat {
            lon: 2.35,
            lat: 48.85
        }));
    }

    #[test]
    fn avec_contour_le_contour_reel_decide() {
        let mut territoire = Territoire::new(client());
        // Un contour plus petit que l'emprise : un point de l'emprise hors du contour est refusé.
        territoire.contour = Some(Contour::depuis_anneaux(
            vec![carre(4.5, 47.0, 0.5)],
            Vec::new(),
        ));
        assert!(territoire.contient(LonLat {
            lon: 4.7,
            lat: 47.2
        }));
        assert!(!territoire.contient(LonLat {
            lon: 5.3,
            lat: 47.9
        }));
        assert!(
            !territoire
                .contour()
                .expect("contour")
                .masque
                .indices
                .is_empty()
        );
    }

    #[test]
    fn la_metropole_n_est_que_visuelle() {
        let mut territoire = Territoire::new(client());
        territoire.contour = Some(Contour::depuis_anneaux(
            vec![carre(4.5, 47.0, 0.5)],
            vec![carre(4.6, 47.1, 0.1)],
        ));
        // Un point dans la Métropole reste accepté, et son masque existe.
        assert!(territoire.contient(LonLat {
            lon: 4.65,
            lat: 47.15
        }));
        assert!(
            !territoire
                .contour()
                .expect("contour")
                .masque_metropole
                .indices
                .is_empty()
        );
    }
}
