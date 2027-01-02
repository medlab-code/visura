// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Maillage des marquages à dessiner sur la photo : un ruban par ligne, une grille par motif, un peu plus grands que la
//! peinture pour laisser au shader la place de l'anticrénelage.

use crate::points::Vecteur;
use crate::repere::PointLocal;
use crate::simulation::courbe::Courbe;
use crate::simulation::lignes::TypeLigne;
use crate::simulation::milieu::Milieu;
use crate::simulation::objets::{
    Aplat, Appui, BandeCyclable, LARGEUR_LIGNE_DE_BANDE_U, Ligne, Marque, Motif, Objet, ObjetPose,
    Teinte, dans_l_etendue, largeur_de_ligne,
};
use crate::simulation::reference::Reference;
use crate::simulation::repere_de_vue::RepereDeVue;
use crate::simulation::sol::SolSimulation;

/// Pas (m) le plus long entre deux stations : choix de Visura, sous les ondulations du sol et des virages.
const PAS_DES_STATIONS: f64 = 0.5;
/// Stations au moins d'un motif : choix de Visura, les deux bouts et le milieu.
const STATIONS_D_UN_MOTIF: usize = 3;
/// Marge en travers (m) et sa part de la distance : choix de Visura, quelques pixels à toute distance.
const MARGE_EN_TRAVERS: f64 = 0.02;
const MARGE_EN_TRAVERS_PAR_M: f64 = 0.003;
/// Marge en long (m), sa part du carré de la distance et son plafond : choix de Visura, un pixel en long couvre une
/// longueur qui croît comme le carré de la distance.
const MARGE_EN_LONG: f64 = 0.05;
const MARGE_EN_LONG_PAR_M2: f64 = 0.0015;
const MARGE_EN_LONG_MAX: f64 = 5.0;
/// Fin du fondu de fiabilité, en proportion de la distance fiable : choix de Visura.
const FIN_DU_FONDU: f64 = 1.2;
/// Fondu du bout d'une ligne sans fin (m) et sa part au plus de la longueur peinte : choix de Visura.
const FONDU_DE_BOUT: f64 = 10.0;
const PART_DU_FONDU_DE_BOUT: f64 = 0.2;
/// Prolongement (m) derrière la caméra quand le bord de chaussée est cliqué devant elle : couvre tout le dessous du
/// véhicule masqué.
pub const PROLONGEMENT_VERS_VEHICULE: f64 = 5.0;
/// Longueur (m) du fondu doux au bout prolongé derrière le véhicule.
const FONDU_ARRIERE: f64 = 1.5;
/// Abscisse (m) d'une des figurines d'une bande sans début : choix de Visura, visible devant le véhicule.
const PREMIERE_FIGURINE: f64 = 10.0;
/// Du début d'une bande au centre de sa première figurine (m) : choix de Visura.
const FIGURINE_APRES_LE_DEBUT: f64 = 5.0;
/// Intervalle (m) le plus court entre deux figurines : choix de Visura.
const INTERVALLE_MIN: f64 = 5.0;
/// Valeur de [`SommetPeint::motif`] d'une ligne.
const MOTIF_DE_LIGNE: f32 = -1.0;

/// Sommet du maillage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SommetPeint {
    /// Depuis la caméra, repère de la photo, en mètres, non normalisée.
    pub direction: [f32; 3],
    /// Le long de l'objet (m).
    pub s: f32,
    /// En travers, depuis l'axe de l'objet, positif à droite du sens de lecture de l'objet (m).
    pub e: f32,
    pub opacite: f32,
    /// Ligne : trait, période (0 = continue), début, fin en `s`. Motif : longueur, largeur, 0, 0.
    pub forme: [f32; 4],
    pub demi_largeur: f32,
    /// Rang du motif dans [`Motif::TOUS`] ; −1 pour une ligne ; −2 (vert), −3 (ocre) ou −4 (rouge) pour un aplat.
    pub motif: f32,
}

/// Triangles à dessiner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peinture {
    pub sommets: Vec<SommetPeint>,
    pub indices: Vec<u32>,
}

