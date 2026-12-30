// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Motifs de marquage (`assets/simulation/`, voir son `SOURCES.md`), rastérisés une fois par séance : la part peinte de
//! chaque texel, et ses réductions successives pour le regard de loin.

use std::sync::LazyLock;

use coeur::simulation::objets::Motif;
use resvg::{tiny_skia, usvg};

/// Taille (texels) d'une couche : choix de Visura, sous la limite de la voie GL, et plus fine que la photo ne montre.
pub const LARGEUR: u32 = 256;
pub const HAUTEUR: u32 = 512;
/// Niveaux de réduction, de 256 × 512 à 1 × 1.
pub const NIVEAUX: u32 = HAUTEUR.ilog2() + 1;

/// Part peinte (0 à 255) d'un motif étiré sur toute la couche, à chaque niveau, ligne par ligne depuis le haut.
pub struct MotifPeint {
    pub niveaux: Vec<Vec<u8>>,
}

/// Les motifs, dans l'ordre de [`Motif::TOUS`].
pub static MOTIFS: LazyLock<Vec<MotifPeint>> =
    LazyLock::new(|| Motif::TOUS.iter().map(|&motif| peindre(motif)).collect());

/// Largeur et hauteur (texels) du niveau `niveau`.
pub fn taille(niveau: u32) -> (u32, u32) {
    ((LARGEUR >> niveau).max(1), (HAUTEUR >> niveau).max(1))
}

/// Dessin embarqué d'un motif, celui de [`Motif::fichier`].
fn dessin(motif: Motif) -> &'static str {
    macro_rules! embarque {
        ($fichier:literal) => {
            include_str!(concat!("../../../../assets/simulation/", $fichier))
        };
    }
    match motif {
        Motif::Velo => embarque!("D1-velo.svg"),
        Motif::VeloFleche => embarque!("D1-velo-fleche.svg"),
        Motif::VeloEncadre => embarque!("D1-velo-encadre.svg"),
        Motif::VeloEncadreBarre => embarque!("D1-velo-encadre-barre.svg"),
        Motif::DoublesChevronsVelo => embarque!("D1-doubles-chevrons-velo.svg"),
        Motif::FlecheDirecte => embarque!("B2-tout-droit.svg"),
        Motif::FlecheGauche => embarque!("B2-tourne-a-gauche.svg"),
        Motif::FlecheDroite => embarque!("B2-tourne-a-droite.svg"),
        Motif::FlecheRabattement => embarque!("B1-rabattement-droite.svg"),
    }
}

/// L'opacité du dessin étiré sur la couche, de 0 à 1.
fn rasteriser(svg: &str) -> Vec<f32> {
    let arbre = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("SVG embarqué lisible");
    let mut image = tiny_skia::Pixmap::new(LARGEUR, HAUTEUR).expect("taille non nulle");
    let etirement = tiny_skia::Transform::from_scale(
        LARGEUR as f32 / arbre.size().width(),
        HAUTEUR as f32 / arbre.size().height(),
    );
    resvg::render(&arbre, etirement, &mut image.as_mut());
    image
        .pixels()
        .iter()
        .map(|pixel| f32::from(pixel.alpha()) / 255.0)
        .collect()
}

/// Moyenne de 2 × 2 texels (2 × 1 quand un côté n'en a plus qu'un).
fn reduire(parts: &[f32], niveau: u32) -> Vec<f32> {
    let (largeur, hauteur) = taille(niveau);
    let (moitie, demie) = taille(niveau + 1);
    let lire = |x: u32, y: u32| parts[(y.min(hauteur - 1) * largeur + x.min(largeur - 1)) as usize];
    (0..demie)
        .flat_map(|y| (0..moitie).map(move |x| (2 * x, 2 * y)))
        .map(|(x, y)| (lire(x, y) + lire(x + 1, y) + lire(x, y + 1) + lire(x + 1, y + 1)) / 4.0)
        .collect()
}

fn peindre(motif: Motif) -> MotifPeint {
    let mut parts = rasteriser(dessin(motif));
    let mut niveaux = Vec::with_capacity(NIVEAUX as usize);
    for niveau in 0..NIVEAUX {
        niveaux.push(parts.iter().map(|p| (p * 255.0).round() as u8).collect());
        if niveau + 1 < NIVEAUX {
            parts = reduire(&parts, niveau);
        }
    }
    MotifPeint { niveaux }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moyenne(texels: &[u8]) -> f64 {
        texels.iter().map(|&t| f64::from(t)).sum::<f64>() / (255.0 * texels.len() as f64)
    }

    #[test]
    fn chaque_motif_est_peint_en_partie_et_le_reste_a_tous_les_niveaux() {
        assert_eq!(MOTIFS.len(), Motif::TOUS.len());
        for (motif, peint) in Motif::TOUS.iter().zip(MOTIFS.iter()) {
            assert_eq!(peint.niveaux.len(), NIVEAUX as usize);
            let part = moyenne(&peint.niveaux[0]);
            assert!((0.05..0.8).contains(&part), "{motif:?} : {part}");
            for (niveau, texels) in peint.niveaux.iter().enumerate() {
                let (l, h) = taille(niveau as u32);
                assert_eq!(texels.len(), (l * h) as usize);
                assert!(
                    (moyenne(texels) - part).abs() < 0.01,
                    "{motif:?} {niveau} : {} au lieu de {part}",
                    moyenne(texels)
                );
            }
        }
    }

    #[test]
    fn le_cadre_du_dessin_a_les_proportions_du_motif() {
        for motif in Motif::TOUS {
            let svg = dessin(motif);
            let cadre = svg.split("viewBox=\"").nth(1).expect("viewBox");
            let cadre: Vec<f64> = cadre
                .split('"')
                .next()
                .expect("fin du viewBox")
                .split_whitespace()
                .map(|v| v.parse().expect("nombre"))
                .collect();
            let (largeur, longueur) = motif.dimensions();
            let rapport = (cadre[2] / cadre[3]) / (largeur / longueur);
            assert!((rapport - 1.0).abs() < 0.01, "{motif:?} : {rapport}");
        }
    }

    #[test]
    fn la_fleche_a_gauche_n_est_pas_retournee() {
        let rang = Motif::TOUS
            .iter()
            .position(|&m| m == Motif::FlecheGauche)
            .expect("flèche");
        let texels = &MOTIFS[rang].niveaux[0];
        let moitie_haute = |de: u32, a: u32| -> u32 {
            (0..HAUTEUR / 2)
                .flat_map(|y| (de..a).map(move |x| (y * LARGEUR + x) as usize))
                .map(|k| u32::from(texels[k]))
                .sum()
        };
        assert!(moitie_haute(0, LARGEUR / 2) > moitie_haute(LARGEUR / 2, LARGEUR));
    }
}
