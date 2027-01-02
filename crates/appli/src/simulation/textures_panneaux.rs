// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessins des panneaux (`assets/simulation/panneaux/` ou importés) rastérisés en textures RGBA prémultipliées, avec
//! tous leurs niveaux de réduction. Leurs couleurs vives sont d'abord remplacées par des teintes de photo de jour.

use coeur::simulation::modeles::Modele;
use coeur::simulation::panneau::MARGE_DE_LA_TEXTURE;
use resvg::{tiny_skia, usvg};

/// Côté (texels) d'une texture : choix de Visura, sous la limite de la voie GL.
pub const COTE: u32 = 1024;
/// Moitiés ôtées au plus au petit côté d'un dessin allongé : choix de Visura, il garde 128 texels.
const MOITIES_MAX: u32 = 3;

/// Couleurs des SVG et leur rendu de jour, d'après `correspondance_principale_rendu` de
/// `donnees/couleurs-signalisation.json` (`ressources-iisr`).
const RENDU_DES_COULEURS: [(&str, &str); 32] = [
    ("ff0000", "c81d25"),
    ("e30016", "c81d25"),
    ("fefefe", "e8e8e6"),
    ("ffffff", "e8e8e6"),
    ("000000", "1b1d1f"),
    ("000200", "1b1d1f"),
    ("0000ff", "17569b"),
    ("006ab3", "17569b"),
    ("102a83", "17569b"),
    ("0099cc", "0086b3"),
    ("009035", "0f7a43"),
    ("35b135", "0f7a43"),
    ("008000", "0f7a43"),
    ("ffff00", "e2b81a"),
    ("ffec00", "e2b81a"),
    ("f0f000", "e2b81a"),
    ("826500", "6e4e2e"),
    ("826600", "6e4e2e"),
    ("a65b45", "6e4e2e"),
    ("a74a20", "6e4e2e"),
    ("faab44", "d9771d"),
    ("f07c00", "d9771d"),
    ("757575", "797a7a"),
    ("808080", "828383"),
    ("b2b2b2", "aaabaa"),
    ("c0c0c0", "b5b6b5"),
    ("c6cace", "babec0"),
    ("cccccc", "bfbfbe"),
    ("cfd0d2", "c1c3c3"),
    ("d9dadb", "c9cbca"),
    ("eceded", "d9dad8"),
    ("f4f1f0", "dfddda"),
];

macro_rules! embarque {
    ($fichier:literal) => {
        (
            $fichier,
            include_str!(concat!("../../../../assets/simulation/panneaux/", $fichier)),
        )
    };
}