impl Peinture {
    /// Maillage des objets visibles, posés le long de `reference`, u valant `u_cm` cm, fondus au-delà de
    /// `distance_fiable` m ; `milieu` place les lignes qui s'y appuient. `repere` est celui de la vue dans son
    /// aménagement (par défaut pour une vue seule) : traits et figurines sans début en tiennent leur phase.
    pub fn nouvelle(
        sol: &SolSimulation,
        reference: &Reference,
        milieu: &Milieu,
        objets: &[ObjetPose],
        u_cm: f64,
        distance_fiable: f64,
        repere: RepereDeVue,
    ) -> Self {
        let courbe = reference.courbe();
        let (droit, camera) = courbe.projeter(PointLocal {
            est: 0.0,
            nord: 0.0,
        });
        let vers_la_photo = sol.vers_la_photo();
        let mut chantier = Chantier {
            sol,
            milieu,
            vers_la_photo: &vers_la_photo,
            courbe,
            droit,
            cote: if camera < 0.0 { -1.0 } else { 1.0 },
            u_cm,
            distance_fiable,
            repere,
            peinture: Self::default(),
        };
        let visibles = || objets.iter().filter(|pose| pose.visible);
        // Les aplats d'abord : tout le reste se peint par-dessus
        for pose in visibles() {
            if let Objet::Aplat(aplat) = pose.objet {
                chantier.aplat(aplat);
            }
        }
        for pose in visibles() {
            match pose.objet {
                Objet::Bande(bande) => chantier.bande(bande),
                Objet::Ligne(ligne) => chantier.ligne(ligne),
                Objet::Marque(marque) => chantier.marque(marque),
                Objet::Panneau(_) | Objet::Aplat(_) => {}
            }
        }
        chantier.peinture
    }

    pub fn vide(&self) -> bool {
        self.sommets.is_empty()
    }

