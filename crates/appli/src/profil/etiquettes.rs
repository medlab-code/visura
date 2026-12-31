// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Placement des étiquettes du graphique, sans interface. Deux manières, celles retenues sur le site
//! (`src/profil-etiquettes.js` de web-measures) : en rangées régulières au-dessus des courbes, reliées à ce qu'elles
//! nomment par un trait droit ou coudé ; contre ce qu'elles nomment, pour la chaussée.
//!
//! Par priorité, chaque étiquette prend la place la moins coûteuse. Un coût est une somme de pénalités positives : la
//! recherche saute une place dont une partie du coût dépasse déjà la meilleure, sans changer le résultat.

use super::scene::{Align, Encre, Ligne, Point};

/// Hauteur d'une ligne de texte, et demi-hauteur de sa boîte (points d'écran).
pub const INTERLIGNE: f32 = 15.0;
const DEMI_LIGNE: f32 = 8.0;
const MARGE_BOITE: f32 = 2.0;
/// Écart entre deux points d'un tracé à éviter.
const PAS_TRACE: f32 = 4.0;
/// Hauteur de la première rangée d'étiquettes, sous le haut du cadre.
pub(super) const HAUT_RANGEE: f32 = DEMI_LIGNE + 1.0;
/// Écart entre deux rangées, entre deux places d'une rangée, et à garder entre étiquettes d'une même rangée.
const PAS_RANGEE: f32 = 18.0;
const PAS_PLACE: f32 = 6.0;
const ECART_ETIQUETTES: f32 = 10.0;
/// Distance à garder entre une étiquette en rangée et une courbe du terrain.
const MARGE_COURBE: f32 = 14.0;
/// Une étiquette en rangée ne touche pas ce qu'elle nomme.
const ECART_ANCRE: f32 = 6.0;
/// Distance à ce qu'elle nomme au-delà de laquelle une étiquette est pénalisée, et à partir de laquelle elle y est reliée.
const LOIN: f32 = 28.0;
const RELIEE: f32 = 10.0;
const DEPLACEE: f32 = 14.0;

/// À partir de ce rang de priorité (caméra, accotements), une étiquette sans place libre n'est pas écrite, plutôt que de cacher un autre texte.
const PRIORITE_FACULTATIVE: u8 = 6;
/// Haut ou bas d'une ligne de texte, vide de lettres (points d'écran).
const EFFLEURE: f32 = 3.0;

/// Pénalités (valeurs du site).
const COUT_TEXTE: f32 = 5000.0;
const COUT_ANCRE_COUVERTE: f32 = 300.0;
const COUT_DESSOUS: f32 = 40.0;
const COUT_COURBE: f32 = 12.0;
const COUT_TRACE: f32 = 10.0;
const COUT_RANGEE: f32 = 7.0;
const COUT_DISTANCE: f32 = 0.8;
const COUT_DECALAGE: f32 = 0.35;
const COUT_LIAISON: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boite {
    pub gauche: f32,
    pub haut: f32,
    pub droite: f32,
    pub bas: f32,
}

impl Boite {
    /// Boîte d'un texte de `lignes` lignes, dont la première est centrée à la hauteur `y`.
    pub fn du_texte((x, y): Point, align: Align, largeur: f32, lignes: usize) -> Self {
        let gauche = match align {
            Align::Debut => x,
            Align::Milieu => x - largeur / 2.0,
            Align::Fin => x - largeur,
        };
        Self {
            gauche: gauche - MARGE_BOITE,
            haut: y - DEMI_LIGNE,
            droite: gauche + largeur + MARGE_BOITE,
            bas: y + DEMI_LIGNE + lignes.saturating_sub(1) as f32 * INTERLIGNE,
        }
    }

    fn elargie(self, x: f32, y: f32) -> Self {
        Self {
            gauche: self.gauche - x,
            haut: self.haut - y,
            droite: self.droite + x,
            bas: self.bas + y,
        }
    }

    pub fn touche(&self, autre: &Self) -> bool {
        self.gauche < autre.droite
            && autre.gauche < self.droite
            && self.haut < autre.bas
            && autre.haut < self.bas
    }

    fn contient(&self, (x, y): Point) -> bool {
        x >= self.gauche && x <= self.droite && y >= self.haut && y <= self.bas
    }

