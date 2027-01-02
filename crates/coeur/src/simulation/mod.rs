// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Simulation d'aménagements : poser des objets sur le sol d'une photo 360°, jusqu'à 100 m environ
//! (`docs/SIMULATION.md`). Repère : mètres (est, nord) depuis la caméra ; directions brutes (avant correction de
//! l'inclinaison).
//!
//! Un fichier par rôle :
//! - [`courbe`] : courbe lisse passant par des points ;
//! - [`direction`] : panneaux à texte saisi (agglomération, lieu-dit, flèches, hameaux) ;
//! - [`couloir`] : relief le long de la route, lu au LiDAR HD ;
//! - [`sol`] : sol vu de la caméra, correction du tangage et de la hauteur, incertitude ;
//! - [`traits`] : calage sur les traits d'une ligne discontinue ;
//! - [`redressement`] : bord cliqué redressé, à la précision des clics ;
//! - [`reference`] : ligne de référence cliquée par l'utilisateur ;
//! - [`repere_de_vue`] : place d'une photo dans un aménagement partagé entre plusieurs vues ;
//! - [`lignes`] : types de lignes de marquage ;
//! - [`objets`] : ce que l'utilisateur pose sur le sol ;
//! - [`manipulation`] : duplication, pas du clavier, rotation à la souris et cote au bord ;
//! - [`milieu`] : milieu de la largeur laissée aux voitures, où s'appuie un axe ;
//! - [`peinture`] : maillage des marquages à dessiner sur la photo ;
//! - [`effacement`] : anciennes lignes couvertes par l'enrobé voisin ;
//! - [`masque`] : contours où la photo repasse devant ;
//! - [`tampon`] : objets ôtés de la photo, recouverts par la photo prise à côté ;
//! - [`trous`], [`rebouchage`] et [`retirer`] : objets ôtés et lignes effacées, rebouchés d'après les alentours ;
//! - [`modeles`] : catalogue des panneaux ;
//! - [`cadrage`] : cadre 16:9 de l'export dans la vue affichée ;
//! - [`catalogue`] : recherche d'un panneau et panneaux proposés ;
//! - [`enrobe`] : couleur ordinaire de l'enrobé relevée à côté de la ligne de référence ;
//! - [`panneau`] : géométrie et maillage des panneaux, des mâts et de leurs ombres ;
//! - [`soleil`] : position du soleil à l'instant de la photo ;
//! - [`traces`] : tracés de contrôle, stations, largeurs et formes au sol ;
//! - [`alertes`] : règles d'implantation qu'un panneau ne suit pas.

pub mod alertes;
pub mod cadrage;
pub mod catalogue;
pub mod couloir;
pub mod courbe;
pub mod direction;
pub mod effacement;
pub mod enrobe;
pub mod ligne_peinte;
pub mod lignes;
pub mod manipulation;
pub mod masque;
pub mod milieu;
pub mod modeles;
pub mod objets;
pub mod panneau;
pub mod peinture;
pub mod rebouchage;
pub mod redressement;
pub mod reference;
pub mod repere_de_vue;
pub mod retirer;
pub mod sol;
pub mod soleil;
pub mod tampon;
pub mod traces;
pub mod traits;
pub mod trous;

/// Poids du rouge, du vert et du bleu dans la luminance (UIT-R BT.709).
const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Luminance relative (UIT-R BT.709) d'une couleur RVB linéaire ou sRVB normalisée.
pub(crate) fn luminance(couleur: [f32; 3]) -> f32 {
    couleur[0] * LUMINANCE[0] + couleur[1] * LUMINANCE[1] + couleur[2] * LUMINANCE[2]
}

#[cfg(test)]
mod essais;