    /// Deux triangles par maille d'une grille de `rangs` × `colonnes` sommets commençant au sommet `premier`.
    fn mailler(&mut self, premier: usize, rangs: usize, colonnes: usize) {
        for rang in 0..rangs - 1 {
            for colonne in 0..colonnes - 1 {
                let a = (premier + rang * colonnes + colonne) as u32;
                let b = a + colonnes as u32;
                self.indices
                    .extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }
}

/// Valeurs de `debut` à `fin`, régulièrement espacées d'au plus [`PAS_DES_STATIONS`], `minimum` au moins.
pub(super) fn stations(debut: f64, fin: f64, minimum: usize) -> impl Iterator<Item = f64> {
    let intervalles = (((fin - debut) / PAS_DES_STATIONS).ceil() as usize).max(minimum - 1);
    (0..=intervalles).map(move |k| debut + (fin - debut) * k as f64 / intervalles as f64)
}

pub(super) fn marge_en_travers(distance: f64) -> f64 {
    (MARGE_EN_TRAVERS_PAR_M * distance).max(MARGE_EN_TRAVERS)
}

pub(super) fn marge_en_long(distance: f64) -> f64 {
    (MARGE_EN_LONG_PAR_M2 * distance * distance).clamp(MARGE_EN_LONG, MARGE_EN_LONG_MAX)
}

/// Opacité du sol au point `p` : 0 s'il est caché, fondu au-delà de la distance fiable.
pub(super) fn opacite_du_sol(sol: &SolSimulation, distance_fiable: f64, p: PointLocal) -> f64 {
    let au_dela = p.est.hypot(p.nord) - distance_fiable;
    let fondu_sur = ((FIN_DU_FONDU - 1.0) * distance_fiable).max(f64::MIN_POSITIVE);
    let fiabilite = 1.0 - lisse(au_dela / fondu_sur);
    if fiabilite > 0.0 && sol.visible(p) {
        fiabilite
    } else {
        0.0
    }
}

/// Passage doux de 0 (`x` ≤ 0) à 1 (`x` ≥ 1).
fn lisse(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Ce qui est commun aux sommets d'un objet.
#[derive(Clone, Copy)]
struct Habit {
    forme: [f64; 4],
    demi_largeur: f64,
    motif: f32,
}

impl Habit {
    fn sommet(&self, direction: Vecteur, s: f64, e: f64, opacite: f64) -> SommetPeint {
        SommetPeint {
            direction: direction.map(|x| x as f32),
            s: s as f32,
            e: e as f32,
            opacite: opacite as f32,
            forme: self.forme.map(|x| x as f32),
            demi_largeur: self.demi_largeur as f32,
            motif: self.motif,
        }
    }
}

/// Étendue et découpe d'un ruban.
struct Ruban {
    debut: f64,
    fin: f64,
    /// Abscisse où `s` est nul.
    origine: f64,
    /// Sans début donné et prolongé au-delà du premier clic, le début finit en fondu derrière le véhicule.
    debut_prolonge: bool,
    /// Sans fin donnée, le bout finit en fondu.
    fin_donnee: bool,
    /// Sommets en travers.
    colonnes: usize,
}

/// Maillage en cours.
struct Chantier<'a> {
    sol: &'a SolSimulation,
    milieu: &'a Milieu,
    vers_la_photo: &'a dyn Fn(PointLocal) -> Vecteur,
    courbe: &'a Courbe,
    /// Abscisse de la courbe au droit de la caméra.
    droit: f64,
    /// Côté de la chaussée par rapport à la ligne de référence : −1 à gauche, +1 à droite.
    cote: f64,
    u_cm: f64,
    distance_fiable: f64,
    repere: RepereDeVue,
    peinture: Peinture,
}

impl Chantier<'_> {
    fn point(&self, abscisse: f64, decalage: f64) -> PointLocal {
        self.courbe.point(self.droit + abscisse, decalage)
    }

    fn distance(&self, abscisse: f64, decalage: f64) -> f64 {
        let p = self.point(abscisse, decalage);
        p.est.hypot(p.nord)
    }

    fn direction(&self, abscisse: f64, decalage: f64) -> Vecteur {
        (self.vers_la_photo)(self.point(abscisse, decalage))
    }

    /// Bornes demandées, ramenées dans les bouts de la ligne de référence prolongée jusqu'au véhicule.
    fn bornes(&self, debut: Option<f64>, fin: Option<f64>) -> (f64, f64) {
        let premier = (-self.droit).min(-PROLONGEMENT_VERS_VEHICULE);
        let dernier = self.courbe.longueur() - self.droit;
        (
            debut.map_or(premier, |d| d.max(premier)),
            fin.map_or(dernier, |f| f.min(dernier)),
        )
    }

    /// Opacité du sol à cet endroit ([`opacite_du_sol`]).
    fn opacite(&self, abscisse: f64, decalage: f64) -> f64 {
        let p = self.point(abscisse, decalage);
        opacite_du_sol(self.sol, self.distance_fiable, p)
    }

    fn bande(&mut self, bande: BandeCyclable) {
        let largeur_ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, self.u_cm);
        self.ligne(Ligne {
            type_ligne: TypeLigne::T3,
            largeur_u: LARGEUR_LIGNE_DE_BANDE_U,
            decalage: self.cote * (bande.largeur + largeur_ligne / 2.0),
            debut: bande.debut,
            fin: bande.fin,
            appui: Appui::Bord,
        });
        if bande.figurines {
            self.figurines(bande);
        }
    }

    /// Les figurines vélo d'une bande, entières entre ses bouts.
    fn figurines(&mut self, bande: BandeCyclable) {
        let (debut, fin) = self.bornes(bande.debut, bande.fin);
        let demi_longueur = Motif::Velo.dimensions().1 / 2.0;
        let (premier_centre, dernier_centre) = (debut + demi_longueur, fin - demi_longueur);
        let intervalle = bande.intervalle.max(INTERVALLE_MIN);
        // Comptées dans le sens de l'aménagement, depuis son début ou son zéro
        let sens = self.repere.sens;
        let amont = if sens > 0.0 { bande.debut } else { bande.fin };
        let depart = amont.map_or(self.repere.zero() + sens * PREMIERE_FIGURINE, |a| {
            a + sens * FIGURINE_APRES_LE_DEBUT
        });
        let rang = ((premier_centre - depart) / intervalle).ceil();
        let mut centre = depart + rang * intervalle;
        while centre <= dernier_centre {
            if amont.is_none() || sens * (centre - depart) > -1e-9 {
                self.marque(Marque {
                    motif: Motif::Velo,
                    decalage: self.cote * bande.largeur / 2.0,
                    abscisse: centre,
                    // Bande à gauche du véhicule : elle se lit en venant d'en face
                    retournee: self.cote > 0.0,
                });
            }
            centre += intervalle;
        }
    }

