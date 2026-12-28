// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Calcul d'une saisie : sol calé sur les traits, ligne de référence, bord opposé, et ce qui se trace dans la photo.
//! Les tracés sont gardés en directions de la photo : tourner la vue ne les recalcule pas.

use std::sync::{Arc, Weak};

use coeur::dessus::contour::{COLONNES, Contour};
use coeur::dessus::pose::PoseDessus;
use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::couloir::Couloir;
use coeur::simulation::courbe::Courbe;
use coeur::simulation::effacement::{Compte, Effacement, Gomme, Terrain, effacer};
use coeur::simulation::masque::{Masquage, Masque};
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{Objet, ObjetPose};
use coeur::simulation::peinture::Peinture;
use coeur::simulation::reference::{EcartAuBord, Reference, points_au_sol};
use coeur::simulation::sol::SolSimulation;
use coeur::simulation::traits::{CalageTraits, Modulation, RefusCalage, caler_sur_les_traits};

use crate::photo::rendu_photo::Image;
use crate::simulation::enrobe::couleur_de_l_enrobe;
use crate::simulation::signaux::Dresses;
use crate::simulation::source::{angle_d_un_texel, lecteur};

/// Pas (m) des points de la ligne tracée, et pas plus fin près de la caméra, sous [`PROCHE`].
const PAS: f64 = 0.5;
const PAS_PROCHE: f64 = 0.25;
const PROCHE: f64 = 15.0;
/// Écart (m) entre les traits transversaux.
const ECART_DES_TRANSVERSAUX: f64 = 10.0;
/// Distances (m) auxquelles la largeur est donnée avec son incertitude.
pub const DISTANCES_DES_LARGEURS: [f64; 4] = [10.0, 30.0, 60.0, 100.0];

/// Ce dont un calcul dépend : il n'est refait que si cela change.
#[derive(Clone, Debug)]
pub struct Entrees {
    pub photo: String,
    pub pose: PoseDessus,
    pub couloir: Option<Arc<Couloir>>,
    pub contour: Contour,
    pub modulation: Modulation,
    pub traits: Vec<Direction>,
    pub bord: Vec<Direction>,
}

impl PartialEq for Entrees {
    fn eq(&self, autre: &Self) -> bool {
        let meme_relief = match (&self.couloir, &autre.couloir) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        meme_relief
            && self.photo == autre.photo
            && self.pose == autre.pose
            && self.contour == autre.contour
            && self.modulation == autre.modulation
            && self.traits == autre.traits
            && self.bord == autre.bord
    }
}

/// Un point d'un tracé.
#[derive(Clone, Copy, Debug)]
pub struct Sommet {
    /// `None` : sous le véhicule.
    pub direction: Option<Direction>,
    /// Plus près que la distance fiable du sol.
    pub fiable: bool,
}

/// Trait en travers, entre la ligne de référence et le tracé de contrôle.
#[derive(Clone, Debug)]
pub struct Transversal {
    /// Distance (m) le long de la ligne depuis le droit de la caméra.
    pub distance: f64,
    /// De la ligne de référence au tracé de contrôle.
    pub sommets: Vec<Sommet>,
}

/// Largeur de chaussée (m) à une distance donnée, et son incertitude (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Largeur {
    pub metres: f64,
    pub incertitude: f64,
}

/// Ce qui dépend du tracé de contrôle : son décalage, ou le bord opposé cliqué.
#[derive(Clone, Debug, Default)]
pub struct Traces {
    pub decalage: f64,
    pub ligne: Vec<Sommet>,
    pub controle: Vec<Sommet>,
    pub transversaux: Vec<Transversal>,
    /// Largeur à chacune des [`DISTANCES_DES_LARGEURS`] ; `None` au-delà de la distance fiable, hors des bords
    /// cliqués, ou sans ligne de référence.
    pub largeurs: [Option<Largeur>; 4],
}

/// De quoi une peinture dépend, outre le calcul entier.
#[derive(PartialEq)]
struct Peinte {
    objets: Vec<ObjetPose>,
    u_cm: f64,
    decalage: f64,
    bord_oppose: Vec<Direction>,
}

/// Les effacements calculés, et ce dont ils dépendent.
struct Efface {
    effacements: Vec<Effacement>,
    bord_oppose: Vec<Direction>,
    image: Weak<Image>,
    /// Triangles des effacements visibles ; `None` s'il n'y en a pas.
    gomme: Option<Arc<Gomme>>,
    /// Un par effacement.
    comptes: Vec<Compte>,
}

