// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Style, légende, étiquettes et filtrage d'une couche SIG (porté de `couche.js` et `objets.js`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::{CoucheSig, Valeur};

pub const COULEUR_UNIQUE: [u8; 3] = [0x66, 0xcc, 0x66];
pub const COULEUR_VIDE: [u8; 3] = [0x9e, 0x9e, 0x9e];
pub const DEGRADE_DEFAUT: [[u8; 3]; 2] = [[0xff, 0xff, 0xb2], [0xbd, 0x00, 0x26]];
pub const SEUIL_DEGRADE: usize = 11;

pub const PALETTE: [[u8; 3]; 16] = [
    [0xe4, 0x1a, 0x1c],
    [0x37, 0x7e, 0xb8],
    [0x4d, 0xaf, 0x4a],
    [0x98, 0x4e, 0xa3],
    [0xff, 0x7f, 0x00],
    [0xff, 0xff, 0x33],
    [0xa6, 0x56, 0x28],
    [0xf7, 0x81, 0xbf],
    [0x00, 0xce, 0xd1],
    [0x80, 0x00, 0x00],
    [0xff, 0x00, 0xff],
    [0x7c, 0xfc, 0x00],
    [0x00, 0x00, 0x80],
    [0x00, 0x80, 0x80],
    [0xbd, 0xb7, 0x6b],
    [0xff, 0xd8, 0xb1],
];

pub const CHOIX_PALETTE: [[u8; 3]; 20] = [
    [0xe4, 0x1a, 0x1c],
    [0x37, 0x7e, 0xb8],
    [0x4d, 0xaf, 0x4a],
    [0x98, 0x4e, 0xa3],
    [0xff, 0x7f, 0x00],
    [0xff, 0xff, 0x33],
    [0xa6, 0x56, 0x28],
    [0xf7, 0x81, 0xbf],
    [0x00, 0xce, 0xd1],
    [0x80, 0x00, 0x00],
    [0xff, 0x00, 0xff],
    [0x7c, 0xfc, 0x00],
    [0x00, 0x00, 0x80],
    [0x00, 0x80, 0x80],
    [0xbd, 0xb7, 0x6b],
    [0xff, 0xd8, 0xb1],
    COULEUR_UNIQUE,
    [0x00, 0x00, 0x00],
    [0xff, 0xff, 0xff],
    COULEUR_VIDE,
];

/// Éclaircit une couleur de moitié vers le blanc (pour les étiquettes dans la photo).
pub fn eclaircir(c: [u8; 3]) -> [u8; 3] {
    [
        ((u16::from(c[0]) + 255) / 2) as u8,
        ((u16::from(c[1]) + 255) / 2) as u8,
        ((u16::from(c[2]) + 255) / 2) as u8,
    ]
}

fn melanger(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (f64::from(a[0]) + (f64::from(b[0]) - f64::from(a[0])) * t).round() as u8,
        (f64::from(a[1]) + (f64::from(b[1]) - f64::from(a[1])) * t).round() as u8,
        (f64::from(a[2]) + (f64::from(b[2]) - f64::from(a[2])) * t).round() as u8,
    ]
}

/// Opérateur du filtre par attribut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OperateurFiltre {
    #[default]
    Egal,
    Different,
    Inferieur,
    Superieur,
    Vide,
    NonVide,
}

impl OperateurFiltre {
    pub const TOUS: [Self; 6] = [
        Self::Egal,
        Self::Different,
        Self::Inferieur,
        Self::Superieur,
        Self::Vide,
        Self::NonVide,
    ];

    pub fn libelle(self) -> &'static str {
        match self {
            Self::Egal => "=",
            Self::Different => "≠",
            Self::Inferieur => "<",
            Self::Superieur => ">",
            Self::Vide => "vide",
            Self::NonVide => "non vide",
        }
    }

    /// « vide » et « non vide » ne se comparent à aucune valeur.
    pub fn sans_valeur(self) -> bool {
        matches!(self, Self::Vide | Self::NonVide)
    }
}

/// Filtre par attribut appliqué à la couche.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FiltreAttribut {
    pub colonne: String,
    pub operateur: OperateurFiltre,
    pub valeur: String,
}