    /// Un aplat : le ruban d'une ligne continue, avec assez de colonnes pour suivre le sol sur sa largeur.
    fn aplat(&mut self, aplat: Aplat) {
        /// Plafond de colonnes transversales pour qu'un fichier corrompu ne sature pas la mémoire.
        const COLONNES_MAX: usize = 200;
        if !aplat.largeur.is_finite() || aplat.largeur <= 0.0 {
            return;
        }
        let (debut, fin) = self.bornes(aplat.debut, aplat.fin);
        if fin <= debut {
            return;
        }
        let origine = aplat.debut.unwrap_or(self.repere.zero());
        let habit = Habit {
            forme: [0.0, 0.0, debut - origine, fin - origine],
            demi_largeur: aplat.largeur / 2.0,
            motif: match aplat.teinte {
                Teinte::Vert => -2.0,
                Teinte::Ocre => -3.0,
                Teinte::Rouge => -4.0,
            },
        };
        let ruban = Ruban {
            debut,
            fin,
            origine,
            debut_prolonge: aplat.debut.is_none() && debut < -self.droit,
            fin_donnee: aplat.fin.is_some(),
            // Une colonne de plus pour la marge : le pas en travers reste sous celui des stations
            colonnes: ((aplat.largeur / PAS_DES_STATIONS).ceil() as usize + 2).min(COLONNES_MAX),
        };
        self.ruban(&ruban, habit, |_| aplat.decalage);
    }

    fn ligne(&mut self, ligne: Ligne) {
        let (debut, fin) = self.bornes(ligne.debut, ligne.fin);
        let (debut, fin) = self.milieu.bornes(&ligne, debut, fin);
        if fin <= debut {
            return;
        }
        let (trait_m, periode) = ligne.type_ligne.motif_m().unwrap_or((0.0, 0.0));
        // Abscisse où `s` est nul : un trait y commence. En sens inverse, c'est là qu'il finit dans l'aménagement.
        let zero = self.repere.zero();
        let origine = if self.repere.sens > 0.0 {
            ligne.debut.unwrap_or(zero)
        } else {
            ligne.fin.unwrap_or(zero) - trait_m
        };
        let habit = Habit {
            forme: [trait_m, periode, debut - origine, fin - origine],
            demi_largeur: largeur_de_ligne(ligne.largeur_u, self.u_cm) / 2.0,
            motif: MOTIF_DE_LIGNE,
        };
        let milieu = self.milieu;
        let ruban = Ruban {
            debut,
            fin,
            origine,
            debut_prolonge: ligne.debut.is_none() && debut < -self.droit,
            fin_donnee: ligne.fin.is_some(),
            colonnes: 2,
        };
        self.ruban(&ruban, habit, |x| milieu.decalage_de(&ligne, x));
    }

    /// Maille un ruban d'axe `axe`, un peu plus grand que la peinture.
    fn ruban(&mut self, ruban: &Ruban, habit: Habit, axe: impl Fn(f64) -> f64) {
        let &Ruban {
            debut,
            fin,
            origine,
            debut_prolonge,
            fin_donnee,
            colonnes,
        } = ruban;
        let fondu_de_bout = FONDU_DE_BOUT.min(PART_DU_FONDU_DE_BOUT * (fin - debut));
        let de = debut - marge_en_long(self.distance(debut, axe(debut)));
        let a = fin + marge_en_long(self.distance(fin, axe(fin)));
        let premier = self.peinture.sommets.len();
        for x in stations(de, a, 2) {
            let decalage = axe(x);
            let demi = habit.demi_largeur + marge_en_travers(self.distance(x, decalage));
            let mut opacite = self.opacite(x, decalage);
            if debut_prolonge {
                opacite *= lisse((x - debut) / FONDU_ARRIERE);
            }
            if !fin_donnee {
                opacite *= lisse((fin - x) / fondu_de_bout);
            }
            for colonne in 0..colonnes {
                let e = demi * (2.0 * colonne as f64 / (colonnes - 1) as f64 - 1.0);
                let direction = self.direction(x, decalage + e);
                let sommet = habit.sommet(direction, x - origine, e, opacite);
                self.peinture.sommets.push(sommet);
            }
        }
        let rangs = (self.peinture.sommets.len() - premier) / colonnes;
        self.peinture.mailler(premier, rangs, colonnes);
    }