/// Les dessins du catalogue, par nom de fichier.
const DESSINS: &[(&str, &str)] = &[
    embarque!("A13a.svg"),
    embarque!("A13b.svg"),
    embarque!("A14.svg"),
    embarque!("A15a1.svg"),
    embarque!("A15a2.svg"),
    embarque!("A15b.svg"),
    embarque!("A15c.svg"),
    embarque!("A16.svg"),
    embarque!("A17.svg"),
    embarque!("A18.svg"),
    embarque!("A19.svg"),
    embarque!("A1a.svg"),
    embarque!("A1b.svg"),
    embarque!("A1c.svg"),
    embarque!("A1d.svg"),
    embarque!("A20.svg"),
    embarque!("A21.svg"),
    embarque!("A23.svg"),
    embarque!("A24.svg"),
    embarque!("A2a.svg"),
    embarque!("A2b.svg"),
    embarque!("A3.svg"),
    embarque!("A3a.svg"),
    embarque!("A3b.svg"),
    embarque!("A4.svg"),
    embarque!("A6.svg"),
    embarque!("A7.svg"),
    embarque!("A8.svg"),
    embarque!("A9.svg"),
    embarque!("A9a.svg"),
    embarque!("AB1.svg"),
    embarque!("AB2.svg"),
    embarque!("AB25.svg"),
    embarque!("AB3a.svg"),
    embarque!("AB3b.svg"),
    embarque!("AB5.svg"),
    embarque!("AB4.svg"),
    embarque!("AB6.svg"),
    embarque!("AB7.svg"),
    embarque!("B0.svg"),
    embarque!("B1.svg"),
    embarque!("B10a.svg"),
    embarque!("B11.svg"),
    embarque!("B12.svg"),
    embarque!("B13.svg"),
    embarque!("B13a.svg"),
    embarque!("B14_110.svg"),
    embarque!("B14_30.svg"),
    embarque!("B14_40.svg"),
    embarque!("B14_50.svg"),
    embarque!("B14_60.svg"),
    embarque!("B14_70.svg"),
    embarque!("B14_80.svg"),
    embarque!("B14_90.svg"),
    embarque!("B15.svg"),
    embarque!("B16.svg"),
    embarque!("B18a.svg"),
    embarque!("B18b.svg"),
    embarque!("B18c.svg"),
    embarque!("B19.svg"),
    embarque!("B21-1.svg"),
    embarque!("B21-2.svg"),
    embarque!("B21a1.svg"),
    embarque!("B21a2.svg"),
    embarque!("B21b.svg"),
    embarque!("B21c1.svg"),
    embarque!("B21c2.svg"),
    embarque!("B21d1.svg"),
    embarque!("B21d2.svg"),
    embarque!("B21e.svg"),
    embarque!("B22a.svg"),
    embarque!("B22b.svg"),
    embarque!("B22c.svg"),
    embarque!("B25-30.svg"),
    embarque!("B25-50.svg"),
    embarque!("B26.svg"),
    embarque!("B27a.svg"),
    embarque!("B27b.svg"),
    embarque!("B2a.svg"),
    embarque!("B2b.svg"),
    embarque!("B2c.svg"),
    embarque!("B3.svg"),
    embarque!("B30.svg"),
    embarque!("B31.svg"),
    embarque!("B33_110.svg"),
    embarque!("B33_30.svg"),
    embarque!("B33_40.svg"),
    embarque!("B33_50.svg"),
    embarque!("B33_60.svg"),
    embarque!("B33_70.svg"),
    embarque!("B33_80.svg"),
    embarque!("B33_90.svg"),
    embarque!("B34.svg"),
    embarque!("B34a.svg"),
    embarque!("B35.svg"),
    embarque!("B39.svg"),
    embarque!("B3a.svg"),
    embarque!("B4.svg"),
    embarque!("B40.svg"),
    embarque!("B41.svg"),
    embarque!("B42.svg"),
    embarque!("B43.svg"),
    embarque!("B44.svg"),
    embarque!("B45a.svg"),
    embarque!("B45b.svg"),
    embarque!("B50a.svg"),
    embarque!("B50b.svg"),
    embarque!("B50c.svg"),
    embarque!("B50d.svg"),
    embarque!("B50e.svg"),
    embarque!("B51.svg"),
    embarque!("B52.svg"),
    embarque!("B53.svg"),
    embarque!("B54.svg"),
    embarque!("B55.svg"),
    embarque!("B56.svg"),
    embarque!("B57.svg"),
    embarque!("B58.svg"),
    embarque!("B59.svg"),
    embarque!("B5a.svg"),
    embarque!("B5b.svg"),
    embarque!("B5c.svg"),
    embarque!("B6a1.svg"),
    embarque!("B6a2.svg"),
    embarque!("B6a3.svg"),
    embarque!("B6b1.svg"),
    embarque!("B6b2.svg"),
    embarque!("B6b3.svg"),
    embarque!("B6b4.svg"),
    embarque!("B6b5.svg"),
    embarque!("B6d.svg"),
    embarque!("B7a.svg"),
    embarque!("B7b.svg"),
    embarque!("B8.svg"),
    embarque!("B9a.svg"),
    embarque!("B9b.svg"),
    embarque!("B9c.svg"),
    embarque!("B9d.svg"),
    embarque!("B9e.svg"),
    embarque!("B9f.svg"),
    embarque!("B9g.svg"),
    embarque!("B9h.svg"),
    embarque!("B9i.svg"),
    embarque!("C107.svg"),
    embarque!("C108.svg"),
    embarque!("C111.svg"),
    embarque!("C112.svg"),
    embarque!("C113.svg"),
    embarque!("C114.svg"),
    embarque!("C115.svg"),
    embarque!("C116.svg"),
    embarque!("C12.svg"),
    embarque!("C13a.svg"),
    embarque!("C13b.svg"),
    embarque!("C13d.svg"),
    embarque!("C18.svg"),
    embarque!("C1a.svg"),
    embarque!("C1b.svg"),
    embarque!("C1c.svg"),
    embarque!("C207.svg"),
    embarque!("C208.svg"),
    embarque!("C20a.svg"),
    embarque!("C20c.svg"),
    embarque!("C27.svg"),
    embarque!("C28_ex1.svg"),
    embarque!("C28_ex2.svg"),
    embarque!("C28_ex3.svg"),
    embarque!("C29a.svg"),
    embarque!("C29b.svg"),
    embarque!("C29c.svg"),
    embarque!("C3.svg"),
    embarque!("C30.svg"),
    embarque!("C4a_30.svg"),
    embarque!("C4a_60.svg"),
    embarque!("C4a_70.svg"),
    embarque!("C4b_30.svg"),
    embarque!("C4b_60.svg"),
    embarque!("C4b_70.svg"),
    embarque!("C5.svg"),
    embarque!("C6.svg"),
    embarque!("C8.svg"),
    embarque!("J1.svg"),
    embarque!("J1_bis.svg"),
    embarque!("J3.svg"),
    embarque!("J6-d.svg"),
    embarque!("J6-g.svg"),
    embarque!("J4-d.svg"),
    embarque!("J4-g.svg"),
    embarque!("J4ex2.svg"),
    embarque!("J5.svg"),
    embarque!("M12a.svg"),
    embarque!("M12b.svg"),
    embarque!("M12b_droite.svg"),
    embarque!("M1_150m.svg"),
    embarque!("M1_200m.svg"),
    embarque!("M1_300m.svg"),
    embarque!("M1_500m.svg"),
    embarque!("M2_1000m.svg"),
    embarque!("M2_500m.svg"),
    embarque!("M3a1.svg"),
    embarque!("M3a2.svg"),
    embarque!("M3b1.svg"),
    embarque!("M3b2.svg"),
    embarque!("M3b3.svg"),
    embarque!("M3b4.svg"),
    embarque!("M3d.svg"),
    embarque!("M4a.svg"),
    embarque!("M4b.svg"),
    embarque!("M4c.svg"),
    embarque!("M4d1.svg"),
    embarque!("M4d2.svg"),
    embarque!("M4f.svg"),
    embarque!("M4g.svg"),
    embarque!("M4h.svg"),
    embarque!("M4i.svg"),
    embarque!("M4p.svg"),
    embarque!("M4x.svg"),
    embarque!("M4y.svg"),
    embarque!("M5a.svg"),
    embarque!("M5b.svg"),
    embarque!("M6a.svg"),
    embarque!("M6h.svg"),
    embarque!("M8a.svg"),
    embarque!("M8b.svg"),
    embarque!("M8c.svg"),
    embarque!("M8d.svg"),
    embarque!("M8e.svg"),
    embarque!("M8f.svg"),
    embarque!("M9C.svg"),
    embarque!("M9D.svg"),
    embarque!("M9j1.svg"),
    embarque!("M9j2.svg"),
    embarque!("M9v1.svg"),
    embarque!("M9v2.svg"),
    embarque!("M9z_RAPPEL.svg"),
];