impl FiltreAttribut {
    /// Vrai si le filtre a un effet (colonne choisie et critère renseigné).
    pub fn est_actif(&self) -> bool {
        !self.colonne.is_empty()
            && (matches!(
                self.operateur,
                OperateurFiltre::Vide | OperateurFiltre::NonVide
            ) || !self.valeur.trim().is_empty())
    }

    /// Vrai si l'objet passe le filtre.
    pub fn accepte(&self, valeur_objet: Option<&Valeur>) -> bool {
        if !self.est_actif() {
            return true;
        }
        let val = valeur_objet.unwrap_or(&Valeur::Nulle);
        let vide = val.est_vide();
        match self.operateur {
            OperateurFiltre::Vide => return vide,
            OperateurFiltre::NonVide => return !vide,
            _ => {}
        }
        if vide {
            return self.operateur == OperateurFiltre::Different;
        }
        let cible = self.valeur.trim();
        let cmp = if let (Some(n1), Ok(n2)) =
            (val.en_nombre(), cible.replace(',', ".").parse::<f64>())
            && n2.is_finite()
        {
            n1.partial_cmp(&n2).unwrap_or(Ordering::Equal)
        } else {
            val.formater()
                .trim()
                .to_lowercase()
                .cmp(&cible.to_lowercase())
        };
        match self.operateur {
            OperateurFiltre::Egal => cmp == Ordering::Equal,
            OperateurFiltre::Different => cmp != Ordering::Equal,
            OperateurFiltre::Inferieur => cmp == Ordering::Less,
            OperateurFiltre::Superieur => cmp == Ordering::Greater,
            OperateurFiltre::Vide | OperateurFiltre::NonVide => unreachable!(),
        }
    }
}

/// Réglage d'une étiquette de la photo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReglageEtiquette {
    pub colonne: String,
    pub avec_intitule: bool,
    pub suffixe: String,
}

/// Configuration complète du style de la couche.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleCouche {
    pub colonne_couleur: String,
    pub couleurs_perso: BTreeMap<String, BTreeMap<String, [u8; 3]>>,
    pub masques: BTreeMap<String, BTreeSet<String>>,
    pub etiquette1: ReglageEtiquette,
    pub etiquette2: ReglageEtiquette,
    pub etiquette_carte: String,
}

/// Une entrée de la légende.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntreeLegende {
    pub cle: String,
    pub couleur: [u8; 3],
    pub texte: String,
    pub masquee: bool,
}

/// Style résolu pour un objet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleObjet {
    pub couleur: [u8; 3],
    pub cle: String,
    pub visible: bool,
    pub etiquette_photo: String,
    pub etiquette_carte: String,
}

/// Résultat complet du calcul de style pour la couche.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleCalcule {
    pub legende: Vec<EntreeLegende>,
    pub est_degrade: bool,
    pub objets: Vec<StyleObjet>,
    pub visibles: usize,
}

fn formater_etiquette(reglage: &ReglageEtiquette, attributs: &BTreeMap<String, Valeur>) -> String {
    if reglage.colonne.is_empty() {
        return String::new();
    }
    let mut texte = attributs
        .get(&reglage.colonne)
        .map(Valeur::formater)
        .unwrap_or_default();
    if texte.is_empty() {
        return String::new();
    }
    let suffixe = reglage.suffixe.trim();
    if !suffixe.is_empty() {
        texte.push(' ');
        texte.push_str(suffixe);
    }
    if reglage.avec_intitule {
        format!("{} : {texte}", reglage.colonne)
    } else {
        texte
    }
}

