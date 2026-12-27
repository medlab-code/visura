// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Filaire Panoramax sur la carte : séquences (lignes, dès le zoom 6) et photos (points, dès le zoom 15), tirées des
//! tuiles vectorielles de l'API.

use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui::epaint::CircleShape;
use eframe::egui::{Color32, Context, Rect, Shape, Stroke};
use interface::masque::FiltreTerritoire;
use services::ClientWeb;
use services::panoramax::ApiPanoramax;
use walkers::Projector;

use crate::carte::couches_fixes::FormesDecoupees;
use crate::carte::trace_filaire::TraceTuile;
use crate::carte::tuiles_vectorielles::{COTE_TUILE, Cadrage, CleTuile, ReserveTuiles};
use crate::filtres::FiltrePhotos;

/// Plus petit zoom où les séquences existent, et zoom de données maximal de l'API.
const ZOOM_MIN_LIGNES: f64 = 6.0;
const ZOOM_DONNEES_MAX: u8 = 15;
/// Zoom à partir duquel les photos (points) existent.
pub const ZOOM_MIN_POINTS: f64 = 15.0;
/// Deux photos plus proches que cela, en points d'écran, ne donnent qu'un point.
const ECART_POINTS: f32 = 2.0;
/// Orange du site `web-measures` (#ff6f00), à 45 % d'opacité.
const ORANGE: Color32 = Color32::from_rgba_premultiplied(115, 50, 0, 115);
const BLANC_TRANSPARENT: Color32 = Color32::from_rgba_premultiplied(115, 115, 115, 115);
const RAYON_POINT: f32 = 2.5;

pub struct Filaire {
    tuiles: ReserveTuiles<TraceTuile>,
    client: Arc<ClientWeb>,
    api: ApiPanoramax,
    filtre: FiltrePhotos,
}

/// Télécharge une tuile de l'instance `api` et prépare son tracé, réduit à ce que `filtre` accepte.
fn chargeur(
    client: Arc<ClientWeb>,
    api: ApiPanoramax,
    filtre: FiltrePhotos,
) -> impl Fn(CleTuile) -> Result<TraceTuile, String> + Send + Sync + 'static {
    move |cle| {
        let couches = api.tuile_filaire(&client, cle.z, cle.x, cle.y)?;
        let pas = pas_de_simplification(cle.z);
        Ok(TraceTuile::preparer(&couches, pas, &filtre))
    }
}

/// Zoom des tuiles à charger pour le zoom de la carte ; `None` si le filaire n'est pas encore visible.
fn zoom_des_tuiles(zoom: f64) -> Option<u8> {
    (zoom >= ZOOM_MIN_LIGNES).then(|| (zoom.floor() as u8).min(ZOOM_DONNEES_MAX))
}