/// Une texture : ses texels RGBA prémultipliés, à chaque niveau, ligne par ligne depuis le haut.
pub struct Texels {
    /// Largeur et hauteur du premier niveau ; chaque niveau les divise par deux, jusqu'à un texel.
    pub taille: [u32; 2],
    pub niveaux: Vec<Vec<u8>>,
}

/// Place (texels) de la marge transparente de chaque côté.
pub fn marge() -> u32 {
    (f64::from(COTE) * MARGE_DE_LA_TEXTURE).round() as u32
}

/// `svg` aux couleurs de rendu : chaque « #rrggbb » de la table est remplacé, en une seule passe.
fn adoucir(svg: &str) -> String {
    let mut rendu = String::with_capacity(svg.len());
    let mut reste = svg;
    while let Some(place) = reste.find('#') {
        let (avant, depuis) = reste.split_at(place + 1);
        rendu.push_str(avant);
        reste = depuis;
        let Some(couleur) = depuis.get(..6) else {
            continue;
        };
        let suite = depuis[6..].chars().next();
        if suite.is_some_and(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        if let Some((_, teinte)) = RENDU_DES_COULEURS
            .iter()
            .find(|(vive, _)| couleur.eq_ignore_ascii_case(vive))
        {
            rendu.push_str(teinte);
            reste = &depuis[6..];
        }
    }
    rendu.push_str(reste);
    rendu
}

/// Met à zéro tout ce qui déborde dans la marge.
fn vider_la_marge(image: &mut tiny_skia::Pixmap) {
    let dedans = marge() as usize..(COTE - marge()) as usize;
    for (rang, texel) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (rang % COTE as usize, rang / COTE as usize);
        if !dedans.contains(&x) || !dedans.contains(&y) {
            texel.fill(0);
        }
    }
}

fn retourner(image: &mut tiny_skia::Pixmap) {
    for ligne in image.data_mut().as_chunks_mut::<{ 4 * COTE as usize }>().0 {
        ligne.as_chunks_mut::<4>().0.reverse();
    }
}