/// Calcule la légende, les couleurs, les étiquettes et la visibilité de tous les objets.
pub fn calculer_style(
    couche: &CoucheSig,
    style: &StyleCouche,
    filtre: &FiltreAttribut,
) -> StyleCalcule {
    let col = &style.colonne_couleur;
    let perso = style.couleurs_perso.get(col);
    let masques = style.masques.get(col);
    let couleur_perso = |cle: &str, defaut: [u8; 3]| -> [u8; 3] {
        perso.and_then(|m| m.get(cle).copied()).unwrap_or(defaut)
    };

    let mut valeurs_non_vides = Vec::new();
    let mut distinctes = BTreeSet::new();
    if !col.is_empty() {
        for objet in &couche.objets {
            if let Some(val) = objet.attributs.get(col)
                && !val.est_vide()
            {
                let texte = val.formater();
                distinctes.insert(texte.clone());
                valeurs_non_vides.push((val, texte));
            }
        }
    }

    let nombres: Option<Vec<f64>> = (!valeurs_non_vides.is_empty())
        .then(|| {
            valeurs_non_vides
                .iter()
                .map(|(v, _)| v.en_nombre())
                .collect::<Option<Vec<f64>>>()
        })
        .flatten();

    let mut legende = Vec::new();
    let mut est_degrade = false;
    let mut couleurs_par_objet: Vec<(String, [u8; 3])> = Vec::with_capacity(couche.objets.len());

    if col.is_empty() {
        let c = couleur_perso("tous", COULEUR_UNIQUE);
        legende.push(EntreeLegende {
            cle: "tous".to_owned(),
            couleur: c,
            texte: "tous les objets".to_owned(),
            masquee: masques.is_some_and(|m| m.contains("tous")),
        });
        for _ in &couche.objets {
            couleurs_par_objet.push(("tous".to_owned(), c));
        }
    } else if let Some(nums) = nombres
        && distinctes.len() >= SEUIL_DEGRADE
    {
        est_degrade = true;
        let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
        let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let bas = couleur_perso("min", DEGRADE_DEFAUT[0]);
        let haut = couleur_perso("max", DEGRADE_DEFAUT[1]);
        let c_vide = couleur_perso("vide", COULEUR_VIDE);

        legende.push(EntreeLegende {
            cle: "min".to_owned(),
            couleur: bas,
            texte: format!("{} (minimum)", Valeur::Nombre(min).formater()),
            masquee: false,
        });
        legende.push(EntreeLegende {
            cle: "max".to_owned(),
            couleur: haut,
            texte: format!("{} (maximum)", Valeur::Nombre(max).formater()),
            masquee: false,
        });
        if valeurs_non_vides.len() < couche.objets.len() {
            legende.push(EntreeLegende {
                cle: "vide".to_owned(),
                couleur: c_vide,
                texte: "vide".to_owned(),
                masquee: masques.is_some_and(|m| m.contains("vide")),
            });
        }

        for objet in &couche.objets {
            let val = objet.attributs.get(col);
            if let Some(n) = val.filter(|v| !v.est_vide()).and_then(Valeur::en_nombre) {
                let t = if max > min {
                    (n - min) / (max - min)
                } else {
                    0.0
                };
                couleurs_par_objet.push(("degrade".to_owned(), melanger(bas, haut, t)));
            } else {
                couleurs_par_objet.push(("vide".to_owned(), c_vide));
            }
        }
    } else {
        let mut comptes: BTreeMap<String, usize> = BTreeMap::new();
        for (_, texte) in &valeurs_non_vides {
            *comptes.entry(texte.clone()).or_insert(0) += 1;
        }
        let mut classes: Vec<(String, usize)> = comptes.into_iter().collect();
        classes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut map_cles: BTreeMap<String, [u8; 3]> = BTreeMap::new();
        for (k, (val, _)) in classes.iter().take(PALETTE.len()).enumerate() {
            let cle = format!("= {val}");
            let c = couleur_perso(&cle, PALETTE[k]);
            map_cles.insert(val.clone(), c);
            legende.push(EntreeLegende {
                cle: cle.clone(),
                couleur: c,
                texte: val.clone(),
                masquee: masques.is_some_and(|m| m.contains(&cle)),
            });
        }
        let c_autres = couleur_perso("autres", COULEUR_VIDE);
        if classes.len() > PALETTE.len() {
            legende.push(EntreeLegende {
                cle: "autres".to_owned(),
                couleur: c_autres,
                texte: format!("{} autres valeurs", classes.len() - PALETTE.len()),
                masquee: masques.is_some_and(|m| m.contains("autres")),
            });
        }
        let c_vide = couleur_perso("vide", COULEUR_VIDE);
        if valeurs_non_vides.len() < couche.objets.len() {
            legende.push(EntreeLegende {
                cle: "vide".to_owned(),
                couleur: c_vide,
                texte: "vide".to_owned(),
                masquee: masques.is_some_and(|m| m.contains("vide")),
            });
        }

        for objet in &couche.objets {
            let val = objet.attributs.get(col);
            if let Some(v) = val.filter(|v| !v.est_vide()) {
                let texte = v.formater();
                if let Some(&c) = map_cles.get(&texte) {
                    couleurs_par_objet.push((format!("= {texte}"), c));
                } else {
                    couleurs_par_objet.push(("autres".to_owned(), c_autres));
                }
            } else {
                couleurs_par_objet.push(("vide".to_owned(), c_vide));
            }
        }
    }

    let mut objets = Vec::with_capacity(couche.objets.len());
    let mut visibles = 0usize;
    for (objet, (cle, couleur)) in couche.objets.iter().zip(couleurs_par_objet) {
        let masque_legende = masques.is_some_and(|m| m.contains(&cle));
        let passe_filtre = filtre.accepte(objet.attributs.get(&filtre.colonne));
        let visible = !masque_legende && passe_filtre;
        if visible {
            visibles += 1;
        }
        let l1 = formater_etiquette(&style.etiquette1, &objet.attributs);
        let l2 = formater_etiquette(&style.etiquette2, &objet.attributs);
        let etiquette_photo = match (l1.is_empty(), l2.is_empty()) {
            (true, true) => String::new(),
            (false, true) => l1,
            (true, false) => l2,
            (false, false) => format!("{l1}\n{l2}"),
        };
        let etiquette_carte = if style.etiquette_carte.is_empty() {
            String::new()
        } else {
            objet
                .attributs
                .get(&style.etiquette_carte)
                .map(Valeur::formater)
                .unwrap_or_default()
        };
        objets.push(StyleObjet {
            couleur,
            cle,
            visible,
            etiquette_photo,
            etiquette_carte,
        });
    }

    StyleCalcule {
        legende,
        est_degrade,
        objets,
        visibles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sig::{Crs, Geometrie, ObjetSig, PointGeo};

    fn couche_test(valeurs: &[Option<&str>]) -> CoucheSig {
        let objets = valeurs
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let mut attributs = BTreeMap::new();
                attributs.insert(
                    "val".to_owned(),
                    v.map_or(Valeur::Nulle, Valeur::depuis_texte_saisi),
                );
                ObjetSig {
                    id: i,
                    id_origine: None,
                    geometrie: Geometrie::Point(PointGeo {
                        lon: 5.0,
                        lat: 47.3,
                        z: None,
                    }),
                    attributs,
                    recalages: BTreeMap::new(),
                }
            })
            .collect();
        CoucheSig {
            objets,
            colonnes: vec!["val".to_owned()],
            crs_origine: Crs::Wgs84,
            entites_gardees: vec![],
            nb_ignores: 0,
        }
    }

    #[test]
    fn style_unique_et_filtre() {
        let couche = couche_test(&[Some("a"), None]);
        let style = StyleCouche::default();
        let filtre = FiltreAttribut {
            colonne: "val".to_owned(),
            operateur: OperateurFiltre::Different,
            valeur: "a".to_owned(),
        };
        let res = calculer_style(&couche, &style, &filtre);
        assert_eq!(res.visibles, 1);
        assert!(!res.objets[0].visible);
        assert!(res.objets[1].visible); // ≠ garde les valeurs vides
    }

    #[test]
    fn style_degrade_numerique() {
        let vals: Vec<Option<&str>> = (1..=12)
            .map(|n| Some(Box::leak(n.to_string().into_boxed_str()) as &str))
            .collect();
        let couche = couche_test(&vals);
        let style = StyleCouche {
            colonne_couleur: "val".to_owned(),
            ..StyleCouche::default()
        };
        let res = calculer_style(&couche, &style, &FiltreAttribut::default());
        assert!(res.est_degrade);
        assert_eq!(res.legende.len(), 2);
        assert_eq!(res.objets[0].couleur, DEGRADE_DEFAUT[0]);
        assert_eq!(res.objets[11].couleur, DEGRADE_DEFAUT[1]);
    }

    #[test]
    fn style_etiquette_avec_intitule_et_suffixe() {
        let couche = couche_test(&[Some("12")]);
        let style = StyleCouche {
            etiquette1: ReglageEtiquette {
                colonne: "val".to_owned(),
                avec_intitule: true,
                suffixe: "cm".to_owned(),
            },
            ..StyleCouche::default()
        };
        let res = calculer_style(&couche, &style, &FiltreAttribut::default());
        assert_eq!(res.objets[0].etiquette_photo, "val : 12 cm");
    }
}
