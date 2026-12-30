// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relief le long de la route, lu une fois par photo en tâche de fond : les photos de la séquence autour d'elle donnent
//! le trajet, puis une seule requête d'altimétrie donne les altitudes du couloir.

use std::collections::HashMap;
use std::sync::Arc;

use coeur::dessus::incertitude::instant_iso;
use coeur::simulation::couloir::{Couloir, Trajet};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use services::ClientWeb;
use services::altimetrie::{self, ResultatAltimetrie, SourceAltimetrie};
use services::panoramax::{self, Photo};

/// Rayon (m) de la recherche des photos de la séquence : la portée du couloir et une marge.
const RAYON: f64 = 130.0;
/// Nombre de photos demandées au plus.
const LIMITE: usize = 200;

/// Pourquoi le sol reste plat.
#[derive(Clone, Debug, PartialEq)]
pub enum SansCouloir {
    /// La photo n'a pas de séquence, ou pas de voisine qui donne un trajet.
    SansSequence,
    /// Le relief n'est pas entièrement du LiDAR HD.
    PasDeLidarHd,
    /// Un service n'a pas répondu : la lecture peut être relancée.
    Service(String),
}

impl SansCouloir {
    pub fn texte(&self) -> String {
        match self {
            Self::SansSequence => {
                "Sol plat : pas de séquence de photos pour suivre la route".to_owned()
            }
            Self::PasDeLidarHd => "Sol plat : le relief n'est pas en LiDAR HD ici".to_owned(),
            Self::Service(erreur) => format!("Sol plat : le service n'a pas répondu ({erreur})"),
        }
    }

    pub fn peut_reessayer(&self) -> bool {
        matches!(self, Self::Service(_))
    }
}

pub type Issue = Result<Arc<Couloir>, SansCouloir>;

enum Lecture {
    EnCours(Tache<Issue>),
    Finie(Issue),
}

/// Les lectures de la session, par photo.
#[derive(Default)]
pub struct Lectures(HashMap<String, Lecture>);

impl Lectures {
    pub fn lancer_si_absente(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        fiche: &Photo,
    ) {
        self.0.entry(fiche.id.clone()).or_insert_with(|| {
            let (client, fiche) = (Arc::clone(client), fiche.clone());
            Lecture::EnCours(Tache::lancer(contexte, move || lire(&client, &fiche)))
        });
    }

    /// Range les lectures finies.
    pub fn relever(&mut self) {
        for lecture in self.0.values_mut() {
            let Lecture::EnCours(tache) = lecture else {
                continue;
            };
            if let Some(issue) = tache.relever() {
                *lecture = Lecture::Finie(issue);
            } else if !tache.en_cours() {
                let interrompue = "lecture interrompue".to_owned();
                *lecture = Lecture::Finie(Err(SansCouloir::Service(interrompue)));
            }
        }
    }

    /// `None` : pas lancée, ou en cours.
    pub fn issue(&self, photo: &str) -> Option<&Issue> {
        match self.0.get(photo)? {
            Lecture::Finie(issue) => Some(issue),
            Lecture::EnCours(_) => None,
        }
    }

    pub fn oublier(&mut self, photo: &str) {
        self.0.remove(photo);
    }

    #[cfg(test)]
    pub fn noter(&mut self, photo: &str, issue: Issue) {
        self.0.insert(photo.to_owned(), Lecture::Finie(issue));
    }
}

fn lire(client: &ClientWeb, fiche: &Photo) -> Issue {
    lire_avec(
        fiche,
        |sequence| panoramax::photos_autour(client, fiche.position, RAYON, Some(sequence), LIMITE),
        |points| {
            altimetrie::altitudes_sol(client, &[points])?
                .into_iter()
                .next()
                .ok_or_else(|| "aucune altitude lue".to_owned())
        },
    )
}

/// [`lire`] avec ses deux lectures : les photos de la séquence, puis le sol sous des points.
fn lire_avec(
    fiche: &Photo,
    lire_photos: impl FnOnce(&str) -> Result<Vec<Photo>, String>,
    lire_sol: impl FnOnce(Vec<LonLat>) -> Result<ResultatAltimetrie, String>,
) -> Issue {
    let sequence = fiche.sequence.as_deref().ok_or(SansCouloir::SansSequence)?;
    let photos = lire_photos(sequence).map_err(SansCouloir::Service)?;
    let (positions, indice) = ranger(photos, fiche);
    let trajet = Trajet::nouveau(&positions, indice).ok_or(SansCouloir::SansSequence)?;
    let lu = lire_sol(trajet.points_de_lecture()).map_err(SansCouloir::Service)?;
    decider(trajet, &lu)
}