/// Le dessin étiré sur toute la texture, sa marge ôtée.
/// Rend aussi la taille du SVG (unités CSS, 96 par pouce).
pub fn rasteriser(svg: &str, miroir: bool) -> Result<(tiny_skia::Pixmap, [f64; 2]), String> {
    let svg = adoucir(svg);
    let arbre = usvg::Tree::from_str(&svg, &usvg::Options::default())
        .map_err(|e| format!("SVG illisible : {e}"))?;
    let taille = [arbre.size().width(), arbre.size().height()].map(f64::from);
    let interieur = f64::from(COTE - 2 * marge());
    let (sx, sy) = (interieur / taille[0], interieur / taille[1]);
    let marge = f64::from(marge());
    let placer =
        tiny_skia::Transform::from_row(sx as f32, 0.0, 0.0, sy as f32, marge as f32, marge as f32);
    let mut image = tiny_skia::Pixmap::new(COTE, COTE).ok_or("texture impossible")?;
    resvg::render(&arbre, placer, &mut image.as_mut());
    vider_la_marge(&mut image);
    if miroir {
        retourner(&mut image);
    }
    Ok((image, taille))
}

/// La texture d'un modèle du catalogue.
pub fn du_modele(modele: Modele) -> Option<tiny_skia::Pixmap> {
    let fiche = modele.fiche();
    let (_, svg) = DESSINS.iter().find(|(nom, _)| *nom == fiche.fichier)?;
    let (image, _) = rasteriser(svg, fiche.miroir).ok()?;
    Some(image)
}

/// Moyenne de deux texels voisins, en largeur (`en_large`) ou en hauteur ; un côté d'un seul texel reste tel quel.
fn moitie(texels: &[u8], [largeur, hauteur]: [u32; 2], en_large: bool) -> (Vec<u8>, [u32; 2]) {
    let (fin, voisin) = if en_large {
        ([largeur / 2, hauteur], [1, 0])
    } else {
        ([largeur, hauteur / 2], [0, 1])
    };
    if fin.contains(&0) {
        return (texels.to_vec(), [largeur, hauteur]);
    }
    let lire =
        |x: u32, y: u32, canal: usize| u16::from(texels[4 * (y * largeur + x) as usize + canal]);
    let pas = [1 + voisin[0], 1 + voisin[1]];
    let mut reduits = Vec::with_capacity(4 * (fin[0] * fin[1]) as usize);
    for (y, x) in (0..fin[1]).flat_map(|y| (0..fin[0]).map(move |x| (y * pas[1], x * pas[0]))) {
        for canal in 0..4 {
            let somme = lire(x, y, canal) + lire(x + voisin[0], y + voisin[1], canal);
            reduits.push(somme.div_ceil(2) as u8);
        }
    }
    (reduits, fin)
}

/// La texture d'une image de [`COTE`] de côté et tous ses niveaux. `proportion` : hauteur sur largeur du dessin réel ; le
/// petit côté est réduit d'autant, sinon la carte graphique, qui choisit un seul niveau pour les deux sens, rendrait
/// floue la longueur d'un panonceau.
pub fn avec_les_niveaux(image: &tiny_skia::Pixmap, proportion: f64) -> Texels {
    avec_les_niveaux_jusqu_a(image, proportion, 1)
}

/// Comme [`avec_les_niveaux`], mais s'arrête dès que les deux côtés sont au plus égaux à `cote_min`.
pub fn avec_les_niveaux_jusqu_a(
    image: &tiny_skia::Pixmap,
    proportion: f64,
    cote_min: u32,
) -> Texels {
    let mut texels = image.data().to_vec();
    let mut taille = [COTE; 2];
    let moities = proportion.log2().abs().round() as u32;
    for _ in 0..moities.min(MOITIES_MAX) {
        (texels, taille) = moitie(&texels, taille, proportion > 1.0);
    }
    let premiere = taille;
    let mut niveaux = vec![texels];
    let seuil = cote_min.max(1);
    while taille != [1, 1] && (taille[0] > seuil || taille[1] > seuil) {
        let (etroits, etroite) = moitie(&niveaux[niveaux.len() - 1], taille, true);
        let (reduits, reduite) = moitie(&etroits, etroite, false);
        niveaux.push(reduits);
        taille = reduite;
    }
    Texels {
        taille: premiere,
        niveaux,
    }
}

