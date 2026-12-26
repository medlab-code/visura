// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Territoire couvert : le département choisi. Son contour réel (Géoplateforme) sert à masquer le reste de la carte et à
//! refuser les photos prises ailleurs ; tant qu'il charge, l'emprise du département en tient lieu. Celui de ses métropoles
//! n'est que visuel (voile léger et contour) : il ne filtre rien.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use geo::departements::Departement;
use geo::geodesie::LonLat;
use interface::masque::{
    FiltreTerritoire, MasqueMaillage, construire_masque_exterieur, construire_masque_interieur,
};
use interface::tache::Tache;
use services::ClientWeb;
use services::admin::{LimitesTerritoire, charger_limites};

/// Attente avant de réessayer un chargement du contour qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(30);

/// Contour du département et ce qu'on en tire.
pub struct Contour {
    pub anneaux: Vec<Vec<LonLat>>,
    pub masque: MasqueMaillage,
    /// Morceaux d'un autre département enfermés dans celui-ci : voilés et exclus comme l'extérieur.
    pub enclaves: Vec<Vec<LonLat>>,
    pub masque_enclaves: MasqueMaillage,
    /// Métropoles : affichage seulement, sans effet sur le filtre des photos.
    pub metropoles: Vec<Vec<LonLat>>,
    pub masque_metropoles: MasqueMaillage,
    pub filtre: Arc<FiltreTerritoire>,
}

impl Contour {
    /// Triangule les voiles : long, à appeler hors du fil d'affichage.
    fn depuis_limites(limites: LimitesTerritoire) -> Self {
        let LimitesTerritoire {
            departement,
            enclaves,
            metropoles,
        } = limites;
        Self {
            masque: construire_masque_exterieur(&departement),
            masque_enclaves: construire_masque_interieur(&enclaves),
            masque_metropoles: construire_masque_interieur(&metropoles),
            filtre: Arc::new(FiltreTerritoire::depuis_anneaux(&departement, &enclaves)),
            anneaux: departement,
            enclaves,
            metropoles,
        }
    }
}

/// Filtre provisoire, avant l'arrivée du contour : le rectangle de l'emprise du département.
fn filtre_de_l_emprise(departement: &Departement) -> Arc<FiltreTerritoire> {
    Arc::new(FiltreTerritoire::depuis_anneaux(
        &[departement.emprise.anneau()],
        &[],
    ))
}

pub struct Territoire {
    client: Arc<ClientWeb>,
    departement: &'static Departement,
    filtre: Arc<FiltreTerritoire>,
    contour: Option<Contour>,
    chargement: Option<Tache<Result<Contour, String>>>,
    prochain_essai: Instant,
    version: u64,
}

impl Territoire {
    pub fn new(client: Arc<ClientWeb>, departement: &'static Departement) -> Self {
        Self {
            client,
            departement,
            filtre: filtre_de_l_emprise(departement),
            contour: None,
            chargement: None,
            prochain_essai: Instant::now(),
            version: 0,
        }
    }

    /// Oublie le contour et le chargement en cours ; celui du nouveau département est demandé sans attendre.
    pub fn changer_departement(&mut self, departement: &'static Departement) {
        self.departement = departement;
        self.filtre = filtre_de_l_emprise(departement);
        self.contour = None;
        self.chargement = None;
        self.prochain_essai = Instant::now();
        self.version += 1;
    }

    /// Lance le chargement du contour, le relève, et le relance après un échec ; vrai quand un contour vient d'arriver.
    pub fn avancer(&mut self, contexte: &Context) -> bool {
        if let Some(tache) = &mut self.chargement
            && let Some(resultat) = tache.relever_l_issue()
        {
            self.chargement = None;
            match resultat {
                Ok(contour) => {
                    self.recevoir(contour);
                    return true;
                }
                Err(_) => self.prochain_essai = Instant::now() + DELAI_NOUVEL_ESSAI,
            }
        }
        if self.contour.is_some() || self.chargement.is_some() {
            return false;
        }
        let maintenant = Instant::now();
        if maintenant < self.prochain_essai {
            contexte.request_repaint_after(self.prochain_essai - maintenant);
            return false;
        }
        let client = Arc::clone(&self.client);
        let departement = self.departement;
        self.chargement = Some(Tache::lancer(contexte, move || {
            charger_limites(&client, departement).map(Contour::depuis_limites)
        }));
        false
    }

