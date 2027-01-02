// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Calcul d'une saisie : sol calé sur les traits, ligne de référence, bord opposé, et ce qui se trace dans la photo.
//! Les tracés sont gardés en directions de la photo : tourner la vue ne les recalcule pas.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use coeur::dessus::contour::{COLONNES, Contour};
use coeur::dessus::pose::PoseDessus;
use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::couloir::Couloir;
use coeur::simulation::courbe::Courbe;
use coeur::simulation::effacement::{Compte, Copie, Effacement, Gomme, Terrain, effacer};
use coeur::simulation::masque::{Masquage, Masque};
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{Objet, ObjetPose};
use coeur::simulation::peinture::Peinture;
use coeur::simulation::rebouchage::{Trou, trous_de_la_bande};
use coeur::simulation::redressement::TraceDuBord;
use coeur::simulation::reference::{EcartAuBord, Reference, points_au_sol};
use coeur::simulation::repere_de_vue::RepereDeVue;
use coeur::simulation::sol::SolSimulation;
use coeur::simulation::tampon::{
    Contours, SourceDuTampon, Tampon, Tamponnage, Tamponne, tamponner,
};
use coeur::simulation::traits::{Allure, CalageTraits, RefusCalage, caler_sur_les_traits};

use crate::photo::rendu_photo::Image;
use coeur::simulation::trous::place;

use crate::simulation::enrobe::couleur_de_l_enrobe;
use crate::simulation::formes::FormesAuSol;
use crate::simulation::signaux::Dresses;
use crate::simulation::source::{
    angle_d_un_texel, direction_sous_le_vehicule, lecteur, lecteur_des_directions,
};

/// Pas (m) des points de la ligne tracée, et pas plus fin près de la caméra, sous [`PROCHE`].
const PAS: f64 = 0.5;
const PAS_PROCHE: f64 = 0.25;
const PROCHE: f64 = 15.0;
/// Écart (m) entre les traits transversaux près de la caméra, jusqu'à [`TRANSVERSAUX_PROCHES`].
const ECART_DES_TRANSVERSAUX_PROCHES: f64 = 5.0;
const TRANSVERSAUX_PROCHES: f64 = 30.0;
/// Écart (m) entre les traits transversaux au-delà de [`TRANSVERSAUX_PROCHES`].
const ECART_DES_TRANSVERSAUX: f64 = 10.0;
/// Distance (m) au-delà de laquelle ils s'espacent, et leur écart alors : choix de Visura, ils se toucheraient.
const TRANSVERSAUX_SERRES: f64 = 100.0;
const ECART_AU_LOIN: f64 = 50.0;
/// Distances (m) auxquelles la largeur est donnée avec son incertitude.
pub const DISTANCES_DES_LARGEURS: [f64; 4] = [10.0, 30.0, 60.0, 100.0];

/// Mailles par côté du panorama où se regroupent les places copiées : bien plus fines que les tuiles.
const PLACES_COPIEES: f64 = 256.0;
/// Distance (m) devant la caméra où se mesure la largeur qu'une autre vue reprend.
const LARGEUR_REPRISE_A: f64 = 10.0;

/// Ce dont un calcul dépend : il n'est refait que si cela change.
#[derive(Clone, Debug)]
pub struct Entrees {
    pub photo: String,
    pub pose: PoseDessus,
    pub couloir: Option<Arc<Couloir>>,
    pub contour: Contour,
    pub allure: Option<Allure>,
    pub traits: Vec<Direction>,
    pub bord: Vec<Direction>,
    pub trace: TraceDuBord,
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
            && self.allure == autre.allure
            && self.traits == autre.traits
            && self.bord == autre.bord
            && self.trace == autre.trace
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
    repere: RepereDeVue,
}

/// Les effacements calculés, et ce dont ils dépendent : un effacement inchangé n'est pas recalculé.
struct Efface {
    faits: Vec<Arc<LigneEffacee>>,
    bord_oppose: Vec<Direction>,
    image: Weak<Image>,
    /// Ceux qu'une pièce rebouchée efface.
    remplaces: Vec<bool>,
    /// Triangles des effacements visibles peints en entier ; `None` s'il n'y en a pas.
    gomme: Option<Arc<Gomme>>,
    /// Triangles des effacements qu'une pièce efface : peints sous le véhicule masqué.
    gomme_sous: Option<Arc<Gomme>>,
}

