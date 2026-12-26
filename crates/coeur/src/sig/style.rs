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

/// Couleur de chaque objet, avec la clé de sa classe dans la légende.
struct Coloration {
    legende: Vec<EntreeLegende>,
    est_degrade: bool,
    par_objet: Vec<(String, [u8; 3])>,
}

/// Réglages de l'utilisateur pour la colonne qui donne les couleurs.
struct ReglagesDeColonne<'a> {
    couleurs: Option<&'a BTreeMap<String, [u8; 3]>>,
    masques: Option<&'a BTreeSet<String>>,
}

impl ReglagesDeColonne<'_> {
    fn couleur(&self, cle: &str, defaut: [u8; 3]) -> [u8; 3] {
        let choisie = self.couleurs.and_then(|couleurs| couleurs.get(cle));
        choisie.copied().unwrap_or(defaut)
    }

    fn masquee(&self, cle: &str) -> bool {
        self.masques.is_some_and(|masques| masques.contains(cle))
    }

    fn entree(&self, cle: &str, defaut: [u8; 3], texte: String) -> EntreeLegende {
        EntreeLegende {
            cle: cle.to_owned(),
            couleur: self.couleur(cle, defaut),
            texte,
            masquee: self.masquee(cle),
        }
    }

    fn entree_vide(&self) -> EntreeLegende {
        self.entree("vide", COULEUR_VIDE, "vide".to_owned())
    }
}

/// Valeur de chaque objet dans la colonne des couleurs, avec son texte ; `None` si elle est vide.
type ValeursDeColonne<'a> = Vec<Option<(&'a Valeur, String)>>;

fn couleur_unique(nombre_objets: usize, reglages: &ReglagesDeColonne) -> Coloration {
    let entree = reglages.entree("tous", COULEUR_UNIQUE, "tous les objets".to_owned());
    Coloration {
        par_objet: vec![(entree.cle.clone(), entree.couleur); nombre_objets],
        legende: vec![entree],
        est_degrade: false,
    }
}

/// Dégradé du minimum au maximum ; `None` si une valeur n'est pas un nombre ou s'il y en a trop peu de différentes.
fn degrade(valeurs: &ValeursDeColonne, reglages: &ReglagesDeColonne) -> Option<Coloration> {
    let remplies = || valeurs.iter().flatten();
    let distinctes: BTreeSet<&String> = remplies().map(|(_, texte)| texte).collect();
    if distinctes.len() < SEUIL_DEGRADE {
        return None;
    }
    let nombres: Vec<f64> = remplies()
        .map(|(valeur, _)| valeur.en_nombre())
        .collect::<Option<_>>()?;
    let min = nombres.iter().copied().fold(f64::INFINITY, f64::min);
    let max = nombres.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    // Les deux bouts du dégradé ne se masquent pas.
    let bout = |cle: &str, defaut, valeur: f64, genre: &str| EntreeLegende {
        masquee: false,
        ..reglages.entree(
            cle,
            defaut,
            format!("{} ({genre})", Valeur::Nombre(valeur).formater()),
        )
    };
    let bas = bout("min", DEGRADE_DEFAUT[0], min, "minimum");
    let haut = bout("max", DEGRADE_DEFAUT[1], max, "maximum");
    let vide = reglages.entree_vide();
    let par_objet = valeurs
        .iter()
        .map(|valeur| {
            let Some(n) = valeur.as_ref().and_then(|(v, _)| v.en_nombre()) else {
                return (vide.cle.clone(), vide.couleur);
            };
            let part = if max > min {
                (n - min) / (max - min)
            } else {
                0.0
            };
            let couleur = melanger(bas.couleur, haut.couleur, part);
            ("degrade".to_owned(), couleur)
        })
        .collect();
    let mut legende = vec![bas, haut];
    if valeurs.contains(&None) {
        legende.push(vide);
    }
    Some(Coloration {
        legende,
        est_degrade: true,
        par_objet,
    })
}

/// Une couleur par valeur, les plus fréquentes d'abord ; une même couleur pour celles qui dépassent la palette.
fn categories(valeurs: &ValeursDeColonne, reglages: &ReglagesDeColonne) -> Coloration {
    let mut comptes: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, texte) in valeurs.iter().flatten() {
        *comptes.entry(texte).or_insert(0) += 1;
    }
    let mut classes: Vec<(&str, usize)> = comptes.into_iter().collect();
    classes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let mut legende: Vec<EntreeLegende> = classes
        .iter()
        .zip(PALETTE)
        .map(|((texte, _), couleur)| {
            reglages.entree(&format!("= {texte}"), couleur, (*texte).to_owned())
        })
        .collect();
    let couleurs: BTreeMap<&str, (String, [u8; 3])> = classes
        .iter()
        .zip(&legende)
        .map(|((texte, _), entree)| (*texte, (entree.cle.clone(), entree.couleur)))
        .collect();
    let en_trop = classes.len().saturating_sub(PALETTE.len());
    let autres = reglages.entree("autres", COULEUR_VIDE, format!("{en_trop} autres valeurs"));
    let vide = reglages.entree_vide();
    let par_objet = valeurs
        .iter()
        .map(|valeur| match valeur {
            Some((_, texte)) => couleurs
                .get(texte.as_str())
                .cloned()
                .unwrap_or_else(|| (autres.cle.clone(), autres.couleur)),
            None => (vide.cle.clone(), vide.couleur),
        })
        .collect();
    if en_trop > 0 {
        legende.push(autres);
    }
    if valeurs.contains(&None) {
        legende.push(vide);
    }
    Coloration {
        legende,
        est_degrade: false,
        par_objet,
    }
}

fn etiquette_dans_la_photo(style: &StyleCouche, attributs: &BTreeMap<String, Valeur>) -> String {
    let lignes = [&style.etiquette1, &style.etiquette2]
        .map(|reglage| formater_etiquette(reglage, attributs))
        .into_iter()
        .filter(|ligne| !ligne.is_empty());
    lignes.collect::<Vec<_>>().join("\n")
}

/// Calcule la légende, les couleurs, les étiquettes et la visibilité de tous les objets.
pub fn calculer_style(
    couche: &CoucheSig,
    style: &StyleCouche,
    filtre: &FiltreAttribut,
) -> StyleCalcule {
    let colonne = &style.colonne_couleur;
    let reglages = ReglagesDeColonne {
        couleurs: style.couleurs_perso.get(colonne),
        masques: style.masques.get(colonne),
    };
    let Coloration {
        legende,
        est_degrade,
        par_objet,
    } = if colonne.is_empty() {
        couleur_unique(couche.objets.len(), &reglages)
    } else {
        let valeurs: ValeursDeColonne = couche
            .objets
            .iter()
            .map(|objet| {
                let valeur = objet.attributs.get(colonne).filter(|v| !v.est_vide())?;
                Some((valeur, valeur.formater()))
            })
            .collect();
        degrade(&valeurs, &reglages).unwrap_or_else(|| categories(&valeurs, &reglages))
    };

    let mut objets = Vec::with_capacity(couche.objets.len());
    let mut visibles = 0usize;
    for (objet, (cle, couleur)) in couche.objets.iter().zip(par_objet) {
        let masque_legende = reglages.masquee(&cle);
        let passe_filtre = filtre.accepte(objet.attributs.get(&filtre.colonne));
        let visible = !masque_legende && passe_filtre;
        if visible {
            visibles += 1;
        }
        let etiquette_photo = etiquette_dans_la_photo(style, &objet.attributs);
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
