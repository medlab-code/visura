// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Filaire Panoramax sur la carte : séquences (lignes, dès le zoom 6) et photos (points, dès le zoom 15), tirées des
//! tuiles vectorielles de l'API. Seules les tuiles visibles sont chargées, par quelques fils, en mémoire bornée.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{Color32, Context, Painter, Pos2, Rect, Shape, Stroke};
use geo::geodesie::LonLat;
use services::ClientWeb;
use services::mvt::{CoucheMvt, GeometrieMvt};
use services::panoramax::tuile_filaire;
use walkers::{Projector, lon_lat};

const FILS: usize = 4;
/// Tuiles gardées en mémoire, et tuiles demandées en attente au plus.
const TUILES_MAX: usize = 256;
const FILE_MAX: usize = 64;
/// Tuiles visibles demandées au plus pour une image (garde-fou si la fenêtre est très grande).
const VISIBLES_MAX: usize = 36;
/// Plus petit zoom où les séquences existent, et zoom de données maximal de l'API.
const ZOOM_MIN_LIGNES: f64 = 6.0;
const ZOOM_DONNEES_MAX: u8 = 15;
/// Zoom à partir duquel les photos (points) existent.
const ZOOM_MIN_POINTS: f64 = 15.0;
/// Attente avant de redemander une tuile qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(10);
/// Écart minimal, en points d'écran, entre deux sommets d'une ligne dessinée.
const PAS_DECIMATION: f32 = 1.5;
/// Orange du site `web-measures` (#ff6f00), à 45 % d'opacité.
const ORANGE: Color32 = Color32::from_rgba_premultiplied(115, 50, 0, 115);
const BLANC_TRANSPARENT: Color32 = Color32::from_rgba_premultiplied(115, 115, 115, 115);
const RAYON_POINT: f32 = 2.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CleTuile {
    z: u8,
    x: u32,
    y: u32,
}

#[derive(Default)]
struct Etat {
    /// `None` : demandée, pas encore arrivée.
    tuiles: HashMap<CleTuile, Option<Arc<Vec<CoucheMvt>>>>,
    arrivees: VecDeque<CleTuile>,
    attente: Vec<CleTuile>,
    echecs: HashMap<CleTuile, Instant>,
    /// Vrai si le dernier chargement a échoué.
    en_panne: bool,
    arret: bool,
}

impl Etat {
    /// Tuile arrivée, ou `None` en la mettant en attente de chargement.
    fn consulter(&mut self, cle: CleTuile) -> Option<Arc<Vec<CoucheMvt>>> {
        if let Some(entree) = self.tuiles.get(&cle) {
            return entree.clone();
        }
        if self
            .echecs
            .get(&cle)
            .is_some_and(|quand| quand.elapsed() < DELAI_NOUVEL_ESSAI)
        {
            return None;
        }
        self.tuiles.insert(cle, None);
        self.attente.push(cle);
        // File pleine : les plus anciennes demandes, devenues invisibles, sont abandonnées.
        while self.attente.len() > FILE_MAX {
            let ancienne = self.attente.remove(0);
            self.tuiles.remove(&ancienne);
        }
        None
    }

    /// Plus proche tuile déjà chargée, à un zoom inférieur, qui recouvre `cle`.
    fn remplacante(&self, cle: CleTuile) -> Option<Arc<Vec<CoucheMvt>>> {
        (1..=cle.z).find_map(|ecart| {
            let parente = CleTuile {
                z: cle.z - ecart,
                x: cle.x >> ecart,
                y: cle.y >> ecart,
            };
            self.tuiles.get(&parente)?.clone()
        })
    }