/// Résultat d'une saisie.
pub struct Calcul {
    pub entrees: Entrees,
    /// Calé sur les traits s'ils le permettent.
    pub sol: SolSimulation,
    /// `None` : aucun trait cliqué.
    pub calage: Option<Result<CalageTraits, RefusCalage>>,
    pub distance_fiable: f64,
    pub reference: Option<Reference>,
    /// Clics du bord qui ne touchent pas le sol.
    pub hors_du_sol: usize,
    /// Clics du bord opposé, hors des [`Entrees`] : les changer ne refait ni le calage ni la ligne de référence.
    clics_opposes: Vec<Direction>,
    /// Bord opposé cliqué ; `None` : le tracé de contrôle est parallèle à la ligne de référence.
    pub bord_oppose: Option<Courbe>,
    pub hors_du_sol_oppose: usize,
    pub traces: Traces,
    /// Marquage à peindre ; `None` sans référence ou sans objet visible.
    pub peinture: Option<Arc<Peinture>>,
    /// Ce dont [`Calcul::peinture`] est faite.
    peinte: Option<Peinte>,
    /// Les panneaux dressés.
    pub dresses: Dresses,
    efface: Option<Efface>,
    /// Les masques et leur maillage.
    masque: Option<(Vec<Masque>, Arc<Masquage>)>,
    /// Couleur de l'enrobé, et l'image où elle a été lue.
    enrobe: Option<(Weak<Image>, [f32; 3])>,
}

/// Abscisse de la courbe au droit de la caméra, et côté de la chaussée (−1 à gauche de la ligne, +1 à droite).
pub fn place_de_la_camera(reference: &Reference) -> (f64, f64) {
    let (droit, ecart) = reference.courbe().projeter(PointLocal {
        est: 0.0,
        nord: 0.0,
    });
    (droit, if ecart < 0.0 { -1.0 } else { 1.0 })
}

/// Abscisses des points de la ligne tracée, bouts compris ; `droit` : celle du droit de la caméra.
fn abscisses(longueur: f64, droit: f64) -> Vec<f64> {
    let mut s = 0.0;
    let mut toutes = Vec::new();
    while s < longueur {
        toutes.push(s);
        s += if (s - droit).abs() < PROCHE {
            PAS_PROCHE
        } else {
            PAS
        };
    }
    toutes.push(longueur);
    toutes
}

impl Calcul {
    pub fn nouveau(entrees: Entrees, decalage: f64, bord_oppose: &[Direction]) -> Self {
        let depart = SolSimulation::nouveau(entrees.pose, entrees.couloir.clone());
        let calage = (!entrees.traits.is_empty())
            .then(|| caler_sur_les_traits(&depart, &entrees.traits, entrees.modulation));
        let sol = match &calage {
            Some(Ok(calage)) => depart.avec_calage(calage),
            _ => depart,
        };
        let (points, hors_du_sol) = points_au_sol(&sol, &entrees.bord);
        let mut calcul = Self {
            distance_fiable: sol.distance_fiable(),
            reference: Reference::nouvelle(&points, entrees.pose.cap),
            entrees,
            sol,
            calage,
            hors_du_sol,
            clics_opposes: Vec::new(),
            bord_oppose: None,
            hors_du_sol_oppose: 0,
            traces: Traces::default(),
            peinture: None,
            peinte: None,
            dresses: Dresses::default(),
            efface: None,
            masque: None,
            enrobe: None,
        };
        calcul.poser_le_bord_oppose(bord_oppose);
        calcul.tracer(decalage);
        calcul
    }

    /// Retrace seulement si le décalage ou le bord opposé ont changé.
    pub fn regler_le_controle(&mut self, decalage: f64, bord_oppose: &[Direction]) {
        let autre_bord = self.clics_opposes != bord_oppose;
        if autre_bord {
            self.poser_le_bord_oppose(bord_oppose);
        }
        if autre_bord || self.traces.decalage != decalage {
            self.tracer(decalage);
        }
    }

    fn poser_le_bord_oppose(&mut self, clics: &[Direction]) {
        let (points, hors_du_sol) = points_au_sol(&self.sol, clics);
        self.clics_opposes = clics.to_vec();
        self.bord_oppose = Courbe::par(&points);
        self.hors_du_sol_oppose = hors_du_sol;
    }

    /// Refait le maillage du marquage seulement si les objets, u ou les bords ont changé ; le sol et la ligne de
    /// référence ne changent qu'avec le calcul entier.
    pub fn peindre(&mut self, objets: &[ObjetPose], u_cm: f64) {
        // Un panneau ne change rien au marquage : le déplacer ne le repeint pas
        let voulue = Peinte {
            objets: objets
                .iter()
                .filter(|pose| !matches!(pose.objet, Objet::Panneau(_)))
                .copied()
                .collect(),
            u_cm,
            decalage: self.traces.decalage,
            bord_oppose: self.clics_opposes.clone(),
        };
        if self.peinte.as_ref() == Some(&voulue) {
            return;
        }
        self.peinte = Some(voulue);
        self.peinture = self
            .reference
            .as_ref()
            .filter(|_| objets.iter().any(|pose| pose.visible))
            .zip(self.milieu(objets, u_cm))
            .map(|(reference, milieu)| {
                let fiable = self.distance_fiable;
                Peinture::nouvelle(&self.sol, reference, &milieu, objets, u_cm, fiable)
            })
            .filter(|peinture| !peinture.vide())
            .map(Arc::new);
    }