    fn marque(&mut self, marque: Marque) {
        let (premier, dernier) = (-self.droit, self.courbe.longueur() - self.droit);
        if !dans_l_etendue(marque.abscisse, premier, dernier) {
            return;
        }
        let (largeur, longueur) = marque.motif.dimensions();
        let habit = Habit {
            forme: [longueur, largeur, 0.0, 0.0],
            demi_largeur: largeur / 2.0,
            motif: Motif::TOUS
                .iter()
                .position(|&m| m == marque.motif)
                .map_or(-1.0, |rang| rang as f32),
        };
        // Retournée, `s` décroît avec l'abscisse et `e` change de signe
        let lecture = if marque.retournee { -1.0 } else { 1.0 };
        let distance = self.distance(marque.abscisse, marque.decalage);
        let marge = marge_en_long(distance);
        let demi = habit.demi_largeur + marge_en_travers(distance);
        let opacite = self.opacite(marque.abscisse, marque.decalage);
        let premier = self.peinture.sommets.len();
        for s in stations(-marge, longueur + marge, STATIONS_D_UN_MOTIF) {
            let abscisse = marque.abscisse + lecture * (s - longueur / 2.0);
            for e in [-demi, 0.0, demi] {
                let direction = self.direction(abscisse, marque.decalage + lecture * e);
                let sommet = habit.sommet(direction, s, e, opacite);
                self.peinture.sommets.push(sommet);
            }
        }
        let rangs = (self.peinture.sommets.len() - premier) / 3;
        self.peinture.mailler(premier, rangs, 3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{couloir, point, pose, sur_la_route, trajet};

    /// Caméra de niveau, cap au nord, sur sol plat : le repère de la photo est (est, haut, nord).
    fn sol_plat() -> SolSimulation {
        SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None)
    }

    /// Bord de chaussée droit à `est` m de la caméra, de 20 m derrière à 100 m devant.
    fn bord(est: f64) -> Reference {
        Reference::nouvelle(&[point(est, -20.0), point(est, 100.0)], 0.0).expect("référence")
    }

    fn peinture(
        sol: &SolSimulation,
        reference: &Reference,
        objets: &[ObjetPose],
        u_cm: f64,
        distance_fiable: f64,
    ) -> Peinture {
        let milieu = Milieu::nouveau(reference, None, -6.0, objets, u_cm);
        let repere = RepereDeVue::default();
        Peinture::nouvelle(
            sol,
            reference,
            &milieu,
            objets,
            u_cm,
            distance_fiable,
            repere,
        )
    }

    fn peindre(reference: &Reference, objet: Objet, distance_fiable: f64) -> Peinture {
        let pose = ObjetPose {
            objet,
            visible: true,
            gardees: Default::default(),
        };
        peinture(&sol_plat(), reference, &[pose], 5.0, distance_fiable)
    }

    fn lignes(p: &Peinture) -> impl Iterator<Item = &SommetPeint> {
        p.sommets.iter().filter(|s| s.motif == MOTIF_DE_LIGNE)
    }

    fn motifs(p: &Peinture) -> impl Iterator<Item = &SommetPeint> {
        p.sommets.iter().filter(|s| s.motif >= 0.0)
    }

    fn nord(s: &SommetPeint) -> f32 {
        s.direction[2]
    }

    fn proche(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// Abscisses des centres des figurines, lues sur leur colonne d'axe.
    fn centres(p: &Peinture, lecture: f32) -> Vec<i32> {
        let mut centres: Vec<i32> = motifs(p)
            .filter(|s| s.e == 0.0)
            .map(|s| (nord(s) - lecture * (s.s - s.forme[0] / 2.0)).round() as i32)
            .collect();
        centres.dedup();
        centres
    }

    #[test]
    fn les_traits_commencent_a_zero_ou_au_debut() {
        for (debut, origine) in [(None, 0.0), (Some(2.0), 2.0)] {
            let ligne = Ligne {
                type_ligne: TypeLigne::T3,
                debut,
                ..Ligne::default()
            };
            let p = peindre(&bord(3.0), Objet::Ligne(ligne), 50.0);
            assert!(!p.vide());
            for s in &p.sommets {
                assert!(proche(s.s, nord(s) - origine), "{debut:?} : {s:?}");
                assert!(proche(s.forme[0], 3.0) && proche(s.forme[1], 13.0 / 3.0));
                assert!(proche(s.forme[2], debut.map_or(-20.0, |_| 0.0)));
                assert!(proche(s.forme[3], 100.0 - origine));
            }
            assert!(p.indices.iter().all(|&i| (i as usize) < p.sommets.len()));
        }
    }

    #[test]
    fn la_ligne_d_une_bande_fait_5u() {
        for (u_cm, largeur) in [(5.0, 0.25), (6.0, 0.30)] {
            let pose = ObjetPose {
                objet: Objet::Bande(BandeCyclable::default()),
                visible: true,
                gardees: Default::default(),
            };
            let p = peinture(&sol_plat(), &bord(3.0), &[pose], u_cm, 50.0);
            assert!(lignes(&p).all(|s| proche(s.demi_largeur, largeur / 2.0)));
        }
    }

    #[test]
    fn la_bande_est_du_cote_de_la_chaussee_et_se_lit_dans_son_sens() {
        // Bord à droite puis à gauche : la bande va vers la caméra
        for (est, lecture) in [(3.0_f32, 1.0_f32), (-3.0, -1.0)] {
            let bande = Objet::Bande(BandeCyclable::default());
            let p = peindre(&bord(f64::from(est)), bande, 50.0);
            let cote = -est.signum();
            for s in lignes(&p) {
                assert!(proche(s.direction[0], est + cote * 1.625 + s.e), "{s:?}");
            }
            assert!(motifs(&p).next().is_some());
            for s in motifs(&p) {
                // La droite du lecteur est à l'est quand il va vers le nord, à l'ouest sinon
                assert!(
                    proche(s.direction[0], est + cote * 0.75 + lecture * s.e),
                    "{s:?}"
                );
            }
            assert!(
                centres(&p, lecture).contains(&10),
                "{:?}",
                centres(&p, lecture)
            );
        }
    }

    #[test]
    fn aucune_figurine_n_est_coupee_par_un_bout() {
        for (fin, attendus) in [(31.0, vec![5, 30]), (30.5, vec![5])] {
            let bande = BandeCyclable {
                debut: Some(0.0),
                fin: Some(fin),
                ..BandeCyclable::default()
            };
            let p = peindre(&bord(3.0), Objet::Bande(bande), 50.0);
            assert_eq!(centres(&p, 1.0), attendus);
        }
    }

    #[test]
    fn opacite_selon_la_distance_fiable_et_les_cretes() {
        let p = peindre(&bord(3.0), Objet::Ligne(Ligne::default()), 30.0);
        for s in &p.sommets {
            let distance = s.direction[0].hypot(nord(s));
            if distance > 36.5 {
                assert_eq!(s.opacite, 0.0, "{s:?}");
            } else if distance < 29.0 && nord(s) > 0.0 {
                assert_eq!(s.opacite, 1.0, "{s:?}");
            }
        }
        let crete = couloir(trajet(None), |p| {
            3.0 * (-((p.nord - 40.0) / 10.0).powi(2)).exp()
        });
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), Some(crete));
        let pose = ObjetPose {
            objet: Objet::Ligne(Ligne::default()),
            visible: true,
            gardees: Default::default(),
        };
        let p = peinture(&sol, &bord(3.0), &[pose], 5.0, 200.0);
        let a_l_abscisse = |n: f32| {
            p.sommets
                .iter()
                .filter(move |s| (nord(s) - n).abs() < 1.0)
                .map(|s| s.opacite)
        };
        assert!(a_l_abscisse(20.0).all(|o| o == 1.0));
        assert!(a_l_abscisse(55.0).all(|o| o == 0.0));
        assert!(a_l_abscisse(55.0).next().is_some());
    }

