// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Emprise à l'écran de ce que l'application dessine de plus important sur la carte (dans Trajecta : la section étudiée,
//! ses panneaux et ses noms), pour ne pas dessiner dessous les couches d'« Orthophoto + ». Vide si l'application n'en a pas
//! besoin. Recalculée à chaque image : elle reste légère.

use std::collections::HashMap;

use eframe::egui::{Pos2, Rect, Vec2};

/// Écart maximal entre deux disques posés le long d'un trait.
const PAS_DISQUES: f32 = 4.0;
/// Écart minimal entre deux disques : plus serrés, ils n'apportent rien.
const ECART_MINIMAL: f32 = 2.0;
/// Écart entre deux points examinés le long d'une ligne qui traverse l'emprise.
const PAS_ECHANTILLON: f32 = 2.0;
/// Marge autour de la zone visible : au-delà, un trait n'est pas retenu.
const MARGE_ZONE: f32 = 60.0;
/// Côté des cases de la grille qui range les disques.
const COTE_CASE: f32 = 32.0;

/// Zone de l'écran à laisser libre : des disques le long d'un tracé et des cadres.
pub struct EmpriseLibre {
    /// Zone visible élargie ; hors d'elle, rien n'est retenu.
    zone: Rect,
    disques: Vec<(Pos2, f32)>,
    /// Indices des disques par case de la grille, d'après leur centre.
    cases: HashMap<(i32, i32), Vec<usize>>,
    rayon_max: f32,
    cadres: Vec<Rect>,
    /// Boîte englobante de l'ensemble ; `None` tant que l'emprise est vide.
    boite: Option<Rect>,
}

fn case(p: Pos2) -> (i32, i32) {
    (
        (p.x / COTE_CASE).floor() as i32,
        (p.y / COTE_CASE).floor() as i32,
    )
}

/// Emprise vide : sa zone visible est vide, rien n'y est retenu.
impl Default for EmpriseLibre {
    fn default() -> Self {
        Self {
            zone: Rect::NOTHING,
            disques: Vec::new(),
            cases: HashMap::new(),
            rayon_max: 0.0,
            cadres: Vec::new(),
            boite: None,
        }
    }
}

impl EmpriseLibre {
    /// Emprise vide, qui ne retient que ce qui touche la zone visible `zone`.
    pub fn pour_zone(zone: Rect) -> Self {
        Self {
            zone: zone.expand(MARGE_ZONE),
            ..Self::default()
        }
    }

    fn agrandir_boite(&mut self, rect: Rect) {
        self.boite = Some(self.boite.map_or(rect, |boite| boite.union(rect)));
    }

    fn ajouter_disque(&mut self, centre: Pos2, rayon: f32) {
        self.cases
            .entry(case(centre))
            .or_default()
            .push(self.disques.len());
        self.disques.push((centre, rayon));
        self.rayon_max = self.rayon_max.max(rayon);
        self.agrandir_boite(Rect::from_center_size(centre, Vec2::splat(2.0 * rayon)));
    }

    /// Ajoute un trait de `a` à `b`, de demi-largeur `demi_largeur`.
    pub fn ajouter_trait(&mut self, a: Pos2, b: Pos2, demi_largeur: f32) {
        let Some((debut, fin)) = part_dans(a, b, self.zone.expand(demi_largeur)) else {
            return;
        };
        let pas = (a.distance(b) / PAS_DISQUES).ceil().max(1.0) as u32;
        for i in rangs(debut, fin, pas) {
            let centre = a.lerp(b, i as f32 / pas as f32);
            let trop_pres = self
                .disques
                .last()
                .is_some_and(|(dernier, _)| dernier.distance(centre) < ECART_MINIMAL);
            if !trop_pres {
                self.ajouter_disque(centre, demi_largeur);
            }
        }
    }

    pub fn ajouter_cadre(&mut self, cadre: Rect) {
        if cadre.intersects(self.zone) {
            self.cadres.push(cadre);
            self.agrandir_boite(cadre);
        }
    }

    /// Vrai si `point` est sous le tracé ou sous un cadre.
    pub fn recouvre(&self, point: Pos2) -> bool {
        self.boite.is_some_and(|boite| boite.contains(point))
            && (self.cadres.iter().any(|cadre| cadre.contains(point))
                || self
                    .disques_proches(Rect::from_center_size(point, Vec2::ZERO))
                    .any(|(centre, rayon)| centre.distance_sq(point) < rayon * rayon))
    }

    /// Vrai si `rect` touche le tracé ou un cadre.
    pub fn touche(&self, rect: Rect) -> bool {
        self.boite.is_some_and(|boite| boite.intersects(rect))
            && (self.cadres.iter().any(|cadre| cadre.intersects(rect))
                || self
                    .disques_proches(rect)
                    .any(|(centre, rayon)| rect.distance_sq_to_pos(centre) < rayon * rayon))
    }