    fn ranger(&mut self, cle: CleTuile, resultat: Result<Vec<CoucheMvt>, String>) {
        self.en_panne = resultat.is_err();
        match resultat {
            Ok(couches) => {
                self.tuiles.insert(cle, Some(Arc::new(couches)));
                self.arrivees.push_back(cle);
                while self.arrivees.len() > TUILES_MAX {
                    if let Some(ancienne) = self.arrivees.pop_front() {
                        self.tuiles.remove(&ancienne);
                    }
                }
            }
            Err(_) => {
                self.tuiles.remove(&cle);
                self.echecs.insert(cle, Instant::now());
            }
        }
    }
}

struct Partage {
    etat: Mutex<Etat>,
    reveil: Condvar,
    client: Arc<ClientWeb>,
    contexte: Context,
}

fn verrouiller(etat: &Mutex<Etat>) -> MutexGuard<'_, Etat> {
    etat.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Partage {
    fn boucle(&self) {
        loop {
            let cle = {
                let mut etat = verrouiller(&self.etat);
                loop {
                    if etat.arret {
                        return;
                    }
                    // La demande la plus récente (la dernière arrivée) est celle de la vue courante.
                    if let Some(cle) = etat.attente.pop() {
                        break cle;
                    }
                    etat = self
                        .reveil
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let resultat = tuile_filaire(&self.client, cle.z, cle.x, cle.y);
            verrouiller(&self.etat).ranger(cle, resultat);
            self.contexte.request_repaint();
        }
    }
}

pub struct Filaire {
    partage: Arc<Partage>,
}

impl Drop for Filaire {
    fn drop(&mut self) {
        verrouiller(&self.partage.etat).arret = true;
        self.partage.reveil.notify_all();
    }
}

fn projeter(projector: &Projector, p: LonLat) -> Pos2 {
    projector.project(lon_lat(p.lon, p.lat)).to_pos2()
}

/// Largeur du trait d'une séquence : 0,6 au zoom 6, 1,5 au zoom 12, 3 au zoom 17 (comme sur `web-measures`).
fn largeur_trait(zoom: f64) -> f32 {
    let entre = |z0: f64, l0: f64, z1: f64, l1: f64| l0 + (zoom - z0) / (z1 - z0) * (l1 - l0);
    let largeur = if zoom < 12.0 {
        entre(6.0, 0.6, 12.0, 1.5)
    } else {
        entre(12.0, 1.5, 17.0, 3.0)
    };
    largeur.clamp(0.6, 3.0) as f32
}

/// Tuiles (z, x, y) qui recouvrent `zone`.
fn tuiles_visibles(projector: &Projector, zone: Rect, z: u8) -> Vec<CleTuile> {
    let nord_ouest = projector.unproject(zone.left_top().to_vec2());
    let sud_est = projector.unproject(zone.right_bottom().to_vec2());
    let n = f64::from(1u32 << z);
    let colonne = |lon: f64| ((lon + 180.0) / 360.0 * n).floor().clamp(0.0, n - 1.0) as u32;
    let ligne = |lat: f64| {
        let r = lat.clamp(-85.05, 85.05).to_radians();
        ((1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * n)
            .floor()
            .clamp(0.0, n - 1.0) as u32
    };
    let (x0, x1) = (colonne(nord_ouest.x()), colonne(sud_est.x()));
    let (y0, y1) = (ligne(nord_ouest.y()), ligne(sud_est.y()));
    let mut tuiles = Vec::new();
    for x in x0.min(x1)..=x0.max(x1) {
        for y in y0.min(y1)..=y0.max(y1) {
            tuiles.push(CleTuile { z, x, y });
        }
    }
    tuiles.truncate(VISIBLES_MAX);
    tuiles
}

/// Emprise d'une tuile à l'écran.
fn rect_tuile(projector: &Projector, cle: CleTuile) -> Rect {
    let n = f64::from(1u32 << cle.z);
    let coin = |x: u32, y: u32| {
        let lat = (std::f64::consts::PI * (1.0 - 2.0 * f64::from(y) / n))
            .sinh()
            .atan()
            .to_degrees();
        let lon = f64::from(x) / n * 360.0 - 180.0;
        projeter(projector, LonLat { lon, lat })
    };
    Rect::from_two_pos(coin(cle.x, cle.y), coin(cle.x + 1, cle.y + 1))
}

/// Ligne à l'écran, éclaircie ; `None` si elle ne touche pas `zone` ou s'il n'en reste pas deux sommets.
fn ligne_a_l_ecran(projector: &Projector, sommets: &[LonLat], zone: Rect) -> Option<Vec<Pos2>> {
    let mut points: Vec<Pos2> = Vec::with_capacity(sommets.len());
    let dernier = sommets.len().checked_sub(1)?;
    for (indice, &sommet) in sommets.iter().enumerate() {
        let position = projeter(projector, sommet);
        let assez_loin = points
            .last()
            .is_none_or(|precedent| precedent.distance(position) >= PAS_DECIMATION);
        if assez_loin || indice == dernier {
            points.push(position);
        }
    }
    let boite = Rect::from_points(&points);
    (points.len() >= 2 && boite.intersects(zone)).then_some(points)
}

impl Filaire {
    pub fn new(client: Arc<ClientWeb>, contexte: Context) -> Self {
        let partage = Arc::new(Partage {
            etat: Mutex::new(Etat::default()),
            reveil: Condvar::new(),
            client,
            contexte,
        });
        for _ in 0..FILS {
            let partage = Arc::clone(&partage);
            std::thread::spawn(move || partage.boucle());
        }
        Self { partage }
    }

    /// Vrai tant que des tuiles sont attendues.
    pub fn en_cours(&self) -> bool {
        verrouiller(&self.partage.etat)
            .tuiles
            .values()
            .any(Option::is_none)
    }

    /// Vrai si le serveur Panoramax n'a pas fourni la dernière tuile demandée.
    pub fn en_panne(&self) -> bool {
        verrouiller(&self.partage.etat).en_panne
    }

    /// Vide la mémoire (après le vidage du cache).
    pub fn reinitialiser(&self) {
        let mut etat = verrouiller(&self.partage.etat);
        etat.tuiles.retain(|_, entree| entree.is_none());
        etat.arrivees.clear();
        etat.echecs.clear();
    }

    /// Dessine ce qui est visible dans `zone` au zoom `zoom` de la carte. Une tuile qui manque est remplacée par la partie
    /// correspondante d'une tuile moins détaillée déjà chargée.
    pub fn dessiner(&self, peintre: &Painter, projector: &Projector, zone: Rect, zoom: f64) {
        if zoom < ZOOM_MIN_LIGNES {
            return;
        }
        let z = (zoom.floor() as u8).min(ZOOM_DONNEES_MAX);
        let paquets: Vec<(Painter, Arc<Vec<CoucheMvt>>)> = {
            let mut etat = verrouiller(&self.partage.etat);
            let prets = tuiles_visibles(projector, zone, z)
                .into_iter()
                .filter_map(|cle| match etat.consulter(cle) {
                    Some(couches) => Some((peintre.clone(), couches)),
                    None => {
                        let cadre = rect_tuile(projector, cle).intersect(peintre.clip_rect());
                        Some((peintre.with_clip_rect(cadre), etat.remplacante(cle)?))
                    }
                })
                .collect();
            drop(etat);
            self.partage.reveil.notify_all();
            prets
        };
        let zone_utile = zone.expand(20.0);
        let trait_sequence = Stroke::new(largeur_trait(zoom), ORANGE);
        for (peintre, couche) in paquets
            .iter()
            .flat_map(|(peintre, couches)| couches.iter().map(move |couche| (peintre, couche)))
        {
            for entite in &couche.entites {
                match (couche.nom.as_str(), &entite.geometrie) {
                    ("sequences", GeometrieMvt::Lignes(lignes)) => {
                        for ligne in lignes {
                            if let Some(points) = ligne_a_l_ecran(projector, ligne, zone_utile) {
                                peintre.add(Shape::line(points, trait_sequence));
                            }
                        }
                    }
                    ("pictures", GeometrieMvt::Points(points)) if zoom >= ZOOM_MIN_POINTS => {
                        for &point in points {
                            let centre = projeter(projector, point);
                            if zone_utile.contains(centre) {
                                peintre.circle(
                                    centre,
                                    RAYON_POINT,
                                    ORANGE,
                                    Stroke::new(0.7, BLANC_TRANSPARENT),
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cle(x: u32) -> CleTuile {
        CleTuile { z: 15, x, y: 0 }
    }

    #[test]
    fn une_tuile_est_demandee_une_seule_fois_puis_rendue() {
        let mut etat = Etat::default();
        assert!(etat.consulter(cle(1)).is_none());
        assert!(etat.consulter(cle(1)).is_none());
        assert_eq!(etat.attente, vec![cle(1)]);
        etat.attente.clear();
        etat.ranger(cle(1), Ok(vec![]));
        assert!(etat.consulter(cle(1)).is_some());
        assert!(etat.attente.is_empty());
    }

    #[test]
    fn une_tuile_en_echec_n_est_pas_redemandee_tout_de_suite() {
        let mut etat = Etat::default();
        etat.consulter(cle(2));
        etat.attente.clear();
        etat.ranger(cle(2), Err("panne".to_owned()));
        assert!(etat.consulter(cle(2)).is_none());
        assert!(
            etat.attente.is_empty(),
            "pas de nouvelle demande avant le délai"
        );
        etat.echecs
            .insert(cle(2), Instant::now() - DELAI_NOUVEL_ESSAI);
        assert!(etat.consulter(cle(2)).is_none());
        assert_eq!(etat.attente, vec![cle(2)], "redemandée après le délai");
    }

    #[test]
    fn une_tuile_en_echec_est_remplacee_par_sa_parente_chargee() {
        let mut etat = Etat::default();
        let parente = CleTuile { z: 13, x: 1, y: 0 };
        etat.ranger(parente, Ok(vec![]));
        assert!(!etat.en_panne);
        etat.consulter(cle(5));
        etat.ranger(cle(5), Err("panne".to_owned()));
        assert!(etat.en_panne);
        assert!(etat.remplacante(cle(5)).is_some(), "5 >> 2 = 1");
        assert!(etat.remplacante(cle(9)).is_none(), "9 >> 2 = 2");
    }

    #[test]
    fn la_memoire_est_bornee() {
        let mut etat = Etat::default();
        for x in 0..(TUILES_MAX + 10) as u32 {
            etat.ranger(cle(x), Ok(vec![]));
        }
        assert_eq!(etat.tuiles.len(), TUILES_MAX);
        assert!(
            etat.consulter(cle(0)).is_none(),
            "la plus ancienne est partie"
        );
        let dernier = (TUILES_MAX + 9) as u32;
        assert!(etat.consulter(cle(dernier)).is_some());
    }

    #[test]
    fn la_file_d_attente_est_bornee_et_garde_les_plus_recentes() {
        let mut etat = Etat::default();
        for x in 0..(FILE_MAX + 5) as u32 {
            etat.consulter(cle(x));
        }
        assert_eq!(etat.attente.len(), FILE_MAX);
        assert_eq!(etat.attente.last(), Some(&cle((FILE_MAX + 4) as u32)));
        assert!(!etat.tuiles.contains_key(&cle(0)));
    }

    #[test]
    fn largeur_du_trait_comme_sur_le_site() {
        assert!((largeur_trait(6.0) - 0.6).abs() < 1e-6);
        assert!((largeur_trait(12.0) - 1.5).abs() < 1e-6);
        assert!((largeur_trait(17.0) - 3.0).abs() < 1e-6);
        assert!((largeur_trait(19.0) - 3.0).abs() < 1e-6);
        assert!(largeur_trait(9.0) > 0.6 && largeur_trait(9.0) < 1.5);
    }
}