    fn centre(&self) -> Point {
        (
            (self.gauche + self.droite) / 2.0,
            (self.haut + self.bas) / 2.0,
        )
    }

    fn distance(&self, (x, y): Point) -> f32 {
        let dx = (self.gauche - x).max(x - self.droite).max(0.0);
        let dy = (self.haut - y).max(y - self.bas).max(0.0);
        dx.hypot(dy)
    }

    /// Point de la boîte, un peu rentré, le plus proche de `p`.
    fn plus_proche(&self, (x, y): Point) -> Point {
        (
            x.clamp(self.gauche + 3.0, self.droite - 3.0),
            y.clamp(self.haut + 3.0, self.bas - 3.0),
        )
    }
}

/// Points le long de tracés à éviter, rangés par abscisse.
#[derive(Default)]
pub struct Semis(Vec<Point>);

impl Semis {
    pub fn ajouter(&mut self, ligne: &[Point]) {
        self.0.extend(echantillons(ligne));
    }

    fn trier(&mut self) {
        self.0.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    fn nombre_dans(&self, boite: &Boite) -> usize {
        let debut = self.0.partition_point(|p| p.0 < boite.gauche);
        self.0[debut..]
            .iter()
            .take_while(|p| p.0 <= boite.droite)
            .filter(|p| p.1 >= boite.haut && p.1 <= boite.bas)
            .count()
    }
}

/// Un point au moins tous les [`PAS_TRACE`] le long d'une ligne brisée, bouts compris.
fn echantillons(ligne: &[Point]) -> impl Iterator<Item = Point> + '_ {
    let segments = ligne.windows(2).flat_map(|bouts| {
        let ((xa, ya), (xb, yb)) = (bouts[0], bouts[1]);
        let nombre = ((xb - xa).hypot(yb - ya) / PAS_TRACE).ceil().max(1.0);
        (0..nombre as usize).map(move |k| {
            let t = k as f32 / nombre;
            (xa + (xb - xa) * t, ya + (yb - ya) * t)
        })
    });
    segments.chain(ligne.last().copied())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Contre ce qu'elle nomme, à partir de sa place de départ.
    Contre,
    /// Dans une rangée, au-dessus des courbes.
    Rangee,
}

/// Étiquette à placer.
pub struct Etiquette {
    pub lignes: Vec<Ligne>,
    /// Point qu'elle nomme.
    pub ancre: Point,
    /// Place de départ : milieu de la première ligne.
    pub depart: Point,
    pub align: Align,
    pub placement: Placement,
    /// Jamais sous ce qu'elle nomme.
    pub au_dessus: bool,
    /// Distance minimale au-dessus de ce qu'elle nomme (points d'écran), pour chercher l'espace vide ;
    /// 0 : au plus près.
    pub hauteur: f32,
    /// Jamais au-dessus de cette hauteur (points d'écran) : le dessous du tablier d'un pont, pour
    /// laisser les étiquettes posées sur le fond s'écarter sur les côtés.
    pub plafond: Option<f32>,
    /// La plus petite est placée la première.
    pub priorite: u8,
    /// Couleur du trait qui la relie à ce qu'elle nomme.
    pub liaison: Encre,
}

/// Étiquette placée.
pub struct Posee {
    pub etiquette: Etiquette,
    pub place: Point,
    pub align: Align,
    /// Trait jusqu'à ce qu'elle nomme ; vide si elle est assez près.
    pub liaison: Vec<Point>,
}

/// Ce que les étiquettes évitent.
pub struct Obstacles {
    /// Cadre du graphique, dont aucune étiquette ne sort.
    pub cadre: Boite,
    /// Tous les tracés.
    pub traces: Semis,
    /// Courbes du terrain seules, dont les étiquettes en rangée se tiennent à distance.
    pub courbes: Semis,
    /// Textes déjà posés.
    pub boites: Vec<Boite>,
}