    /// Le milieu de la chaussée, les bandes visibles de `objets` ôtées ; `None` sans ligne de référence.
    pub fn milieu(&self, objets: &[ObjetPose], u_cm: f64) -> Option<Milieu> {
        let reference = self.reference.as_ref()?;
        let oppose = self.bord_oppose.as_ref();
        let parallele = self.traces.decalage;
        Some(Milieu::nouveau(reference, oppose, parallele, objets, u_cm))
    }

    /// Refait les effacements seulement s'ils ont changé, eux, le bord opposé ou l'image.
    pub fn effacer(&mut self, effacements: &[Effacement], image: Option<&Arc<Image>>) {
        let lue_dans = image.map_or_else(Weak::new, Arc::downgrade);
        let a_jour = self.efface.as_ref().is_some_and(|fait| {
            fait.effacements == effacements
                && fait.bord_oppose == self.clics_opposes
                && fait.image.ptr_eq(&lue_dans)
        });
        if a_jour {
            return;
        }
        let Some(reference) = self.reference.as_ref().filter(|_| !effacements.is_empty()) else {
            self.efface = None;
            return;
        };
        let image = image.map(Arc::as_ref);
        let lire = lecteur(image, &self.sol, self.entrees.contour);
        let terrain = Terrain {
            sol: &self.sol,
            reference,
            bord_oppose: self.bord_oppose.as_ref(),
            distance_fiable: self.distance_fiable,
            texel: angle_d_un_texel(image),
            lire: &lire,
        };
        let mut gomme = Gomme::default();
        let comptes = effacements
            .iter()
            .map(|effacement| effacer(&terrain, effacement, &mut gomme))
            .collect();
        self.efface = Some(Efface {
            effacements: effacements.to_vec(),
            bord_oppose: self.clics_opposes.clone(),
            image: lue_dans,
            gomme: (!gomme.indices.is_empty()).then(|| Arc::new(gomme)),
            comptes,
        });
    }

    /// Triangles à effacer.
    pub fn gomme(&self) -> Option<&Arc<Gomme>> {
        self.efface.as_ref()?.gomme.as_ref()
    }

    /// Ce que donne l'effacement de rang `rang`.
    pub fn compte(&self, rang: usize) -> Option<&Compte> {
        self.efface.as_ref()?.comptes.get(rang)
    }

    /// Le maillage des masques visibles, refait s'ils changent ; `None` sans rien à masquer.
    pub fn masquage(&mut self, masques: &[Masque]) -> Option<Arc<Masquage>> {
        if self
            .masque
            .as_ref()
            .is_none_or(|(faits, _)| faits != masques)
        {
            let masquage = Masquage::nouveau(masques, self.entrees.pose.cap);
            self.masque = Some((masques.to_vec(), Arc::new(masquage)));
        }
        let (_, masquage) = self.masque.as_ref()?;
        (!masquage.indices.is_empty()).then(|| Arc::clone(masquage))
    }

    /// Élévations du bord du véhicule de la photo, pour couper la simulation.
    pub fn vehicule(&self) -> Option<[f32; COLONNES]> {
        self.entrees.contour.elevations_du_vehicule()
    }

    /// Couleur de l'enrobé lue dans `image`, gardée tant que l'image ne change pas.
    pub fn enrobe(&mut self, image: Option<&Arc<Image>>) -> [f32; 3] {
        let lue_dans = image.map_or_else(Weak::new, Arc::downgrade);
        if let Some((gardee, couleur)) = &self.enrobe
            && gardee.ptr_eq(&lue_dans)
        {
            return *couleur;
        }
        let couleur = self.reference.as_ref().map_or_else(
            || crate::simulation::enrobe::SANS_IMAGE,
            |reference| {
                let image = image.map(Arc::as_ref);
                let camera = place_de_la_camera(reference);
                couleur_de_l_enrobe(image, &self.sol, reference, camera)
            },
        );
        self.enrobe = Some((lue_dans, couleur));
        couleur
    }

    /// Côté de la chaussée par rapport à la ligne de référence : −1 à gauche, +1 à droite.
    pub fn cote(&self) -> f64 {
        self.reference
            .as_ref()
            .map_or(1.0, |reference| place_de_la_camera(reference).1)
    }