    #[test]
    fn le_bord_clique_au_loin_est_peint_au_dela_de_la_distance_fiable() {
        let reference = bord(3.0);
        let opacite_a_60_m = |clics: &[PointLocal]| {
            let portee = reference.portee_de_peinture(clics, 0.0, 30.0);
            let p = peindre(&reference, Objet::Ligne(Ligne::default()), portee);
            let a_60_m: Vec<f32> = p
                .sommets
                .iter()
                .filter(|s| (nord(s) - 60.0).abs() < 1.0)
                .map(|s| s.opacite)
                .collect();
            assert!(!a_60_m.is_empty());
            a_60_m.into_iter().fold(0.0, f32::max)
        };
        assert_eq!(opacite_a_60_m(&[point(3.0, 5.0), point(3.0, 100.0)]), 1.0);
        assert_eq!(opacite_a_60_m(&[point(3.0, 5.0), point(3.0, 25.0)]), 0.0);
    }

    #[test]
    fn seule_une_ligne_sans_fin_est_fondue_au_bout() {
        for (fin, pleine) in [(Some(40.0), true), (None, false)] {
            let ligne = Ligne {
                fin,
                ..Ligne::default()
            };
            let p = peindre(&bord(3.0), Objet::Ligne(ligne), 200.0);
            let bout = fin.map_or(100.0, |f| f as f32);
            let au_bout = p
                .sommets
                .iter()
                .filter(|s| (nord(s) - bout + 2.0).abs() < 0.5);
            assert!(au_bout.clone().next().is_some());
            for s in au_bout {
                assert_eq!(s.opacite == 1.0, pleine, "{s:?}");
            }
        }
    }