/// Texture d'acier galvanisé des mâts (`assets/simulation/galvanise.png`, 128 × 128 raccordable) avec ses niveaux de
/// réduction jusqu'à 1 texel.
pub fn texture_galvanisee() -> Texels {
    let image = tiny_skia::Pixmap::decode_png(include_bytes!(
        "../../../../assets/simulation/galvanise.png"
    ))
    .expect("texture galvanise.png");
    let mut taille = [image.width(), image.height()];
    let mut niveaux = vec![image.data().to_vec()];
    while taille != [1, 1] {
        let (etroits, etroite) = moitie(&niveaux[niveaux.len() - 1], taille, true);
        let (reduits, reduite) = moitie(&etroits, etroite, false);
        niveaux.push(reduits);
        taille = reduite;
    }
    Texels {
        taille: [image.width(), image.height()],
        niveaux,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texel(image: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
        let rang = 4 * (y * COTE + x) as usize;
        image.data()[rang..rang + 4].try_into().expect("texel")
    }

    #[test]
    fn les_couleurs_vives_sont_remplacees_en_une_passe() {
        let svg = "<a fill=\"#FF0000\" b=\"#000000\" c=\"url(#ffffffa)\" d=\"#1b1918\"/>";
        assert_eq!(
            adoucir(svg),
            "<a fill=\"#c81d25\" b=\"#1b1d1f\" c=\"url(#ffffffa)\" d=\"#1b1918\"/>"
        );
    }

    #[test]
    fn chaque_modele_se_dessine_dans_sa_marge() {
        for modele in Modele::tous() {
            let image = du_modele(modele).unwrap_or_else(|| panic!("{}", modele.fiche().code));
            let opaques = image.data().iter().skip(3).step_by(4).filter(|&&a| a > 200);
            let part = opaques.count() as f64 / f64::from((COTE - 2 * marge()).pow(2));
            assert!(part > 0.2, "{} : {part}", modele.fiche().code);
            assert_eq!(texel(&image, marge() - 1, COTE / 2)[3], 0);
        }
    }

    #[test]
    fn le_miroir_retourne_le_dessin() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10mm\" height=\"10mm\" viewBox=\"0 0 100 100\">\
                   <rect x=\"0\" y=\"0\" width=\"50\" height=\"100\" fill=\"#0000ff\"/></svg>";
        let (droit, _) = rasteriser(svg, false).expect("SVG");
        assert_eq!(texel(&droit, COTE / 4, COTE / 2), [0x17, 0x56, 0x9b, 255]);
        assert_eq!(texel(&droit, 3 * COTE / 4, COTE / 2)[3], 0);
        let (miroir, _) = rasteriser(svg, true).expect("SVG");
        assert_eq!(
            texel(&miroir, 3 * COTE / 4, COTE / 2),
            [0x17, 0x56, 0x9b, 255]
        );
    }

    #[test]
    fn les_niveaux_descendent_jusqu_a_un_texel_et_suivent_la_proportion() {
        let image = du_modele(Modele::default()).expect("C113");
        for (proportion, taille) in [
            (1.0, [1024, 1024]),
            (2.0 / 7.0, [1024, 256]),
            (6.5, [128, 1024]),
        ] {
            let texels = avec_les_niveaux(&image, proportion);
            assert_eq!(texels.taille, taille, "{proportion}");
            assert_eq!(texels.niveaux.len(), 11);
            for (niveau, donnees) in texels.niveaux.iter().enumerate() {
                let [l, h] = taille.map(|cote| (cote >> niveau).max(1));
                assert_eq!(donnees.len(), (4 * l * h) as usize, "{proportion} {niveau}");
            }
        }
    }

    #[test]
    fn la_moitie_moyenne_deux_voisins() {
        let texels = [[0, 0, 0, 0], [200, 100, 50, 255]].concat();
        let (large, taille) = moitie(&texels, [2, 1], true);
        assert_eq!((large, taille), (vec![100, 50, 25, 128], [1, 1]));
        let (haute, taille) = moitie(&texels, [2, 1], false);
        assert_eq!((haute, taille), (texels, [2, 1]));
    }

    #[test]
    fn la_texture_galvanisee_a_tous_ses_niveaux() {
        let texels = texture_galvanisee();
        assert_eq!(texels.taille, [128, 128]);
        assert_eq!(texels.niveaux.len(), 8);
        assert_eq!(texels.niveaux[7].len(), 4);
    }

    #[test]
    fn avec_les_niveaux_jusqu_a_s_arrete_au_seuil() {
        let image = du_modele(Modele::default()).expect("C113");
        let complets = avec_les_niveaux(&image, 1.0);
        let reduits = avec_les_niveaux_jusqu_a(&image, 1.0, 256);
        assert_eq!(reduits.taille, [1024, 1024]);
        assert_eq!(reduits.niveaux.len(), 3);
        assert_eq!(reduits.niveaux[2], complets.niveaux[2]);
    }
}