/// Ce que donne un effacement.
struct LigneEffacee {
    effacement: Effacement,
    gomme: Gomme,
    compte: Compte,
    /// Les trous à reboucher, s'il est visible : lus à chaque image, trop longs à refaire.
    trous: Vec<Trou>,
}

impl LigneEffacee {
    fn nouvelle(terrain: &Terrain<'_>, effacement: &Effacement) -> Self {
        let mut gomme = Gomme::default();
        let compte = effacer(terrain, effacement, &mut gomme);
        // Une ligne copiée d'à côté est interdite entière au rebouchage des autres
        let entiere = effacement.copie != Copie::Auto || effacement.toute_la_bande;
        let trous = if effacement.visible {
            trous_de_la_bande(terrain.sol, &compte.bords, &compte.lointains, entiere)
        } else {
            Vec::new()
        };
        Self {
            effacement: effacement.clone(),
            gomme,
            compte,
            trous,
        }
    }
}

/// Les tampons calculés, et ce dont ils dépendent : un tampon inchangé n'est pas recalculé.
struct Tamponnes {
    image: Weak<Image>,
    /// Ceux qu'une pièce rebouchée ôte : ils ne sont pas calculés.
    remplaces: Vec<bool>,
    faits: Vec<(Tampon, Arc<Tamponne>)>,
    /// Les maillages des tampons visibles, ensemble ; `None` s'il n'y en a pas.
    tamponnage: Option<Arc<Tamponnage>>,
    /// Places du panorama que copient ces maillages, au pas de [`PLACES_COPIEES`].
    copiees: Vec<(f64, f64)>,
}

/// Les places du panorama que copie `tamponnage`, sans répéter les voisines.
fn places_copiees(tamponnage: &Tamponnage) -> Vec<(f64, f64)> {
    let mailles: BTreeSet<[i64; 2]> = tamponnage
        .sommets
        .iter()
        .map(|sommet| {
            let (x, y) = place(sommet.source.map(f64::from));
            [x, y].map(|v| (v * PLACES_COPIEES).floor() as i64)
        })
        .collect();
    let centre = |rang: i64| (rang as f64 + 0.5) / PLACES_COPIEES;
    mailles
        .into_iter()
        .map(|[x, y]| (centre(x), centre(y)))
        .collect()
}

/// Résultat d'une saisie.
pub struct Calcul {
    pub entrees: Entrees,
    /// Calé sur les traits s'ils le permettent.
    pub sol: SolSimulation,
    /// `None` : aucun trait cliqué.
    pub calage: Option<Result<CalageTraits, RefusCalage>>,
    pub distance_fiable: f64,
    /// Distance (m) jusqu'où peindre ([`Reference::portee_de_peinture`]).
    portee_de_peinture: f64,
    pub reference: Option<Reference>,
    /// Plus grand écart (m) entre les clics du bord et la ligne de référence.
    pub ecart_aux_clics: Option<f64>,
    /// Clics du bord dans le ciel, ignorés.
    pub hors_du_sol: usize,
    /// Clics du bord opposé, hors des [`Entrees`] : les changer ne refait ni le calage ni la ligne de référence.
    clics_opposes: Vec<Direction>,
    /// Bord opposé cliqué ; `None` : le tracé de contrôle est parallèle à la ligne de référence.
    pub bord_oppose: Option<Courbe>,
    /// Son écart à la ligne de référence, lu plusieurs fois par image et long à calculer.
    ecart: Option<Arc<EcartAuBord>>,
    pub hors_du_sol_oppose: usize,
    pub traces: Traces,
    /// Marquage à peindre ; `None` sans référence ou sans objet visible.
    pub peinture: Option<Arc<Peinture>>,
    /// Ce dont [`Calcul::peinture`] est faite.
    peinte: Option<Peinte>,
    /// Contours des objets au sol, pour la souris.
    pub formes: RefCell<FormesAuSol>,
    /// Les panneaux dressés.
    pub dresses: Dresses,
    efface: Option<Efface>,
    tamponnes: Option<Tamponnes>,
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
            .then(|| caler_sur_les_traits(&depart, &entrees.traits, entrees.allure));
        let sol = match &calage {
            Some(Ok(calage)) => depart.avec_calage(calage),
            _ => depart,
        };
        let au_sol = points_au_sol(&sol, &entrees.bord);
        let (cap, hauteur) = (entrees.pose.cap, sol.hauteur_camera());
        let reference = Reference::du_bord(&au_sol.points, cap, entrees.trace, hauteur)
            .and_then(|r| au_sol.couper_la_reference(r));
        let distance_fiable = sol.distance_fiable();
        let portee_de_peinture = reference.as_ref().map_or(distance_fiable, |r| {
            r.portee_de_peinture(&au_sol.points, cap, distance_fiable)
        });
        let proches = au_sol.proches();
        let hors_du_sol = au_sol.ignores;
        let mut calcul = Self {
            distance_fiable,
            portee_de_peinture,
            ecart_aux_clics: reference.as_ref().map(|r| r.ecart_aux_clics(&proches)),
            reference,
            entrees,
            sol,
            calage,
            hors_du_sol,
            clics_opposes: Vec::new(),
            bord_oppose: None,
            ecart: None,
            hors_du_sol_oppose: 0,
            traces: Traces::default(),
            peinture: None,
            peinte: None,
            formes: RefCell::default(),
            dresses: Dresses::default(),
            efface: None,
            tamponnes: None,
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
        let au_sol = points_au_sol(&self.sol, clics);
        self.clics_opposes = clics.to_vec();
        let hauteur = self.sol.hauteur_camera();
        self.bord_oppose = Courbe::du_bord(&au_sol.points, self.entrees.trace, hauteur)
            .and_then(|bord| au_sol.couper(bord));
        self.ecart = self
            .reference
            .as_ref()
            .zip(self.bord_oppose.as_ref())
            .map(|(reference, bord)| Arc::new(EcartAuBord::nouveau(reference, bord)));
        self.hors_du_sol_oppose = au_sol.ignores;
    }