/// Pas de simplification du tracé d'une tuile, en coordonnées Mercator : 1,5 point d'écran au zoom de la tuile. Les tuiles du zoom de données maximal, agrandies au-delà, gardent tous leurs sommets.
fn pas_de_simplification(z: u8) -> Option<f64> {
    (z < ZOOM_DONNEES_MAX).then(|| 1.5 / (COTE_TUILE * f64::from(1u32 << z)))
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

impl Filaire {
    pub fn new(
        client: Arc<ClientWeb>,
        contexte: Context,
        api: ApiPanoramax,
        filtre: FiltrePhotos,
    ) -> Self {
        let charger = chargeur(Arc::clone(&client), api.clone(), filtre.clone());
        Self {
            tuiles: ReserveTuiles::new(contexte, charger),
            client,
            api,
            filtre,
        }
    }

    /// Vrai tant que des tuiles sont attendues.
    pub fn en_cours(&self) -> bool {
        self.tuiles.en_cours()
    }

    /// Vrai si le serveur Panoramax n'a pas fourni la dernière tuile demandée.
    pub fn en_panne(&self) -> bool {
        self.tuiles.en_panne()
    }

    /// Vide la mémoire (après le vidage du cache).
    pub fn reinitialiser(&self) {
        self.tuiles.reinitialiser();
    }

    /// Ne demande plus que les tuiles qui touchent le territoire.
    pub fn limiter_a(&self, territoire: Arc<FiltreTerritoire>) {
        self.tuiles.limiter_a(territoire);
    }

    /// Change l'instance Panoramax ou le filtre des tuiles.
    pub fn reconfigurer(&mut self, api: ApiPanoramax, filtre: FiltrePhotos) {
        if self.api == api && self.filtre == filtre {
            return;
        }
        let charger = chargeur(Arc::clone(&self.client), api.clone(), filtre.clone());
        self.tuiles.changer_de_source(charger);
        self.api = api;
        self.filtre = filtre;
    }

    /// Version de ce qui est dessiné : change quand une tuile arrive ou échoue, et à la remise à zéro.
    pub fn version(&self) -> u64 {
        self.tuiles.version()
    }

    /// Demande les tuiles visibles qui manquent : à appeler à chaque image.
    pub fn demander_visibles(&self, projector: &Projector, zone: Rect, zoom: f64) {
        self.tuiles
            .demander_visibles(projector, zone, zoom_des_tuiles(zoom));
    }

    /// Formes de ce qui est visible dans `zone` au zoom `zoom` de la carte, par rectangle de découpe (`decoupe` : celui du
    /// peintre de la carte). Une tuile qui manque est remplacée par la partie correspondante d'une tuile moins détaillée
    /// déjà chargée.
    pub fn formes(
        &self,
        projector: &Projector,
        zone: Rect,
        decoupe: Rect,
        zoom: f64,
    ) -> Vec<FormesDecoupees> {
        let Some(z) = zoom_des_tuiles(zoom) else {
            return Vec::new();
        };
        let cadrage = Cadrage::new(projector, zone, zoom);
        let traces: Vec<(Rect, Arc<TraceTuile>)> = self
            .tuiles
            .visibles(projector, &cadrage, zone, z)
            .into_iter()
            .map(|tuile| {
                let cadre = if tuile.emprise_du_contenu != tuile.emprise {
                    tuile.emprise.intersect(decoupe)
                } else {
                    decoupe
                };
                (cadre, tuile.contenu)
            })
            .collect();
        let trait_sequence = Stroke::new(largeur_trait(zoom), ORANGE);
        let mut groupes: Vec<FormesDecoupees> = traces
            .iter()
            .map(|(cadre, trace)| FormesDecoupees {
                decoupe: *cadre,
                formes: formes_lignes(*cadre, &cadrage, trace, trait_sequence),
            })
            .collect();
        if zoom >= ZOOM_MIN_POINTS {
            groupes.push(FormesDecoupees {
                decoupe,
                formes: formes_photos(&cadrage, &traces, zone.expand(RAYON_POINT)),
            });
        }
        groupes
    }
}

/// Lignes d'une tuile qui touchent le rectangle de découpe `decoupe`.
fn formes_lignes(
    decoupe: Rect,
    cadrage: &Cadrage,
    trace: &TraceTuile,
    trait_ligne: Stroke,
) -> Vec<Shape> {
    let cadre = decoupe.expand(trait_ligne.width);
    trace
        .lignes
        .iter()
        .filter(|ligne| {
            Rect::from_min_max(cadrage.placer(ligne.min), cadrage.placer(ligne.max))
                .intersects(cadre)
        })
        .map(|ligne| {
            let points = ligne.sommets.iter().map(|&p| cadrage.placer(p)).collect();
            Shape::line(points, trait_ligne)
        })
        .collect()
}

/// Points des photos ; ceux qui se superposent à l'écran ne sont dessinés qu'une fois.
fn formes_photos(cadrage: &Cadrage, traces: &[(Rect, Arc<TraceTuile>)], zone: Rect) -> Vec<Shape> {
    let mut occupees = HashSet::new();
    let mut formes = Vec::new();
    for &photo in traces.iter().flat_map(|(_, trace)| &trace.photos) {
        let centre = cadrage.placer(photo);
        if !zone.contains(centre) {
            continue;
        }
        let case = (
            (centre.x / ECART_POINTS) as i32,
            (centre.y / ECART_POINTS) as i32,
        );
        if occupees.insert(case) {
            formes.push(Shape::Circle(CircleShape {
                center: centre,
                radius: RAYON_POINT,
                fill: ORANGE,
                stroke: Stroke::new(0.7, BLANC_TRANSPARENT),
            }));
        }
    }
    formes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn largeur_du_trait_comme_sur_le_site() {
        assert!((largeur_trait(6.0) - 0.6).abs() < 1e-6);
        assert!((largeur_trait(12.0) - 1.5).abs() < 1e-6);
        assert!((largeur_trait(17.0) - 3.0).abs() < 1e-6);
        assert!((largeur_trait(19.0) - 3.0).abs() < 1e-6);
        assert!(largeur_trait(9.0) > 0.6 && largeur_trait(9.0) < 1.5);
    }
}