/// Place les étiquettes, sauf les facultatives sans place libre. `largeur` : celle de la plus longue ligne.
pub fn placer(
    mut etiquettes: Vec<Etiquette>,
    mut obstacles: Obstacles,
    largeur: impl Fn(&[Ligne]) -> f32,
) -> Vec<Posee> {
    obstacles.traces.trier();
    obstacles.courbes.trier();
    etiquettes.sort_by_key(|e| e.priorite);
    let ancres: Vec<Point> = etiquettes
        .iter()
        .filter(|e| e.placement == Placement::Rangee)
        .map(|e| e.ancre)
        .collect();
    let mut posees = Vec::with_capacity(etiquettes.len());
    for etiquette in etiquettes {
        let recherche = Recherche {
            largeur: largeur(&etiquette.lignes),
            etiquette: &etiquette,
            plafond: etiquette.plafond,
            obstacles: &obstacles,
            ancres: &ancres,
        };
        let place = recherche.meilleure();
        // Effleurer un autre texte ne le cache pas
        let coeur = place.boite.elargie(-MARGE_BOITE, -EFFLEURE);
        let couvre = obstacles.boites.iter().any(|b| coeur.touche(b));
        if couvre && etiquette.priorite >= PRIORITE_FACULTATIVE {
            continue;
        }
        let liaison = recherche.liaison_visible(&place);
        obstacles.boites.push(place.boite);
        obstacles.traces.ajouter(&liaison);
        posees.push(Posee {
            etiquette,
            place: place.point,
            align: place.align,
            liaison,
        });
    }
    posees
}

#[derive(Clone, Copy)]
struct Place {
    point: Point,
    align: Align,
    boite: Boite,
}

/// Recherche de la place d'une étiquette.
struct Recherche<'a> {
    etiquette: &'a Etiquette,
    plafond: Option<f32>,
    largeur: f32,
    obstacles: &'a Obstacles,
    ancres: &'a [Point],
}