/// Positions des photos dans l'ordre de prise de vue, et rang de la photo affichée, ajoutée si elle manque.
fn ranger(mut photos: Vec<Photo>, fiche: &Photo) -> (Vec<LonLat>, usize) {
    // La fiche affichée fait foi : sa position est celle de la pose.
    photos.retain(|photo| photo.id != fiche.id);
    photos.push(fiche.clone());
    let instant = |photo: &Photo| photo.date.as_deref().and_then(instant_iso);
    photos.sort_by(|a, b| {
        let (a, b) = (instant(a), instant(b));
        a.unwrap_or(f64::MAX).total_cmp(&b.unwrap_or(f64::MAX))
    });
    let indice = photos
        .iter()
        .position(|photo| photo.id == fiche.id)
        .unwrap_or(0);
    (photos.iter().map(|photo| photo.position).collect(), indice)
}

/// Le couloir seulement avec un relief entièrement du LiDAR HD.
fn decider(trajet: Trajet, lu: &ResultatAltimetrie) -> Issue {
    if lu.source != Some(SourceAltimetrie::LidarHd) {
        return Err(SansCouloir::PasDeLidarHd);
    }
    Couloir::depuis_lecture(trajet, &lu.altitudes_m)
        .map(Arc::new)
        .ok_or(SansCouloir::PasDeLidarHd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesures::mesure_largeur::essais::fiche;

    fn photo(id: &str, nord: f64, seconde: &str) -> Photo {
        Photo {
            sequence: Some("sequence".to_owned()),
            date: Some(format!("2025-06-12T10:42:{seconde}+02:00")),
            ..fiche(id, nord)
        }
    }

    fn voisines() -> Vec<Photo> {
        vec![
            photo("c", 10.0, "10.900"),
            photo("a", -10.0, "09"),
            photo("d", 20.0, "11"),
        ]
    }

    fn sol(
        source: SourceAltimetrie,
    ) -> impl FnOnce(Vec<LonLat>) -> Result<ResultatAltimetrie, String> {
        move |points| {
            Ok(ResultatAltimetrie {
                source: Some(source),
                altitudes_m: vec![Some(300.0); points.len()],
            })
        }
    }

    #[test]
    fn les_photos_sont_rangees_par_date_avec_la_photo_affichee() {
        let affichee = photo("b", 0.0, "10.200");
        let (positions, indice) = ranger(voisines(), &affichee);
        let attendu = [("a", -10.0), ("b", 0.0), ("c", 10.0), ("d", 20.0)]
            .map(|(id, nord)| fiche(id, nord).position);
        assert_eq!((positions, indice), (attendu.to_vec(), 1));
    }

    #[test]
    fn le_lidar_hd_donne_un_couloir_le_rge_alti_non() {
        let affichee = photo("b", 0.0, "10.200");
        let lu = lire_avec(
            &affichee,
            |_| Ok(voisines()),
            sol(SourceAltimetrie::LidarHd),
        );
        assert!(lu.expect("couloir").portee_avant() > 15.0);
        let lu = lire_avec(
            &affichee,
            |_| Ok(voisines()),
            sol(SourceAltimetrie::RgeAlti),
        );
        assert_eq!(lu, Err(SansCouloir::PasDeLidarHd));
    }

    #[test]
    fn sans_sequence_ou_sans_voisine_le_sol_est_plat() {
        let seule = Photo {
            sequence: None,
            ..photo("b", 0.0, "10")
        };
        let lu = lire_avec(
            &seule,
            |_| panic!("pas de recherche"),
            sol(SourceAltimetrie::LidarHd),
        );
        assert_eq!(lu, Err(SansCouloir::SansSequence));
        let lu = lire_avec(
            &photo("b", 0.0, "10"),
            |_| Ok(Vec::new()),
            sol(SourceAltimetrie::LidarHd),
        );
        assert_eq!(lu, Err(SansCouloir::SansSequence));
    }

    #[test]
    fn un_service_muet_se_relance() {
        let lu = lire_avec(
            &photo("b", 0.0, "10"),
            |_| Err("délai".to_owned()),
            sol(SourceAltimetrie::LidarHd),
        );
        assert!(lu.expect_err("échec").peut_reessayer());
    }
}