    /// Disques dont le centre est assez près de `rect` pour le toucher.
    fn disques_proches(&self, rect: Rect) -> impl Iterator<Item = (Pos2, f32)> + '_ {
        let zone = rect.expand(self.rayon_max);
        let (x0, y0) = case(zone.min);
        let (x1, y1) = case(zone.max);
        (x0..=x1)
            .flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
            .filter_map(|c| self.cases.get(&c))
            .flatten()
            .map(|&i| self.disques[i])
    }

    /// Vrai si `points` est entièrement hors de la boîte englobante de l'emprise.
    pub fn loin_de(&self, points: &[Pos2]) -> bool {
        self.boite
            .is_none_or(|boite| !boite.intersects(boite_des_points(points)))
    }

    /// Morceaux de `ligne` hors de l'emprise, d'au moins deux points.
    pub fn decouper(&self, ligne: &[Pos2]) -> Vec<Vec<Pos2>> {
        if self.loin_de(ligne) {
            return vec![ligne.to_vec()];
        }
        let mut morceaux = Vec::new();
        let mut courant = Vec::new();
        let mut examiner = |p: Pos2| {
            if !self.recouvre(p) {
                courant.push(p);
            } else if courant.len() >= 2 {
                morceaux.push(std::mem::take(&mut courant));
            } else {
                courant.clear();
            }
        };
        for (i, &p) in ligne.iter().enumerate() {
            if let Some(&precedent) = i.checked_sub(1).and_then(|j| ligne.get(j)) {
                self.intermediaires(precedent, p).for_each(&mut examiner);
            }
            examiner(p);
        }
        if courant.len() >= 2 {
            morceaux.push(courant);
        }
        morceaux
    }

    /// Points entre `a` et `b`, au plus tous les 2 px, si le segment touche l'emprise ; sinon aucun.
    fn intermediaires(&self, a: Pos2, b: Pos2) -> impl Iterator<Item = Pos2> {
        let pas = (a.distance(b) / PAS_ECHANTILLON).ceil() as u32;
        self.boite
            .and_then(|boite| part_dans(a, b, boite))
            .into_iter()
            .flat_map(move |(debut, fin)| rangs(debut, fin, pas))
            .filter(move |&i| i > 0 && i < pas)
            .map(move |i| a.lerp(b, i as f32 / pas as f32))
    }
}

/// Part du segment de `a` (0) à `b` (1) qui est dans `zone` ; `None` s'il n'y passe pas.
fn part_dans(a: Pos2, b: Pos2, zone: Rect) -> Option<(f32, f32)> {
    if zone.is_negative() {
        return None; // emprise vide
    }
    let (mut debut, mut fin) = (0.0_f32, 1.0_f32);
    for (depart, arrivee, min, max) in [
        (a.x, b.x, zone.min.x, zone.max.x),
        (a.y, b.y, zone.min.y, zone.max.y),
    ] {
        let ecart = arrivee - depart;
        if ecart == 0.0 {
            if depart < min || depart > max {
                return None;
            }
        } else {
            let (t0, t1) = ((min - depart) / ecart, (max - depart) / ecart);
            debut = debut.max(t0.min(t1));
            fin = fin.min(t0.max(t1));
        }
    }
    (debut <= fin).then_some((debut, fin))
}

/// Rangs des points d'un segment divisé en `pas`, de la part `debut` à la part `fin`, un de plus de chaque côté.
fn rangs(debut: f32, fin: f32, pas: u32) -> std::ops::RangeInclusive<u32> {
    let rang = |part: f32| part * pas as f32;
    rang(debut).floor() as u32..=(rang(fin).ceil() as u32).min(pas)
}