    #[test]
    fn deux_vues_peignent_les_memes_traits_et_figurines() {
        let sol = sol_plat();
        let reference = bord(3.0);
        // Caméra de l'autre vue à 37 m dans l'aménagement, dans un sens puis dans l'autre
        for sens in [1.0, -1.0] {
            let repere = RepereDeVue {
                origine: 37.0,
                sens,
            };
            let peindre = |objet| {
                let pose = repere.vers_la_vue(ObjetPose {
                    objet,
                    visible: true,
                    gardees: Default::default(),
                });
                let milieu = Milieu::nouveau(&reference, None, -6.0, &[pose], 5.0);
                Peinture::nouvelle(&sol, &reference, &milieu, &[pose], 5.0, 200.0, repere)
            };
            for debut in [None, Some(20.0)] {
                let ligne = Ligne {
                    type_ligne: TypeLigne::T3,
                    debut,
                    fin: debut.map(|d| d + 40.0),
                    ..Ligne::default()
                };
                let p = peindre(Objet::Ligne(ligne));
                let (trait_m, periode) = TypeLigne::T3.motif_m().expect("traits");
                for s in &p.sommets {
                    // Le trait commence à 0 ou au début, dans le repère de l'aménagement
                    let abscisse = repere.origine + sens * f64::from(nord(s));
                    let attendu = abscisse - debut.unwrap_or(0.0);
                    let lu = if sens > 0.0 {
                        f64::from(s.s)
                    } else {
                        trait_m - f64::from(s.s)
                    };
                    let ecart = (lu - attendu).rem_euclid(periode);
                    assert!(ecart.min(periode - ecart) < 1e-3, "{sens} {debut:?} {s:?}");
                }
            }
            let bande = BandeCyclable {
                debut: None,
                ..BandeCyclable::default()
            };
            let p = peindre(Objet::Bande(bande));
            // Lues selon le côté de la chaussée dans la vue, le même ici dans les deux
            let lus = centres(&p, 1.0);
            assert!(!lus.is_empty());
            // À 10 m du zéro de l'aménagement, puis tous les 25 m
            for centre in lus {
                let abscisse = 37 + sens as i32 * centre;
                assert_eq!((abscisse - 10).rem_euclid(25), 0, "{sens} {centre}");
            }
        }
    }

    #[test]
    fn une_marque_hors_de_la_ligne_n_est_pas_dessinee() {
        for (abscisse, dessinee) in [(100.0, true), (100.2, false), (-20.0, true), (-20.2, false)] {
            let marque = Marque {
                abscisse,
                ..Marque::default()
            };
            let p = peindre(&bord(3.0), Objet::Marque(marque), 200.0);
            assert_eq!(!p.vide(), dessinee, "{abscisse}");
        }
    }

