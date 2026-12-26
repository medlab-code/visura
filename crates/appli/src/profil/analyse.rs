// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Analyse fine du nuage LiDAR HD sous une photo, en tâche de fond : dalles trouvées par le service
//! de l'IGN, blocs lus par plages HTTP, puis calcul de l'analyse fine (portage de `web-measures`,
//! `src/nuage.js`, fonction `fine`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use coeur::profil::{
    AnalyseFine, CLASSES_NUAGE, Cote, Demande, Lecture, ParCote, analyser as analyser_le_nuage,
    etendue_de_lecture,
};
use coeur::repere::vers_geographique;
use geo::geodesie::wgs84_vers_lambert93;
use interface::theme;
use services::ClientWeb;
use services::nuage::{self, Bande, Dalle, Noeud, PointNuage, Suivi};
use services::panoramax::Photo;

use super::coupe::Coupe;

/// Demi-côté de la zone où les dalles sont cherchées (degrés) : la bande du travers tient dedans,
/// même au bord d'une dalle.
const DEMI_DALLES: f64 = 0.0005;

/// Ce que l'analyse a coûté au réseau.
#[derive(Clone, Copy, Debug)]
pub struct Bilan {
    pub requetes: usize,
    pub octets: usize,
    pub secondes: f64,
}

/// Où en est l'analyse, lu par l'interface pendant le calcul.
#[derive(Clone, Debug)]
pub struct Avancement {
    pub texte: String,
    /// Avancement de 0 à 1 quand la suite est connue, `None` sinon.
    pub part: Option<f32>,
}

/// Partage de l'avancement entre la tâche de fond et l'interface.
pub type AvancementPartage = Arc<Mutex<Option<Avancement>>>;