fn boite_des_points(points: &[Pos2]) -> Rect {
    points.iter().fold(Rect::NOTHING, |boite, &p| {
        boite.union(Rect::from_min_max(p, p))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    /// Tracé horizontal de x = 0 à 200 sur y = 0, de demi-largeur 10.
    fn emprise() -> EmpriseLibre {
        let mut e = EmpriseLibre::pour_zone(Rect::from_min_max(
            Pos2::new(-500.0, -500.0),
            Pos2::new(500.0, 500.0),
        ));
        e.ajouter_trait(Pos2::new(0.0, 0.0), Pos2::new(200.0, 0.0), 10.0);
        e
    }

    fn verticale(x: f32) -> Vec<Pos2> {
        (-50..=50).map(|i| Pos2::new(x, i as f32 * 4.0)).collect()
    }

    #[test]
    fn ligne_qui_traverse_le_trace_est_coupee_en_deux() {
        let e = emprise();
        let morceaux = e.decouper(&verticale(100.0));
        assert_eq!(morceaux.len(), 2);
        for p in morceaux.iter().flatten() {
            assert!(!e.recouvre(*p));
            assert!(p.y.abs() >= 10.0 - 1e-3, "{p:?}");
        }
    }

    #[test]
    fn ligne_superposee_au_trace_disparait() {
        let e = emprise();
        let ligne: Vec<Pos2> = (10..=190).map(|i| Pos2::new(i as f32, 3.0)).collect();
        assert!(e.decouper(&ligne).is_empty());
    }

    #[test]
    fn ligne_loin_est_inchangee() {
        let e = emprise();
        let ligne: Vec<Pos2> = (0..=50).map(|i| Pos2::new(i as f32 * 4.0, 300.0)).collect();
        assert_eq!(e.decouper(&ligne), vec![ligne]);
    }

    #[test]
    fn ligne_sous_un_cadre_est_coupee() {
        let mut e = EmpriseLibre::pour_zone(Rect::from_min_max(
            Pos2::new(-500.0, -500.0),
            Pos2::new(500.0, 500.0),
        ));
        e.ajouter_cadre(Rect::from_center_size(
            Pos2::new(100.0, 0.0),
            vec2(40.0, 40.0),
        ));
        let morceaux = e.decouper(&verticale(100.0));
        assert_eq!(morceaux.len(), 2);
        assert!(morceaux.iter().flatten().all(|p| p.y.abs() >= 20.0 - 1e-3));
    }

    #[test]
    fn emprise_vide_ne_change_rien() {
        let mut e = EmpriseLibre::default();
        e.ajouter_trait(Pos2::new(-50.0, 0.0), Pos2::new(50.0, 1.0), 10.0);
        let ligne = verticale(100.0);
        assert_eq!(e.decouper(&ligne), vec![ligne]);
        assert!(!e.touche(Rect::from_center_size(Pos2::ZERO, Vec2::splat(50.0))));
        assert!(!e.recouvre(Pos2::ZERO));
    }

    #[test]
    fn touche_une_etiquette_a_cheval_a_cote_ou_sur_un_panneau() {
        let mut e = emprise();
        e.ajouter_cadre(Rect::from_center_size(
            Pos2::new(100.0, 100.0),
            vec2(30.0, 30.0),
        ));
        let etiquette = |centre: Pos2| Rect::from_center_size(centre, vec2(40.0, 20.0));
        assert!(e.touche(etiquette(Pos2::new(100.0, 15.0))), "à cheval");
        assert!(!e.touche(etiquette(Pos2::new(100.0, 40.0))), "à côté");
        assert!(
            e.touche(etiquette(Pos2::new(110.0, 110.0))),
            "sur le panneau"
        );
    }

    #[test]
    fn un_trait_tres_long_ne_compte_que_dans_la_zone() {
        let zone = Rect::from_min_max(Pos2::new(-500.0, -500.0), Pos2::new(500.0, 500.0));
        let mut e = EmpriseLibre::pour_zone(zone);
        e.ajouter_trait(Pos2::new(-1e5, 0.0), Pos2::new(1e5, 0.0), 10.0);
        assert!(e.disques.len() < 300, "{}", e.disques.len());
        for x in [-500.0, 0.0, 500.0] {
            assert!(e.recouvre(Pos2::new(x, 5.0)), "{x}");
        }
        // En biais, sa boîte touche la zone, mais il n'y passe pas
        let mut e = EmpriseLibre::pour_zone(zone);
        e.ajouter_trait(Pos2::new(-3000.0, 0.0), Pos2::new(0.0, 3000.0), 10.0);
        assert!(e.disques.is_empty());
    }

    #[test]
    fn une_ligne_tres_longue_est_coupee_sans_points_inutiles() {
        let e = emprise();
        let ligne = [Pos2::new(100.0, -1e5), Pos2::new(100.0, 1e5)];
        let morceaux = e.decouper(&ligne);
        assert_eq!(morceaux.len(), 2);
        assert!(morceaux.iter().flatten().count() < 20);
        let bords = [morceaux[0][morceaux[0].len() - 1], morceaux[1][0]];
        assert!(
            bords.iter().all(|p| (10.0..=13.0).contains(&p.y.abs())),
            "{bords:?}"
        );
    }

    #[test]
    fn points_tres_serres_ne_multiplient_pas_les_disques() {
        let mut e = EmpriseLibre::pour_zone(Rect::from_min_max(
            Pos2::new(-500.0, -500.0),
            Pos2::new(500.0, 500.0),
        ));
        for i in 0..10_000 {
            let x = i as f32 * 0.01;
            e.ajouter_trait(Pos2::new(x, 0.0), Pos2::new(x + 0.01, 0.0), 10.0);
        }
        assert!(e.disques.len() <= 60, "{}", e.disques.len());
    }
}