    #[test]
    fn un_aplat_est_maille_avant_les_marques_et_finement_en_travers() {
        let pose = |objet| ObjetPose {
            objet,
            visible: true,
            gardees: Default::default(),
        };
        let objets = [
            pose(Objet::Ligne(Ligne::default())),
            pose(Objet::Aplat(Aplat {
                teinte: Teinte::Ocre,
                largeur: 3.0,
                ..Aplat::default()
            })),
        ];
        let p = peinture(&sol_plat(), &bord(3.0), &objets, 5.0, 200.0);
        let aplats = p.sommets.iter().take_while(|s| s.motif == -3.0).count();
        assert!(aplats > 0);
        assert!(
            p.sommets[aplats..]
                .iter()
                .all(|s| s.motif == MOTIF_DE_LIGNE)
        );
        let colonnes = p.sommets[..aplats]
            .iter()
            .take_while(|s| s.s == p.sommets[0].s)
            .count();
        for paire in p.sommets[..colonnes].windows(2) {
            let pas = paire[1].e - paire[0].e;
            assert!(pas > 0.0 && pas <= PAS_DES_STATIONS as f32, "{pas}");
        }
        assert!(p.sommets[0].e <= -1.5 && p.sommets[colonnes - 1].e >= 1.5);
        assert!(p.indices.iter().all(|&i| (i as usize) < p.sommets.len()));
    }

    #[test]
    fn un_objet_invisible_n_est_pas_dessine() {
        let pose = ObjetPose {
            objet: Objet::Marque(Marque::default()),
            visible: false,
            gardees: Default::default(),
        };
        let p = peinture(&sol_plat(), &bord(3.0), &[pose], 5.0, 50.0);
        assert!(p.vide() && p.indices.is_empty());
    }

    #[test]
    fn un_bord_clique_devant_la_camera_se_prolonge_sous_le_vehicule() {
        let devant = Reference::nouvelle(&[point(3.0, 8.0), point(3.0, 60.0)], 0.0).expect("bord");
        for objet in [
            Objet::Ligne(Ligne::default()),
            Objet::Aplat(Aplat::default()),
            Objet::Bande(BandeCyclable::default()),
        ] {
            let p = peindre(&devant, objet, 50.0);
            let ruban: Vec<_> = p.sommets.iter().filter(|s| s.motif < 0.0).collect();
            let nord_min = ruban.iter().map(|s| nord(s)).fold(f32::INFINITY, f32::min);
            assert!(
                nord_min <= -(PROLONGEMENT_VERS_VEHICULE as f32),
                "{objet:?} : nord_min={nord_min}"
            );
            assert!(
                ruban.iter().any(|s| nord(s).abs() < 0.6 && s.opacite > 0.9),
                "{objet:?} : opacité au droit du véhicule insuffisante"
            );
        }
        let bornee = Ligne {
            debut: Some(12.0),
            ..Ligne::default()
        };
        let p = peindre(&devant, Objet::Ligne(bornee), 50.0);
        assert!(p.sommets.iter().all(|s| proche(s.forme[2], 0.0)));
        assert!(p.sommets.iter().all(|s| nord(s) >= 11.0));
    }

    #[test]
    fn dans_un_virage_le_ruban_reste_a_decalage_constant() {
        let points: Vec<_> = (0..8)
            .map(|k| sur_la_route(Some(80.0), f64::from(k) * 10.0))
            .collect();
        let reference = Reference::nouvelle(&points, 0.0).expect("référence");
        let ligne = Ligne {
            decalage: -2.0,
            ..Ligne::default()
        };
        let p = peindre(&reference, Objet::Ligne(ligne), 100.0);
        for s in &p.sommets {
            let sol = point(f64::from(s.direction[0]), f64::from(nord(s)));
            let (_, decalage) = reference.courbe().projeter(sol);
            assert!((decalage - (-2.0 + f64::from(s.e))).abs() < 1e-3, "{s:?}");
        }
    }

    #[test]
    fn un_aplat_demesure_est_borne_et_une_largeur_invalide_est_ignoree() {
        for largeur in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            let p = peindre(
                &bord(3.0),
                Objet::Aplat(Aplat {
                    largeur,
                    ..Aplat::default()
                }),
                50.0,
            );
            assert!(p.vide() && p.indices.is_empty(), "largeur={largeur}");
        }
        let p = peindre(
            &bord(3.0),
            Objet::Aplat(Aplat {
                largeur: 1e7,
                ..Aplat::default()
            }),
            50.0,
        );
        assert!(!p.vide());
        assert!(p.sommets.len() < 100_000, "sommets={}", p.sommets.len());
    }
}