    /// Abscisses des bouts de la ligne de référence, depuis le droit de la caméra.
    pub fn etendue(&self) -> Option<(f64, f64)> {
        let reference = self.reference.as_ref()?;
        let (droit, _) = place_de_la_camera(reference);
        Some((-droit, reference.courbe().longueur() - droit))
    }

    /// Abscisse (depuis le droit de la caméra) et décalage du point du sol vu dans cette direction.
    pub fn place_vue(&self, direction: Direction) -> Option<(f64, f64)> {
        let point = self.sol.point_de_la_direction(direction)?;
        let reference = self.reference.as_ref()?;
        let (s, decalage) = reference.courbe().projeter(point);
        Some((s - place_de_la_camera(reference).0, decalage))
    }

    /// Stations de `debut` à `fin` (depuis le droit de la caméra), aux décalages demandés à chaque abscisse.
    pub fn stations<const N: usize>(
        &self,
        debut: f64,
        fin: f64,
        decalages: impl Fn(f64) -> [f64; N],
    ) -> Vec<[Sommet; N]> {
        let Some(reference) = &self.reference else {
            return Vec::new();
        };
        let courbe = reference.courbe();
        let (droit, _) = place_de_la_camera(reference);
        let (de, a) = (droit + debut, droit + fin);
        let entre = abscisses(courbe.longueur(), droit)
            .into_iter()
            .filter(|&s| s > de && s < a);
        std::iter::once(de)
            .chain(entre)
            .chain([a])
            .map(|s| decalages(s - droit).map(|d| self.sommet(courbe.point(s, d))))
            .collect()
    }

    fn tracer(&mut self, decalage: f64) {
        let mut traces = Traces {
            decalage,
            ..Traces::default()
        };
        if let Some(reference) = &self.reference {
            let courbe = reference.courbe();
            let (droit, _) = place_de_la_camera(reference);
            let ecart = self
                .bord_oppose
                .as_ref()
                .map(|bord| EcartAuBord::nouveau(reference, bord));
            // Décalage du tracé de contrôle à une abscisse de la ligne ; `None` : bord opposé inconnu ici.
            let ecart_a = |s: f64| ecart.as_ref().map_or(Some(decalage), |e| e.a(s));
            let abscisses = abscisses(courbe.longueur(), droit);
            traces.ligne = self.le_long(courbe, 0.0, &abscisses);
            traces.controle = match &self.bord_oppose {
                Some(bord) => self.sommets(&bord.decalee(0.0, PAS_PROCHE)),
                None => self.le_long(courbe, decalage, &abscisses),
            };
            traces.transversaux = self.transversaux(courbe, droit, ecart_a);
            traces.largeurs = self.largeurs(droit, ecart_a);
        }
        self.traces = traces;
    }

    /// Sommets de la courbe aux abscisses données, à `decalage` m d'elle.
    fn le_long(&self, courbe: &Courbe, decalage: f64, abscisses: &[f64]) -> Vec<Sommet> {
        abscisses
            .iter()
            .map(|&s| self.sommet(courbe.point(s, decalage)))
            .collect()
    }

    fn sommets(&self, points: &[PointLocal]) -> Vec<Sommet> {
        points.iter().map(|&p| self.sommet(p)).collect()
    }

    /// Traits en travers, de la ligne de référence au tracé de contrôle, là où il est connu.
    fn transversaux(
        &self,
        courbe: &Courbe,
        droit: f64,
        ecart_a: impl Fn(f64) -> Option<f64>,
    ) -> Vec<Transversal> {
        (1..)
            .map(|k| f64::from(k) * ECART_DES_TRANSVERSAUX)
            .take_while(|distance| droit + distance <= courbe.longueur())
            .filter(|distance| droit + distance >= 0.0)
            .filter_map(|distance| {
                let ecart = ecart_a(droit + distance)?;
                let pas = (ecart.abs() / PAS).ceil().max(1.0) as u32;
                let sommets = (0..=pas)
                    .map(|i| {
                        let part = ecart * f64::from(i) / f64::from(pas);
                        self.sommet(courbe.point(droit + distance, part))
                    })
                    .collect();
                Some(Transversal { distance, sommets })
            })
            .collect()
    }

    fn largeurs(&self, droit: f64, ecart_a: impl Fn(f64) -> Option<f64>) -> [Option<Largeur>; 4] {
        DISTANCES_DES_LARGEURS.map(|distance| {
            let metres = ecart_a(droit + distance)?.abs();
            if distance > self.distance_fiable {
                return None;
            }
            let incertitude = self.sol.incertitude_largeur(metres, distance)?;
            Some(Largeur {
                metres,
                incertitude,
            })
        })
    }

    fn sommet(&self, p: PointLocal) -> Sommet {
        Sommet {
            direction: self.sol.direction_du_point(p),
            fiable: p.est.hypot(p.nord) <= self.distance_fiable,
        }
    }
}