impl Recherche<'_> {
    fn boite(&self, point: Point, align: Align) -> Boite {
        Boite::du_texte(point, align, self.largeur, self.etiquette.lignes.len())
    }

    fn depart(&self) -> Place {
        let (point, align) = (self.etiquette.depart, self.etiquette.align);
        Place {
            point,
            align,
            boite: self.boite(point, align),
        }
    }

    /// Sous son plafond si elle y tient, sinon au-dessus : mieux vaut loin que sur le tablier.
    fn meilleure(&self) -> Place {
        let sans_plafond = || {
            let recherche = Self {
                plafond: None,
                ..*self
            };
            recherche.trouvee()
        };
        self.trouvee()
            .or_else(sans_plafond)
            .unwrap_or_else(|| self.depart())
    }

    fn trouvee(&self) -> Option<Place> {
        match self.etiquette.placement {
            Placement::Contre => self.contre(),
            Placement::Rangee => self.en_rangee(),
        }
    }

    /// Place rabattue dans le cadre ; `None` si elle n'y tient pas.
    fn dans_le_cadre(&self, (x, y): Point, align: Align) -> Option<Place> {
        let cadre = &self.obstacles.cadre;
        let boite = self.boite((x, y), align);
        let decalage =
            (cadre.gauche - boite.gauche).max(0.0) - (boite.droite - cadre.droite).max(0.0);
        let boite = Boite {
            gauche: boite.gauche + decalage,
            droite: boite.droite + decalage,
            ..boite
        };
        let tient = boite.droite - boite.gauche <= cadre.droite - cadre.gauche
            && boite.haut >= cadre.haut
            && boite.bas <= cadre.bas;
        let trop_bas = self.etiquette.au_dessus && boite.haut > self.etiquette.ancre.1 + 4.0;
        let au_dessus_du_plafond = self.plafond.is_some_and(|plafond| boite.haut < plafond);
        (tient && !trop_bas && !au_dessus_du_plafond).then_some(Place {
            point: (x + decalage, y),
            align,
            boite,
        })
    }

    /// Sa place de départ et ses décalages verticaux, puis autour de ce qu'elle nomme, de plus en plus loin.
    fn contre(&self) -> Option<Place> {
        let (x0, y0) = self.etiquette.depart;
        let align = self.etiquette.align;
        let (ax, ay) = self.etiquette.ancre;
        let dessous = (self.etiquette.lignes.len() - 1) as f32 * INTERLIGNE;
        let mut meilleure: Option<(f32, Place)> = None;
        let mut essayer = |point: Point, align: Align, supplement: f32| {
            let Some(place) = self.dans_le_cadre(point, align) else {
                return;
            };
            let cout = supplement + self.cout_commun(&place, 0.0);
            if meilleure.is_none_or(|(deja, _)| cout < deja) {
                meilleure = Some((cout, place));
            }
        };
        for d in [0.0, 16.0, -16.0, 32.0, -32.0, 48.0, -48.0, 64.0, -64.0_f32] {
            essayer((x0, y0 + d), align, d.abs() / 16.0);
        }
        for d in [0.0, 10.0, 22.0, 36.0, 54.0, 76.0, 104.0, 140.0_f32] {
            for (ux, uy) in [
                (0.0, -1.0),
                (1.0, -1.0),
                (-1.0, -1.0),
                (1.0, 0.0),
                (-1.0, 0.0),
                (0.0, 1.0),
                (1.0, 1.0),
                (-1.0, 1.0_f32),
            ] {
                let distance = if ux != 0.0 && uy != 0.0 { 0.75 * d } else { d };
                let ecart = if d > 0.0 { 4.0 } else { 6.0 };
                let align = match ux {
                    u if u > 0.0 => Align::Debut,
                    u if u < 0.0 => Align::Fin,
                    _ => Align::Milieu,
                };
                let y = ay + uy * (distance + ecart + DEMI_LIGNE)
                    - match uy {
                        u if u < 0.0 => dessous,
                        u if u > 0.0 => 0.0,
                        _ => dessous / 2.0,
                    };
                essayer((ax + ux * (distance + ecart), y), align, 2.0 + d / 20.0);
            }
        }
        meilleure.map(|(_, place)| place)
    }

    /// Rangées régulières, de la plus basse à la plus haute, en s'écartant de ce qu'elle nomme.
    fn en_rangee(&self) -> Option<Place> {
        let cadre = &self.obstacles.cadre;
        let (ax, ay) = self.etiquette.ancre;
        let premiere = cadre.haut + HAUT_RANGEE;
        let nombre = ((cadre.bas - premiere) / PAS_RANGEE).max(0.0) as usize + 1;
        let plus_loin = (ax - cadre.gauche).max(cadre.droite - ax).max(0.0);
        let mut meilleure: Option<(f32, Place)> = None;
        for rang in 0..nombre {
            let y = premiere + (nombre - 1 - rang) as f32 * PAS_RANGEE;
            let de_la_rangee = rang as f32 * COUT_RANGEE;
            for k in 0..=(plus_loin / PAS_PLACE).ceil() as usize {
                let dx = k as f32 * PAS_PLACE;
                let minimum = de_la_rangee + dx * COUT_DECALAGE;
                if meilleure.is_some_and(|(deja, _)| minimum >= deja) {
                    break;
                }
                for x in [ax + dx, ax - dx] {
                    let Some(place) = self.dans_le_cadre((x, y), Align::Milieu) else {
                        continue;
                    };
                    let dessous = place.boite.haut > ay + ECART_ANCRE;
                    if place.boite.bas > ay - ECART_ANCRE && !dessous {
                        continue;
                    }
                    // Une étiquette à hauteur minimale ne descend pas sous cette limite.
                    if self.etiquette.hauteur > 0.0 && place.boite.bas > ay - self.etiquette.hauteur
                    {
                        continue;
                    }
                    let cout = de_la_rangee + self.cout_en_rangee(&place, dessous);
                    if meilleure.is_none_or(|(deja, _)| cout < deja) {
                        meilleure = Some((cout, place));
                    }
                }
            }
        }
        meilleure.map(|(_, place)| place)
    }

    /// Autres textes, tracés recouverts et éloignement.
    fn cout_commun(&self, place: &Place, ecart: f32) -> f32 {
        let elargie = place.boite.elargie(ecart, 0.0);
        let textes = self
            .obstacles
            .boites
            .iter()
            .filter(|b| elargie.touche(b))
            .count();
        let traces = self.obstacles.traces.nombre_dans(&place.boite);
        // La place de départ n'est jamais pénalisée par la distance.
        let ancre = self.etiquette.ancre;
        let libre = LOIN.max(self.depart().boite.distance(ancre) + 4.0);
        textes as f32 * COUT_TEXTE
            + traces as f32 * COUT_TRACE
            + (place.boite.distance(ancre) - libre).max(0.0) * COUT_DISTANCE
    }

    fn cout_en_rangee(&self, place: &Place, dessous: bool) -> f32 {
        let boite = &place.boite;
        let ancre = self.etiquette.ancre;
        let liaison = self.liaison(boite);
        let points: Vec<Point> = echantillons(&liaison).collect();
        let coupe_un_texte = points.iter().any(|&p| {
            !boite.contient(p) && self.obstacles.boites.iter().any(|autre| autre.contient(p))
        });
        // Posée au-dessus d'une autre ancre, elle barrerait la montée de sa liaison.
        let ancres_couvertes = self
            .ancres
            .iter()
            .filter(|&&(x, y)| {
                (x, y) != ancre && x > boite.gauche - 2.0 && x < boite.droite + 2.0 && y > boite.bas
            })
            .count();
        let courbes = boite.elargie(MARGE_COURBE, MARGE_COURBE);
        self.cout_commun(place, ECART_ETIQUETTES)
            + self.obstacles.courbes.nombre_dans(&courbes) as f32 * COUT_COURBE
            + if coupe_un_texte { COUT_TEXTE } else { 0.0 }
            + if dessous { COUT_DESSOUS } else { 0.0 }
            + ancres_couvertes as f32 * COUT_ANCRE_COUVERTE
            + (boite.centre().0 - ancre.0).abs() * COUT_DECALAGE
            + points.len() as f32 * PAS_TRACE * COUT_LIAISON
    }

    /// Trait de la boîte à ce qu'elle nomme : droit contre la chaussée ; vertical, au besoin coudé, pour une rangée.
    fn liaison(&self, boite: &Boite) -> Vec<Point> {
        let ancre @ (ax, ay) = self.etiquette.ancre;
        if self.etiquette.placement == Placement::Contre {
            return vec![boite.plus_proche(ancre), ancre];
        }
        if ax >= boite.gauche + 3.0 && ax <= boite.droite - 3.0 {
            let cote = if boite.haut > ay {
                boite.haut
            } else {
                boite.bas
            };
            return vec![(ax, cote), ancre];
        }
        let cote = if ax < boite.gauche {
            boite.gauche
        } else {
            boite.droite
        };
        let y = boite.centre().1;
        vec![(cote, y), (ax, y), ancre]
    }

    /// Liaison à dessiner : aucune pour une étiquette proche de ce qu'elle nomme.
    fn liaison_visible(&self, place: &Place) -> Vec<Point> {
        let depart = self.depart().boite.centre();
        let centre = place.boite.centre();
        let deplacee = (centre.0 - depart.0).hypot(centre.1 - depart.1) > DEPLACEE;
        let loin = place.boite.distance(self.etiquette.ancre) > RELIEE;
        let utile = match self.etiquette.placement {
            Placement::Contre => deplacee && loin,
            Placement::Rangee => loin,
        };
        if utile {
            self.liaison(&place.boite)
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::scene::Police;

    const CADRE: Boite = Boite {
        gauche: 0.0,
        haut: 0.0,
        droite: 600.0,
        bas: 300.0,
    };

    fn obstacles(courbe: &[Point]) -> Obstacles {
        let mut sortie = Obstacles {
            cadre: CADRE,
            traces: Semis::default(),
            courbes: Semis::default(),
            boites: Vec::new(),
        };
        sortie.traces.ajouter(courbe);
        sortie.courbes.ajouter(courbe);
        sortie.traces.trier();
        sortie.courbes.trier();
        sortie
    }

    fn etiquette(ancre: Point, placement: Placement) -> Etiquette {
        Etiquette {
            lignes: vec![Ligne {
                texte: "chute 2,4 m".to_owned(),
                police: Police::FORTE,
                encre: Encre::Chute,
            }],
            ancre,
            depart: (ancre.0, ancre.1 - 14.0),
            align: Align::Milieu,
            placement,
            au_dessus: false,
            hauteur: 0.0,
            plafond: None,
            priorite: 1,
            liaison: Encre::Chute,
        }
    }

    fn boite(posee: &Posee) -> Boite {
        Boite::du_texte(posee.place, posee.align, 70.0, 1)
    }

    #[test]
    fn les_rangees_ne_touchent_ni_les_courbes_ni_les_autres_etiquettes() {
        let sol = [(0.0, 150.0), (300.0, 160.0), (600.0, 220.0)];
        let ancres = [(300.0, 160.0), (310.0, 160.0), (320.0, 161.0)];
        let posees = placer(
            ancres.map(|a| etiquette(a, Placement::Rangee)).into(),
            obstacles(&sol),
            |_| 70.0,
        );
        for (i, posee) in posees.iter().enumerate() {
            assert_eq!(obstacles(&sol).courbes.nombre_dans(&boite(posee)), 0);
            assert!(
                !posee.liaison.is_empty(),
                "loin de son point, elle y est reliée"
            );
            for autre in &posees[i + 1..] {
                assert!(!boite(posee).touche(&boite(autre)));
            }
        }
    }

    #[test]
    fn une_etiquette_a_hauteur_minimale_est_posee_au_moins_cette_hauteur_au_dessus_de_son_point() {
        let sol = [(0.0, 150.0), (300.0, 160.0), (600.0, 220.0)];
        let ancre = (300.0, 160.0);
        let mut avec = etiquette(ancre, Placement::Rangee);
        avec.hauteur = 70.0;
        let sans = etiquette(ancre, Placement::Rangee);
        let posees = placer([sans, avec].into(), obstacles(&sol), |_| 70.0);
        // Sans hauteur minimale : au plus près, dans les premières rangées.
        assert!(boite(&posees[0]).bas < ancre.1);
        assert!(ancre.1 - boite(&posees[0]).bas <= 70.0);
        // Avec : au moins 70 points au-dessus, connecteur long dans l'espace vide.
        assert!(boite(&posees[1]).bas <= ancre.1 - 70.0);
        assert!(!posees[1].liaison.is_empty());
    }

    /// Pont bas : le nom de l'eau, sans place sous le tablier, passe au-dessus au lieu de le recouvrir.
    #[test]
    fn sans_place_sous_le_plafond_l_etiquette_passe_au_dessus() {
        let tablier: Vec<Point> = (250..=350).map(|x| (x as f32, 160.0)).collect();
        let mut eau = etiquette((300.0, 200.0), Placement::Rangee);
        eau.depart = (300.0, 166.0);
        eau.au_dessus = true;
        eau.hauteur = 70.0;
        eau.plafond = Some(154.0);
        let posees = placer([eau].into(), obstacles(&tablier), |_| 70.0);
        assert!(boite(&posees[0]).bas < 154.0);
        assert!(!posees[0].liaison.is_empty());
    }

    #[test]
    fn une_place_au_dessus_du_plafond_est_refusee() {
        let os = obstacles(&[]);
        let mut sous_le_tablier = etiquette((300.0, 200.0), Placement::Rangee);
        sous_le_tablier.plafond = Some(140.0);
        let recherche = Recherche {
            etiquette: &sous_le_tablier,
            plafond: sous_le_tablier.plafond,
            largeur: 70.0,
            obstacles: &os,
            ancres: &[],
        };
        let sous = recherche
            .dans_le_cadre((300.0, 160.0), Align::Milieu)
            .expect("sous le plafond");
        assert!(sous.boite.haut >= 140.0);
        assert!(
            recherche
                .dans_le_cadre((300.0, 130.0), Align::Milieu)
                .is_none(),
            "au-dessus du plafond"
        );
    }

    #[test]
    fn une_etiquette_libre_garde_sa_place_et_n_est_pas_reliee() {
        let posees = placer(
            vec![etiquette((300.0, 100.0), Placement::Contre)],
            obstacles(&[(0.0, 250.0), (600.0, 250.0)]),
            |_| 70.0,
        );
        assert_eq!(posees[0].place, (300.0, 86.0));
        assert!(posees[0].liaison.is_empty());
    }

    #[test]
    fn une_etiquette_reste_dans_le_cadre() {
        for placement in [Placement::Contre, Placement::Rangee] {
            let posees = placer(
                vec![etiquette((595.0, 200.0), placement)],
                obstacles(&[(0.0, 250.0), (600.0, 250.0)]),
                |_| 70.0,
            );
            let boite = boite(&posees[0]);
            assert!(boite.droite <= CADRE.droite && boite.haut >= CADRE.haut);
        }
    }
}