    /// Décalage (m) du bord opposé cliqué, positif à droite, au plus près de [`LARGEUR_REPRISE_A`] devant la caméra ;
    /// `None` sans bord opposé.
    pub fn ecart_au_bord_oppose(&self) -> Option<f64> {
        let (reference, ecart) = self.reference.as_ref().zip(self.ecart.as_ref())?;
        let (droit, _) = place_de_la_camera(reference);
        (0..=100)
            .map(f64::from)
            .flat_map(|k| [LARGEUR_REPRISE_A + k, LARGEUR_REPRISE_A - k])
            .find_map(|distance| ecart.a(droit + distance))
    }

    /// Refait le maillage du marquage seulement si les objets, u ou les bords ont changé ; le sol et la ligne de
    /// référence ne changent qu'avec le calcul entier.
    pub fn peindre(&mut self, objets: &[ObjetPose], u_cm: f64, repere: RepereDeVue) {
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
            repere,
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
                let portee = self.portee_de_peinture;
                Peinture::nouvelle(&self.sol, reference, &milieu, objets, u_cm, portee, repere)
            })
            .filter(|peinture| !peinture.vide())
            .map(Arc::new);
    }

    /// Le milieu de la chaussée, les bandes visibles de `objets` ôtées ; `None` sans ligne de référence.
    pub fn milieu(&self, objets: &[ObjetPose], u_cm: f64) -> Option<Milieu> {
        let reference = self.reference.as_ref()?;
        let ecart = self.ecart.clone();
        let parallele = self.traces.decalage;
        Some(Milieu::nouveau(reference, ecart, parallele, objets, u_cm))
    }

    /// Recalcule les seuls effacements qui ont changé, ou tous si le bord opposé ou l'image ont changé.
    pub fn effacer(
        &mut self,
        effacements: &[Effacement],
        image: Option<&Arc<Image>>,
        remplaces: &[bool],
    ) {
        let lue_dans = image.map_or_else(Weak::new, Arc::downgrade);
        let anciens = self
            .efface
            .take()
            .filter(|fait| fait.bord_oppose == self.clics_opposes && fait.image.ptr_eq(&lue_dans));
        let a_jour = anciens.as_ref().is_some_and(|fait| {
            fait.remplaces == remplaces && fait.faits.iter().map(|f| &f.effacement).eq(effacements)
        });
        if a_jour {
            self.efface = anciens;
            return;
        }
        let Some(reference) = self.reference.as_ref().filter(|_| !effacements.is_empty()) else {
            return;
        };
        let image = image.map(Arc::as_ref);
        let lire = lecteur(image, &self.sol, self.entrees.contour);
        let terrain = Terrain {
            sol: &self.sol,
            reference,
            ecart: self.ecart.as_deref(),
            distance_fiable: self.distance_fiable,
            texel: angle_d_un_texel(image),
            lire: &lire,
        };
        let deja = |effacement: &Effacement| {
            let mut anciens = anciens.iter().flat_map(|a| &a.faits);
            anciens.find(|f| f.effacement == *effacement).cloned()
        };
        let faits: Vec<Arc<LigneEffacee>> = effacements
            .iter()
            .map(|e| deja(e).unwrap_or_else(|| Arc::new(LigneEffacee::nouvelle(&terrain, e))))
            .collect();
        let (mut gomme, mut gomme_sous) = (Gomme::default(), Gomme::default());
        for (rang, ligne) in faits.iter().enumerate() {
            let remplace = remplaces.get(rang).is_some_and(|&r| r);
            let cible = if remplace {
                &mut gomme_sous
            } else {
                &mut gomme
            };
            cible.ajouter(&ligne.gomme);
        }
        let garder = |gomme: Gomme| (!gomme.indices.is_empty()).then(|| Arc::new(gomme));
        self.efface = Some(Efface {
            faits,
            bord_oppose: self.clics_opposes.clone(),
            image: lue_dans,
            remplaces: remplaces.to_vec(),
            gomme: garder(gomme),
            gomme_sous: garder(gomme_sous),
        });
    }

    /// Triangles à effacer.
    pub fn gomme(&self) -> Option<&Arc<Gomme>> {
        self.efface.as_ref()?.gomme.as_ref()
    }

    /// Triangles à effacer sous le seul véhicule masqué.
    pub fn gomme_sous_le_vehicule(&self) -> Option<&Arc<Gomme>> {
        self.efface.as_ref()?.gomme_sous.as_ref()
    }

    /// Les trous que l'effacement visible de rang `rang` donne à reboucher ; aucun tant qu'il n'est pas calculé.
    pub fn trous_de_l_effacement(&self, rang: usize) -> &[Trou] {
        self.efface
            .as_ref()
            .and_then(|efface| efface.faits.get(rang))
            .map_or(&[], |ligne| ligne.trous.as_slice())
    }

    /// Ce que donne l'effacement de rang `rang`.
    pub fn compte(&self, rang: usize) -> Option<&Compte> {
        let ligne = self.efface.as_ref()?.faits.get(rang)?;
        Some(&ligne.compte)
    }

    /// Recalcule les seuls tampons qui ont changé, eux ou l'image.
    pub fn tamponner(
        &mut self,
        tampons: &[Tampon],
        image: Option<&Arc<Image>>,
        remplaces: &[bool],
    ) {
        let lue_dans = image.map_or_else(Weak::new, Arc::downgrade);
        let a_jour = self.tamponnes.as_ref().is_some_and(|fait| {
            fait.image.ptr_eq(&lue_dans)
                && fait.remplaces == remplaces
                && fait.faits.iter().map(|(t, _)| t).eq(tampons)
        });
        if a_jour {
            return;
        }
        // Un contour ou une visibilité changée peut gêner tous les autres tampons
        let anciens = self.tamponnes.take().filter(|t| {
            let etats = t.faits.iter().map(|(t, _)| (t.visible, &t.points));
            t.image.ptr_eq(&lue_dans)
                && t.remplaces == remplaces
                && etats.eq(tampons.iter().map(|t| (t.visible, &t.points)))
        });
        let cap = self.entrees.pose.cap;
        let lire = lecteur_des_directions(image.map(Arc::as_ref), cap, self.entrees.contour);
        let faits: Vec<(Tampon, Arc<Tamponne>)> = tampons
            .iter()
            .enumerate()
            .map(|(rang, tampon)| {
                if remplaces.get(rang).is_some_and(|&r| r) {
                    return (tampon.clone(), Arc::default());
                }
                let deja = anciens.iter().flat_map(|a| &a.faits);
                let fait = deja
                    .filter(|(fait, _)| fait == tampon)
                    .map(|(_, donne)| Arc::clone(donne))
                    .next()
                    .unwrap_or_else(|| {
                        let touches_vehicule = tampon
                            .points
                            .iter()
                            .any(|&d| direction_sous_le_vehicule(self.entrees.contour, cap, d));
                        let source_sous_vehicule = if let SourceDuTampon::Decalage {
                            cap: dc,
                            elevation: de,
                        } = tampon.source
                        {
                            tampon.points.iter().any(|&d| {
                                direction_sous_le_vehicule(
                                    self.entrees.contour,
                                    cap,
                                    Direction {
                                        cap: d.cap + dc,
                                        elevation: d.elevation + de,
                                    },
                                )
                            })
                        } else {
                            false
                        };
                        let neutre = |_: Direction| Some([0.5; 3]);
                        let mut resultat = if tampon.source != SourceDuTampon::Auto
                            && (touches_vehicule || source_sous_vehicule)
                        {
                            tamponner(tampon, cap, &neutre)
                        } else {
                            let autres = tampons
                                .iter()
                                .enumerate()
                                .filter(|&(r, t)| r != rang && t.visible);
                            let autres = Contours::nouveaux(autres.map(|(_, t)| t), cap);
                            let lire = |d| lire(d).filter(|_| !autres.contiennent(d));
                            let mut fait = tamponner(tampon, cap, &lire);
                            if touches_vehicule && tampon.source == SourceDuTampon::Auto {
                                if fait.sans_source {
                                    let largeur = largeur_en_cap(&tampon.points);
                                    let repli = Tampon {
                                        source: SourceDuTampon::Decalage {
                                            cap: largeur,
                                            elevation: 0.0,
                                        },
                                        ..tampon.clone()
                                    };
                                    fait = tamponner(&repli, cap, &neutre);
                                } else {
                                    fait.source_genee = false;
                                }
                            }
                            fait
                        };
                        if touches_vehicule || source_sous_vehicule {
                            resultat.source_genee = false;
                        }
                        Arc::new(resultat)
                    });
                (tampon.clone(), fait)
            })
            .collect();
        let mut ensemble = Tamponnage::default();
        for (_, donne) in faits.iter().filter(|(tampon, _)| tampon.visible) {
            ensemble.ajouter(&donne.maillage);
        }
        self.tamponnes = Some(Tamponnes {
            image: lue_dans,
            remplaces: remplaces.to_vec(),
            faits,
            copiees: places_copiees(&ensemble),
            tamponnage: (!ensemble.indices.is_empty()).then(|| Arc::new(ensemble)),
        });
    }

    /// Triangles des tampons visibles.
    pub fn tamponnage(&self) -> Option<&Arc<Tamponnage>> {
        self.tamponnes.as_ref()?.tamponnage.as_ref()
    }

    /// Places du panorama que copient les tampons visibles : leurs tuiles HD sont utiles même hors de la vue.
    pub fn places_copiees(&self) -> &[(f64, f64)] {
        self.tamponnes.as_ref().map_or(&[], |t| &t.copiees)
    }

    /// Ce que donne le tampon de rang `rang`.
    pub fn tamponne(&self, rang: usize) -> Option<&Tamponne> {
        self.tamponnes
            .as_ref()?
            .faits
            .get(rang)
            .map(|(_, donne)| donne.as_ref())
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

    /// Élévations du bord du véhicule de la photo, sans marge ni plancher, pour le rebouchage.
    pub fn vehicule(&self) -> Option<[f32; COLONNES]> {
        self.entrees.contour.elevations_du_vehicule()
    }

    /// Contour du véhicule pour la coupe au rendu GPU (marge de montage et plancher latéral compris) :
    /// évite que la peinture, les effacements ou les tampons ne recouvrent la carrosserie quand le véhicule est visible.
    pub fn coupe_du_vehicule(&self) -> Option<[f32; COLONNES]> {
        self.entrees.contour.pour_le_shader()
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
            let ecart = self.ecart.as_deref();
            // Décalage du tracé de contrôle à une abscisse de la ligne ; `None` : bord opposé inconnu ici.
            let ecart_a = |s: f64| ecart.map_or(Some(decalage), |e| e.a(s));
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
            .map(|k| f64::from(k) * ECART_DES_TRANSVERSAUX_PROCHES)
            .take_while(|distance| droit + distance <= courbe.longueur())
            .filter(|distance| droit + distance >= 0.0)
            .filter(|distance| {
                *distance <= TRANSVERSAUX_PROCHES
                    || (*distance <= TRANSVERSAUX_SERRES
                        && distance % ECART_DES_TRANSVERSAUX == 0.0)
                    || distance % ECART_AU_LOIN == 0.0
            })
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

/// Largeur en cap (degrés) d'un tampon, avec une petite marge pour ne pas recopier l'objet lui-même.
fn largeur_en_cap(points: &[Direction]) -> f64 {
    let Some(origine) = points.first().map(|p| p.cap) else {
        return 4.0;
    };
    let (mut min, mut max) = (0.0_f64, 0.0_f64);
    for p in &points[1..] {
        let ecart = (p.cap - origine + 180.0).rem_euclid(360.0) - 180.0;
        min = min.min(ecart);
        max = max.max(ecart);
    }
    ((max - min) * 1.2).max(4.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesures::mesure_largeur::essais::{fiche, posee};
    use crate::simulation::EtatCalage;
    use coeur::dessus::contour::CLIO_5_BLANCHE;

    #[test]
    fn un_tampon_auto_sous_le_vehicule_se_replie_sans_erreur() {
        let photo = fiche("test", 0.0);
        let entrees = Entrees {
            photo: "test".to_owned(),
            pose: posee(&photo, 1.9, EtatCalage::Calee).pose,
            couloir: None,
            contour: Contour::Releve(&CLIO_5_BLANCHE),
            allure: None,
            traits: Vec::new(),
            bord: Vec::new(),
            trace: TraceDuBord::Redresse,
        };
        let mut calcul = Calcul::nouveau(entrees, 0.0, &[]);
        let tampon = Tampon {
            points: vec![
                Direction {
                    cap: -2.0,
                    elevation: -55.0,
                },
                Direction {
                    cap: 2.0,
                    elevation: -55.0,
                },
                Direction {
                    cap: 2.0,
                    elevation: -50.0,
                },
                Direction {
                    cap: -2.0,
                    elevation: -50.0,
                },
            ],
            source: SourceDuTampon::Auto,
            visible: true,
        };
        calcul.tamponner(&[tampon], None, &[false]);
        let fait = calcul.tamponne(0).expect("tampon calculé");
        assert!(!fait.sans_source);
        assert!(!fait.source_genee);
        assert!(!fait.maillage.indices.is_empty());
    }

    #[test]
    fn deplacer_une_ligne_effacee_ne_recalcule_pas_les_autres() {
        let (simulation, _) = crate::simulation::essais::scene();
        let entrees = simulation.calcul.expect("calcul").entrees;
        let ligne = |cap: f64| Effacement {
            points: [(cap, -14.0), (cap * 0.4, -5.0)]
                .map(|(cap, elevation)| Direction { cap, elevation })
                .to_vec(),
            ..Effacement::default()
        };
        let mut calcul = Calcul::nouveau(entrees.clone(), 3.0, &[]);
        calcul.effacer(&[ligne(8.0), ligne(3.0)], None, &[false; 2]);
        let faits = |c: &Calcul| c.efface.as_ref().expect("effacements").faits.clone();
        let avant = faits(&calcul);
        let deplacees = [ligne(9.0), ligne(3.0)];
        calcul.effacer(&deplacees, None, &[false; 2]);
        let apres = faits(&calcul);
        assert!(!Arc::ptr_eq(&avant[0], &apres[0]), "déplacée");
        assert!(Arc::ptr_eq(&avant[1], &apres[1]), "inchangée");

        let mut neuf = Calcul::nouveau(entrees, 3.0, &[]);
        neuf.effacer(&deplacees, None, &[false; 2]);
        assert!(neuf.gomme().is_some_and(|g| !g.indices.is_empty()));
        assert_eq!(calcul.gomme(), neuf.gomme());

        // Le bord opposé borne la bande : tout est refait
        let bord = [(20.0, -14.0), (8.0, -5.0)];
        let bord = bord.map(|(cap, elevation)| Direction { cap, elevation });
        calcul.regler_le_controle(3.0, &bord);
        calcul.effacer(&deplacees, None, &[false; 2]);
        assert!(!Arc::ptr_eq(&apres[1], &faits(&calcul)[1]), "autre bord");
    }
}