    fn recevoir(&mut self, contour: Contour) {
        self.filtre = Arc::clone(&contour.filtre);
        self.contour = Some(contour);
        self.version += 1;
    }

    pub fn contour(&self) -> Option<&Contour> {
        self.contour.as_ref()
    }

    pub fn filtre(&self) -> Arc<FiltreTerritoire> {
        Arc::clone(&self.filtre)
    }

    /// Change à chaque changement de département et à l'arrivée du contour.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Vrai si `position` est dans le département (d'après son emprise tant que le contour charge).
    pub fn contient(&self, position: LonLat) -> bool {
        self.filtre.contient_point(position)
    }

    /// Message affiché quand `quoi` (« Cette photo », « Ce point ») est hors du territoire.
    pub fn message_hors_territoire(&self, quoi: &str) -> String {
        format!(
            "{quoi} est hors du département choisi ({}). Changez de département dans l'onglet « Filtres ».",
            self.departement.nom
        )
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

    fn territoire() -> Territoire {
        let client = ClientWeb::new(
            services::Application {
                dossier_cache: "essai",
                agent: "essai",
            },
            None,
        );
        Territoire::new(Arc::new(client), Departement::cote_dor())
    }

    fn contour(departement: f64, enclaves: Vec<Vec<LonLat>>) -> Contour {
        Contour::depuis_limites(LimitesTerritoire {
            departement: vec![carre(4.5, 47.0, departement)],
            enclaves,
            metropoles: vec![carre(4.6, 47.1, 0.1)],
        })
    }

    const DANS_LE_CARRE: LonLat = LonLat {
        lon: 4.9,
        lat: 47.4,
    };
    /// Dans l'emprise de la Côte-d'Or, hors des carrés d'essai.
    const HORS_DU_CARRE: LonLat = LonLat {
        lon: 5.3,
        lat: 47.9,
    };
    const PARIS: LonLat = LonLat {
        lon: 2.35,
        lat: 48.85,
    };

    #[test]
    fn sans_contour_l_emprise_du_departement_decide() {
        let territoire = territoire();
        assert!(territoire.contient(HORS_DU_CARRE));
        assert!(!territoire.contient(PARIS));
    }

    #[test]
    fn avec_contour_le_contour_reel_decide() {
        let mut territoire = territoire();
        territoire.recevoir(contour(0.5, Vec::new()));
        assert!(territoire.contient(DANS_LE_CARRE));
        assert!(!territoire.contient(HORS_DU_CARRE));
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
    fn une_enclave_est_hors_du_territoire_et_voilee() {
        let mut territoire = territoire();
        territoire.recevoir(contour(0.5, vec![carre(4.85, 47.35, 0.1)]));
        assert!(!territoire.contient(DANS_LE_CARRE));
        let contour = territoire.contour().expect("contour");
        assert!(!contour.masque_enclaves.indices.is_empty());
    }

    #[test]
    fn la_metropole_n_est_que_visuelle() {
        let mut territoire = territoire();
        territoire.recevoir(contour(0.5, Vec::new()));
        // Un point dans la métropole reste accepté, et son masque existe.
        assert!(territoire.contient(LonLat {
            lon: 4.65,
            lat: 47.15
        }));
        let contour = territoire.contour().expect("contour");
        assert!(!contour.masque_metropoles.indices.is_empty());
    }

    #[test]
    fn changer_de_departement_revient_a_l_emprise_du_nouveau() {
        let mut territoire = territoire();
        territoire.recevoir(contour(0.5, Vec::new()));
        let version = territoire.version();
        territoire.changer_departement(Departement::trouver("75").expect("Paris"));
        assert!(territoire.version() > version);
        assert!(territoire.contour().is_none());
        assert!(territoire.contient(PARIS));
        assert!(!territoire.contient(DANS_LE_CARRE));
        assert!(
            territoire
                .message_hors_territoire("Ce point")
                .contains("(Paris)")
        );
    }
}
