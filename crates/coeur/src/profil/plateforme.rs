// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dévers de la plateforme, moyenne des travers.
//!
//! Porté de `web-measures` (`platform_slope` de `py/web_chutes.py`) ; seuils en points de pourcentage.

/// Travers exploitables au moins, ou tous s'il y en a moins.
const TRAVERS_MIN: usize = 3;
/// Écart type entre travers au-delà duquel le dévers n'est pas déterminé.
const DISPERSION_MAX: f64 = 1.0;
/// Deux moitiés de sens opposés : seulement si chacune penche au moins d'autant.
const MOITIE_MIN: f64 = 0.8;
/// Chaussées séparées : un chiffre par chaussée dès cet écart.
const ECART_CHAUSSEES: f64 = 1.0;
/// Toit : une seule pente moyenne jusqu'à cet écart entre ses deux versants.
const ECART_TOIT: f64 = 1.0;

/// Un point lu à cette distance (m) d'une limite de la plateforme est sur elle.
const TOLERANCE: f64 = 1e-6;

/// Dévers de la plateforme (%), positif quand il descend vers la droite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Devers {
    /// Une seule pente.
    Unique(f64),
    /// Deux versants qui descendent également vers les bords : leur pente moyenne, positive.
    Toit(f64),
    /// Une pente par moitié, ou par chaussée.
    ParMoitie { gauche: f64, droite: f64 },
    /// Travers trop différents, ou trop peu nombreux.
    Indetermine,
}

/// Plateforme d'un travers : abscisses en mètres, positives à droite.
pub(super) struct Plateforme {
    /// (abscisse, altitude) des points lus.
    pub points: Vec<(f64, f64)>,
    pub bords: (f64, f64),
    /// Séparateur de chaussée, exclu du calcul.
    pub separateur: Option<(f64, f64)>,
}

/// Dévers d'ensemble des plateformes ; `retenus` : nombre de travers demandés.
pub(super) fn devers(plateformes: &[Plateforme], retenus: usize) -> Devers {
    let separees = plateformes.iter().any(|p| p.separateur.is_some());
    let pentes: Vec<[f64; 3]> = plateformes.iter().filter_map(pentes).collect();
    if pentes.is_empty() || pentes.len() < TRAVERS_MIN.min(retenus) {
        return Devers::Indetermine;
    }
    let [ensemble, gauche, droite] = [0, 1, 2].map(|k| Serie::de(pentes.iter().map(|p| p[k])));
    let (g, d) = (gauche.moyenne, droite.moyenne);
    let opposees = g * d < 0.0 && g.abs().min(d.abs()) >= MOITIE_MIN;
    if opposees || (separees && (g - d).abs() >= ECART_CHAUSSEES) {
        if gauche.dispersion.max(droite.dispersion) > DISPERSION_MAX {
            return Devers::Indetermine;
        }
        if opposees && g < 0.0 && (g.abs() - d.abs()).abs() <= ECART_TOIT {
            return Devers::Toit((g.abs() + d.abs()) / 2.0);
        }
        return Devers::ParMoitie {
            gauche: g,
            droite: d,
        };
    }
    if ensemble.dispersion > DISPERSION_MAX {
        return Devers::Indetermine;
    }
    Devers::Unique(ensemble.moyenne)
}

struct Serie {
    moyenne: f64,
    /// Écart type.
    dispersion: f64,
}

impl Serie {
    fn de(valeurs: impl Iterator<Item = f64> + Clone) -> Self {
        let n = valeurs.clone().count() as f64;
        let moyenne = valeurs.clone().sum::<f64>() / n;
        let variance = valeurs.map(|v| (v - moyenne).powi(2)).sum::<f64>() / n;
        Self {
            moyenne,
            dispersion: variance.sqrt(),
        }
    }
}