/// Lit le nuage autour du travers de la photo puis calcule l'analyse fine. `coupe0` : le travers
/// calculé de la photo, ses bords et son séparateur bornant ce que l'analyse y cherche.
pub fn analyser(
    client: &ClientWeb,
    photo: &Photo,
    lecture: &Lecture,
    coupe0: &Coupe,
    avancement: &AvancementPartage,
) -> Result<(AnalyseFine, Bilan), String> {
    let debut = Instant::now();
    let dire = |texte: String, part: Option<f32>| {
        *avancement.lock().unwrap_or_else(|e| e.into_inner()) = Some(Avancement { texte, part });
    };
    dire("Recherche des dalles du nuage LiDAR HD".to_owned(), None);
    let meta = nuage::dalles_autour(client, photo.position, DEMI_DALLES)?;
    if meta.is_empty() {
        return Err("Pas de nuage LiDAR HD ici".to_owned());
    }
    // Origine du travers et direction vers la droite, en Lambert 93 : le repère du nuage.
    let demi = lecture
        .travers
        .iter()
        .find(|t| t.le_long == 0.0 && t.cote == Cote::Droit)
        .ok_or("le travers de la photo n'est pas lu")?;
    let l93 = wgs84_vers_lambert93(vers_geographique(demi.origine, photo.position));
    let origine = [l93.x, l93.y];
    let vers_droite = [demi.vers.est, demi.vers.nord];
    let (boite, demi_travers, demi_le_long) = etendue_de_lecture(origine);
    let bande = Bande {
        centre: origine,
        vers: vers_droite,
        demi_travers,
        demi_le_long,
    };
    // Compte du réseau : la requête des dalles, puis celles des plages.
    let requetes = AtomicUsize::new(1);
    let octets = AtomicUsize::new(0);
    let suivi: Suivi = &|plus_de_requetes, plus_d_octets| {
        requetes.fetch_add(plus_de_requetes, Ordering::Relaxed);
        octets.fetch_add(plus_d_octets, Ordering::Relaxed);
    };
    // Blocs à lire, dalle par dalle : les deux niveaux les plus fins de la hiérarchie y portent
    // l'essentiel des points (shortcut du site, essai du 2026-10-27).
    let mut dalles: Vec<Dalle> = Vec::new();
    let mut blocs: Vec<(usize, Noeud)> = Vec::new();
    for url in &meta {
        let dalle = nuage::ouvrir(client, url, suivi)?;
        let noeuds = nuage::noeuds_dans(client, &dalle, boite, Some(bande), suivi)?;
        let Some(la_plus_fine) = noeuds.iter().map(|n| n.profondeur).max() else {
            continue;
        };
        let rang = dalles.len();
        blocs.extend(
            noeuds
                .into_iter()
                .filter(|n| n.profondeur >= la_plus_fine.saturating_sub(1))
                .map(|n| (rang, n)),
        );
        dalles.push(dalle);
    }
    if blocs.is_empty() {
        return Err("Pas de nuage LiDAR HD ici".to_owned());
    }
    // Les blocs les plus fins d'abord : la lecture progressive montre vite l'essentiel.
    blocs.sort_by_key(|b| std::cmp::Reverse(b.1.profondeur));
    let mut points: Vec<PointNuage> = Vec::new();
    for (fait, (rang, noeud)) in blocs.iter().enumerate() {
        dire(
            format!(
                "Lecture du nuage LiDAR HD {} % ({} Mo)",
                (100.0 * fait as f64 / blocs.len() as f64).round(),
                theme::nombre(octets.load(Ordering::Relaxed) as f64 / 1e6, 1)
            ),
            Some(fait as f32 / blocs.len() as f32),
        );
        points.extend(nuage::lire_points(
            client,
            &dalles[*rang],
            noeud,
            &CLASSES_NUAGE,
            suivi,
        )?);
    }
    dire("Lecture du nuage LiDAR HD 100 %".to_owned(), Some(1.0));
    let demande = Demande {
        points: &points,
        origine,
        vers_droite,
        origine_photo: lecture.origine,
        separateur: coupe0.separateur.map(|s| (s.debut, s.fin)),
        bords: ParCote {
            gauche: coupe0.bords.gauche.map(|b| b.distance),
            droit: coupe0.bords.droit.map(|b| b.distance),
        },
        tablier: coupe0.tablier,
    };
    let fine = analyser_le_nuage(&demande)?;
    let bilan = Bilan {
        requetes: requetes.load(Ordering::Relaxed),
        octets: octets.load(Ordering::Relaxed),
        secondes: debut.elapsed().as_secs_f64(),
    };
    Ok((fine, bilan))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'analyse fine d'une photo réelle : séparateur, lignes blanches et végétation portés du site,
    /// à comparer à son affichage pour la même photo.
    #[test]
    #[ignore = "réseau : dalles et nuage LiDAR HD de la Géoplateforme"]
    fn l_analyse_fine_d_une_photo_reelle_trouve_son_enrobe() {
        use crate::profil::lecture::lire;
        use crate::profil::preferences::Preferences;
        use coeur::profil::calculer;
        let application = services::Application {
            dossier_cache: "visura",
            agent: "Visura/essais",
        };
        let (client, _) = ClientWeb::avec_cache_defaut(application);
        let photo =
            services::panoramax::photo_par_id(&client, "7af95369-e007-4f15-b189-a908a82a78c7")
                .expect("fiche de la photo");
        let releve =
            lire(&client, photo, None, false).unwrap_or_else(|echec| panic!("{}", echec.raison));
        let profil = calculer(
            &releve.lecture,
            &releve.terrain,
            &Preferences::default().reglages(),
            &releve.route,
            &releve.eau,
            releve.pont(),
        )
        .expect("profil complet");
        let coupe0 = Coupe::du_profil(&profil, 0.0).expect("travers de la photo");
        let avancement: AvancementPartage = Arc::default();
        let (fine, bilan) = analyser(
            &client,
            &releve.photo,
            &releve.lecture,
            &coupe0,
            &avancement,
        )
        .expect("analyse");
        eprintln!(
            "analyse : {} points du sol, référence d'enrobé {:.0}, {} lignes blanches, {} bandes d'herbe, \
             séparateur {:?}, {} cases de végétation, {} cases d'eau, {} requêtes, {:.1} Mo, {:.0} s",
            fine.points_sol,
            fine.reference,
            fine.lignes.len(),
            fine.herbe.len(),
            fine.separateur,
            fine.vegetation.len(),
            fine.eau.len(),
            bilan.requetes,
            bilan.octets as f64 / 1e6,
            bilan.secondes
        );
        assert!(fine.points_sol > 100, "des points du sol sont lus");
        assert!(fine.reference > 0.0);
        assert!(
            !fine.vegetation.is_empty(),
            "de la végétation borde la route"
        );
    }
}