/// Pentes (%) de l'ensemble, de la moitié gauche et de la moitié droite, si les trois sont lisibles.
fn pentes(plateforme: &Plateforme) -> Option<[f64; 3]> {
    let (gauche, droite) = plateforme.bords;
    let milieu = (gauche + droite) / 2.0;
    let (fin_gauche, debut_droite) = plateforme.separateur.unwrap_or((milieu, milieu));
    let entre = |x: f64, debut: f64, fin: f64| debut - TOLERANCE <= x && x <= fin + TOLERANCE;
    let a_gauche = |x: f64| entre(x, gauche, fin_gauche.min(droite));
    let a_droite = |x: f64| entre(x, debut_droite.max(gauche), droite);
    let pente = |garder: &dyn Fn(f64) -> bool| {
        let points = plateforme.points.iter().copied();
        pente_vers_la_droite(&points.filter(|p| garder(p.0)).collect::<Vec<_>>())
    };
    Some([
        pente(&|x| a_gauche(x) || a_droite(x))?,
        pente(&a_gauche)?,
        pente(&a_droite)?,
    ])
}

/// Pente (%) de la droite des moindres carrés, positive si elle descend vers la droite ; `None` sous trois points.
fn pente_vers_la_droite(points: &[(f64, f64)]) -> Option<f64> {
    if points.len() < 3 {
        return None;
    }
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mz = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxz: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - mz)).sum();
    Some(-100.0 * sxz / sxx)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plateformes de ±3 m, un point tous les 0,5 m, d'altitude `z(abscisse, rang du travers)`.
    fn plateformes(z: impl Fn(f64, f64) -> f64, nombre: usize) -> Vec<Plateforme> {
        (0..nombre)
            .map(|rang| Plateforme {
                points: (-6..=6)
                    .map(|k| f64::from(k) * 0.5)
                    .map(|x| (x, z(x, rang as f64)))
                    .collect(),
                bords: (-3.0, 3.0),
                separateur: None,
            })
            .collect()
    }

    fn proche(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} au lieu de {b}");
    }

    #[test]
    fn pente_unique_vers_la_droite() {
        let Devers::Unique(p) = devers(&plateformes(|x, _| -0.03 * x, 5), 5) else {
            panic!("pente unique attendue");
        };
        proche(p, 3.0);
    }

    #[test]
    fn toit_et_moities_inegales() {
        let Devers::Toit(p) = devers(&plateformes(|x, _| -0.025 * x.abs(), 5), 5) else {
            panic!("toit attendu");
        };
        proche(p, 2.5);
        let inegal = |x: f64, _| if x < 0.0 { 0.01 * x } else { -0.04 * x };
        let Devers::ParMoitie { gauche, droite } = devers(&plateformes(inegal, 5), 5) else {
            panic!("une pente par moitié attendue");
        };
        proche(gauche, -1.0);
        proche(droite, 4.0);
    }

    #[test]
    fn travers_trop_differents_ou_trop_peu_nombreux() {
        let variable = |x: f64, rang: f64| -0.02 * rang * x;
        assert_eq!(devers(&plateformes(variable, 5), 5), Devers::Indetermine);
        assert_eq!(
            devers(&plateformes(|x, _| -0.03 * x, 2), 5),
            Devers::Indetermine
        );
        assert!(matches!(
            devers(&plateformes(|x, _| -0.03 * x, 1), 1),
            Devers::Unique(_)
        ));
        assert_eq!(devers(&[], 0), Devers::Indetermine);
    }

    /// La position du séparateur est calculée : un arrondi ne doit pas écarter le point lu à sa limite.
    #[test]
    fn point_a_la_limite_du_separateur() {
        let z = |x: f64, _| if x == -2.0 { 0.2 } else { 0.0 };
        let mut p = plateformes(z, 3);
        for (plateforme, arrondi) in p.iter_mut().zip([-1e-10, 0.0, 1e-10]) {
            plateforme.separateur = Some((-2.0 + arrondi, 2.0));
        }
        let limites: Vec<_> = p.iter().map(pentes).collect();
        assert!(limites[0].is_some());
        assert!(limites.iter().all(|l| *l == limites[0]));
    }

    #[test]
    fn chaussees_separees_un_chiffre_par_chaussee() {
        let mut p = plateformes(|x, _| if x < 0.0 { -0.01 * x } else { -0.03 * x }, 3);
        for plateforme in &mut p {
            plateforme.separateur = Some((-0.5, 0.5));
        }
        let Devers::ParMoitie { gauche, droite } = devers(&p, 3) else {
            panic!("un chiffre par chaussée attendu");
        };
        proche(gauche, 1.0);
        proche(droite, 3.0);
    }
}
