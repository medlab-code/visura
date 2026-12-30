// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ce que l'utilisateur pose sur le sol. Les décalages (m) sont positifs à droite du véhicule depuis la ligne de
//! référence ; les abscisses (m) courent le long de cette ligne depuis le droit de la caméra, positives devant.

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::simulation::alertes::Regles;
use crate::simulation::lignes::TypeLigne;
use crate::simulation::modeles::{Gamme, Modele};

/// Largeur, en unités u, de la ligne qui borde une bande cyclable (IISR 7e partie, art. 114-3 : T3 de 5u).
pub const LARGEUR_LIGNE_DE_BANDE_U: f64 = 5.0;

/// Largeur (m) d'une bande cyclable posée : choix de Visura, la largeur recommandée usuelle.
const LARGEUR_DE_BANDE: f64 = 1.5;
/// Largeur (m) d'un aplat posé sans bande, et de son axe : contre le bord, choix de Visura.
const LARGEUR_D_APLAT: f64 = 1.5;
const DECALAGE_D_APLAT: f64 = -0.75;
/// Intervalle (m) entre les figurines d'une bande posée : choix de Visura.
const INTERVALLE_DES_FIGURINES: f64 = 25.0;
/// Largeur (u) et décalage (m) d'une ligne posée : choix de Visura.
const LARGEUR_DE_LIGNE_U: f64 = 3.0;
const DECALAGE_DE_LIGNE: f64 = -0.30;
/// Abscisse et décalage (m) d'une marque posée : choix de Visura, visible devant le véhicule.
const ABSCISSE_DE_MARQUE: f64 = 10.0;
const DECALAGE_DE_MARQUE: f64 = -0.75;
/// Abscisse et décalage (m) d'un panneau posé : choix de Visura, sur l'accotement à 2 m du bord (IISR 1re partie,
/// art. 8 i), du côté opposé aux marques.
const ABSCISSE_DE_PANNEAU: f64 = 15.0;
const DECALAGE_DE_PANNEAU: f64 = 2.0;
/// Hauteur (m) sous le panneau : IISR 1re partie, art. 9 a.
const HAUTEUR_SOUS_PANNEAU: f64 = 1.0;
/// Rotation (degrés) vers l'extérieur de la route : choix de Visura, l'art. 8 a la veut légère.
const ROTATION_DE_PANNEAU: f64 = 3.0;

/// Exemplaires au plus d'une série : choix de Visura.
const EXEMPLAIRES_MAX: u32 = 30;
/// Tolérance (m) d'une pose exactement au bout de la ligne de référence : choix de Visura.
const TOLERANCE_AU_BOUT: f64 = 0.05;

/// `abscisse` est entre `premier` et `dernier`, les bouts de la ligne de référence.
pub fn dans_l_etendue(abscisse: f64, premier: f64, dernier: f64) -> bool {
    (premier - TOLERANCE_AU_BOUT..=dernier + TOLERANCE_AU_BOUT).contains(&abscisse)
}

/// Marquage d'un seul tenant, dessiné d'après un fichier SVG.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motif {
    Velo,
    VeloFleche,
    VeloEncadre,
    VeloEncadreBarre,
    DoublesChevronsVelo,
    FlecheDirecte,
    FlecheGauche,
    FlecheDroite,
    FlecheRabattement,
}

impl Motif {
    pub const TOUS: [Self; 9] = [
        Self::Velo,
        Self::VeloFleche,
        Self::VeloEncadre,
        Self::VeloEncadreBarre,
        Self::DoublesChevronsVelo,
        Self::FlecheDirecte,
        Self::FlecheGauche,
        Self::FlecheDroite,
        Self::FlecheRabattement,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Velo => "vélo",
            Self::VeloFleche => "vélo et flèche",
            Self::VeloEncadre => "vélo encadré",
            Self::VeloEncadreBarre => "vélo encadré barré",
            Self::DoublesChevronsVelo => "doubles chevrons et vélo",
            Self::FlecheDirecte => "flèche tout droit",
            Self::FlecheGauche => "flèche à gauche",
            Self::FlecheDroite => "flèche à droite",
            Self::FlecheRabattement => "flèche de rabattement",
        }
    }

    /// (largeur, longueur) en mètres, d'après `catalogue-marquage.json` de `ressources-iisr` (IISR 7e partie,
    /// art. 115-3 et 118-1, annexes B et D).
    pub fn dimensions(self) -> (f64, f64) {
        match self {
            Self::Velo => (0.8, 1.28),
            Self::VeloFleche => (0.8, 3.48),
            Self::VeloEncadre | Self::VeloEncadreBarre => (1.1, 1.95),
            Self::DoublesChevronsVelo => (0.8, 2.38),
            Self::FlecheDirecte => (0.7, 4.0),
            Self::FlecheGauche | Self::FlecheDroite => (1.0, 4.0),
            Self::FlecheRabattement => (0.879, 6.0),
        }
    }

    /// Nom du fichier SVG, sans dossier.
    pub fn fichier(self) -> &'static str {
        match self {
            Self::Velo => "D1-velo.svg",
            Self::VeloFleche => "D1-velo-fleche.svg",
            Self::VeloEncadre => "D1-velo-encadre.svg",
            Self::VeloEncadreBarre => "D1-velo-encadre-barre.svg",
            Self::DoublesChevronsVelo => "D1-doubles-chevrons-velo.svg",
            Self::FlecheDirecte => "B2-tout-droit.svg",
            Self::FlecheGauche => "B2-tourne-a-gauche.svg",
            Self::FlecheDroite => "B2-tourne-a-droite.svg",
            Self::FlecheRabattement => "B1-rabattement-droite.svg",
        }
    }
}

/// Bande cyclable contre la ligne de référence, côté chaussée.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BandeCyclable {
    /// Du bord d'enrobé au bord proche de la ligne (m).
    pub largeur: f64,
    pub figurines: bool,
    /// Entre deux figurines (m).
    pub intervalle: f64,
    /// `None` : bout de la ligne de référence.
    pub debut: Option<f64>,
    pub fin: Option<f64>,
}

impl Default for BandeCyclable {
    fn default() -> Self {
        Self {
            largeur: LARGEUR_DE_BANDE,
            figurines: true,
            intervalle: INTERVALLE_DES_FIGURINES,
            debut: None,
            fin: None,
        }
    }
}

/// D'où se compte le décalage d'une ligne.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appui {
    /// De la ligne de référence.
    #[default]
    Bord,
    /// Du milieu de la largeur laissée aux voitures ([`crate::simulation::milieu`]).
    Milieu,
}

/// Ligne longitudinale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ligne {
    pub type_ligne: TypeLigne,
    /// En unités u.
    pub largeur_u: f64,
    /// De l'axe de la ligne.
    pub decalage: f64,
    /// `None` : bout de la ligne de référence.
    pub debut: Option<f64>,
    pub fin: Option<f64>,
    #[serde(default)]
    pub appui: Appui,
}

impl Default for Ligne {
    fn default() -> Self {
        Self {
            type_ligne: TypeLigne::T2,
            largeur_u: LARGEUR_DE_LIGNE_U,
            decalage: DECALAGE_DE_LIGNE,
            debut: None,
            fin: None,
            appui: Appui::Bord,
        }
    }
}

/// Motif isolé.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marque {
    pub motif: Motif,
    /// De son centre, comme l'abscisse.
    pub decalage: f64,
    pub abscisse: f64,
    /// Lue en venant de l'autre sens.
    pub retournee: bool,
}

impl Default for Marque {
    fn default() -> Self {
        Self {
            motif: Motif::Velo,
            decalage: DECALAGE_DE_MARQUE,
            abscisse: ABSCISSE_DE_MARQUE,
            retournee: false,
        }
    }
}

/// Teinte d'un revêtement de couleur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Teinte {
    Vert,
    Ocre,
    Rouge,
}

impl Teinte {
    pub const TOUTES: [Self; 3] = [Self::Vert, Self::Ocre, Self::Rouge];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Vert => "vert",
            Self::Ocre => "ocre",
            Self::Rouge => "rouge",
        }
    }
}

/// Revêtement de couleur, peint sous les marques : il ne les remplace pas (IISR 7e partie, art. 113-1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aplat {
    pub teinte: Teinte,
    pub largeur: f64,
    /// De son axe, comme pour une ligne.
    pub decalage: f64,
    /// `None` : bout de la ligne de référence.
    pub debut: Option<f64>,
    pub fin: Option<f64>,
}

impl Default for Aplat {
    fn default() -> Self {
        Self {
            teinte: Teinte::Vert,
            largeur: LARGEUR_D_APLAT,
            decalage: DECALAGE_D_APLAT,
            debut: None,
            fin: None,
        }
    }
}

/// Ce qui est dessiné sur une place d'un support.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dessin {
    Modele(Modele),
    /// Rang dans la liste des dessins importés de la séance.
    Importe(u32),
}

/// Exemplaires d'un panneau alignés le long de la référence, abscisses croissantes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repetition {
    /// Exemplaires en tout.
    pub nombre: u32,
    /// Entre deux exemplaires (m).
    pub intervalle: f64,
}

impl Repetition {
    /// Exemplaires dressés.
    pub fn exemplaires(self) -> u32 {
        self.nombre.clamp(1, EXEMPLAIRES_MAX)
    }
}

/// Un panneau posé librement, à un carrefour.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuCarrefour {
    pub pied: LonLat,
    /// Cap (degrés) vers lequel la face regarde.
    pub cap: f64,
}

/// Choix du nombre de mâts d'un support.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum NombreDeMats {
    /// Un mât jusqu'à 1,30 m de large, deux au-delà.
    #[default]
    Auto,
    Un,
    Deux,
}

impl NombreDeMats {
    fn est_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// Famille officielle de support routier (normes NF EN 12899 / IISR).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub enum TypeSupport {
    /// Signalisation permanente (panneaux de police du catalogue).
    #[default]
    Sp,
    /// Signalisation directionnelle légère (EB10, EB20, E31, D29).
    Sd1,
    /// Signalisation directionnelle standard (D21, D42, D43 ≤ 2,50 m).
    Sd2,
    /// Signalisation directionnelle de grande dimension (> 2,50 m).
    Sd3,
}

impl TypeSupport {
    pub fn code(self) -> &'static str {
        match self {
            Self::Sp => "SP",
            Self::Sd1 => "SD1",
            Self::Sd2 => "SD2",
            Self::Sd3 => "SD3",
        }
    }

    pub fn sections(self) -> &'static [SectionDeMat] {
        match self {
            Self::Sp => &[
                SectionDeMat::Rectangulaire40x80,
                SectionDeMat::Carre80x80,
                SectionDeMat::Rond60,
                SectionDeMat::Rond76,
            ],
            Self::Sd1 => &[
                SectionDeMat::Carre40x40,
                SectionDeMat::Rectangulaire40x80,
                SectionDeMat::Rond60,
                SectionDeMat::Rond76,
            ],
            Self::Sd2 => &[
                SectionDeMat::Rond76,
                SectionDeMat::Rond90,
                SectionDeMat::Rond114,
            ],
            Self::Sd3 => &[
                SectionDeMat::Rond114,
                SectionDeMat::Rond140,
                SectionDeMat::Rond168,
            ],
        }
    }

    pub fn section_auto(self, largeur: f64, deux_mats: bool) -> SectionDeMat {
        match self {
            Self::Sp => {
                if deux_mats {
                    SectionDeMat::Rond60
                } else {
                    SectionDeMat::Rectangulaire40x80
                }
            }
            Self::Sd1 => SectionDeMat::Rond60,
            Self::Sd2 => {
                if largeur > 1.30 {
                    SectionDeMat::Rond90
                } else {
                    SectionDeMat::Rond76
                }
            }
            Self::Sd3 => SectionDeMat::Rond114,
        }
    }

    pub fn infobulle_auto(self) -> &'static str {
        match self {
            Self::Sp => "Auto (SP : 80 × 40 sur 1 mât, Ø 60 sur 2 mâts)",
            Self::Sd1 => "Auto (SD1 : rond cannelé Ø 60 champagne)",
            Self::Sd2 => "Auto (SD2 : Ø 76 jusqu'à 1,30 m, Ø 90 au-delà)",
            Self::Sd3 => "Auto (SD3 : rond cannelé Ø 114 champagne)",
        }
    }
}

/// Choix de la section des mâts d'un support.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum SectionDeMat {
    /// Section retenue automatiquement selon le type de support (`SP`, `SD1`, `SD2`, `SD3`).
    #[default]
    Auto,
    Carre40x40,
    Rectangulaire40x80,
    Carre80x80,
    Rond60,
    #[serde(alias = "Rond80")]
    Rond76,
    Rond90,
    Rond114,
    Rond140,
    Rond168,
}

impl SectionDeMat {
    fn est_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }

    pub fn libelle(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Carre40x40 => "40 × 40",
            Self::Rectangulaire40x80 => "80 × 40",
            Self::Carre80x80 => "80 × 80",
            Self::Rond60 => "Ø 60",
            Self::Rond76 => "Ø 76",
            Self::Rond90 => "Ø 90",
            Self::Rond114 => "Ø 114",
            Self::Rond140 => "Ø 140",
            Self::Rond168 => "Ø 168",
        }
    }

    pub fn infobulle(self) -> &'static str {
        match self {
            Self::Auto => "Section choisie automatiquement selon le type de panneau",
            Self::Carre40x40 => "Tube carré galvanisé 40 × 40 mm",
            Self::Rectangulaire40x80 => "Tube rectangulaire galvanisé 80 × 40 mm",
            Self::Carre80x80 => "Tube carré galvanisé 80 × 80 mm",
            Self::Rond60 => "Mât rond cannelé Ø 60,3 mm (champagne)",
            Self::Rond76 => "Mât rond cannelé Ø 76 mm (champagne)",
            Self::Rond90 => "Mât rond cannelé Ø 90 mm (champagne)",
            Self::Rond114 => "Mât rond cannelé Ø 114 mm (champagne)",
            Self::Rond140 => "Mât rond cannelé Ø 140 mm (champagne)",
            Self::Rond168 => "Mât rond cannelé Ø 168 mm (champagne)",
        }
    }
}

fn echelle_par_defaut() -> f64 {
    1.0
}

fn est_echelle_par_defaut(valeur: &f64) -> bool {
    (*valeur - 1.0).abs() < 1e-9
}

/// Panneaux d'un même support, et leur place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panneau {
    /// De haut en bas.
    pub dessins: [Option<Dessin>; 3],
    pub gamme: Gamme,
    /// Du pied, comme l'abscisse.
    pub decalage: f64,
    pub abscisse: f64,
    /// Hauteur (m) de l'accotement par rapport au sol prolongé de la chaussée.
    pub pied: f64,
    /// Du pied au bas du dernier dessin (m).
    pub hauteur: f64,
    /// Degrés, positive vers l'extérieur de la route.
    pub rotation: f64,
    /// Degrés dont le panneau penche autour de son pied, positive vers la droite de qui le voit de la photo : elle corrige
    /// à l'œil un panneau qui paraît de travers.
    #[serde(default)]
    pub inclinaison: f64,
    /// Lu en venant de l'autre sens.
    pub retourne: bool,
    pub repetition: Option<Repetition>,
    /// Posé au carrefour : la place le long de la route, la rotation, « vu de dos » et la série sont ignorés mais gardés,
    /// pour y revenir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carrefour: Option<AuCarrefour>,
    #[serde(default, skip_serializing_if = "NombreDeMats::est_auto")]
    pub nombre_de_mats: NombreDeMats,
    #[serde(default, skip_serializing_if = "SectionDeMat::est_auto")]
    pub section_de_mat: SectionDeMat,
    /// Facteur d'échelle global de l'ensemble (panneaux, hauteur sous panneau et mâts) : 1,0 par défaut.
    #[serde(
        default = "echelle_par_defaut",
        skip_serializing_if = "est_echelle_par_defaut"
    )]
    pub echelle: f64,
}

impl Default for Panneau {
    fn default() -> Self {
        Self {
            dessins: [Some(Dessin::Modele(Modele::default())), None, None],
            gamme: Gamme::Normale,
            decalage: DECALAGE_DE_PANNEAU,
            abscisse: ABSCISSE_DE_PANNEAU,
            pied: 0.0,
            hauteur: HAUTEUR_SOUS_PANNEAU,
            rotation: ROTATION_DE_PANNEAU,
            inclinaison: 0.0,
            retourne: false,
            repetition: None,
            carrefour: None,
            nombre_de_mats: NombreDeMats::Auto,
            section_de_mat: SectionDeMat::Auto,
            echelle: 1.0,
        }
    }
}

impl Panneau {
    /// Abscisses des exemplaires, croissantes.
    pub fn abscisses(&self) -> impl Iterator<Item = f64> {
        let premiere = self.abscisse;
        let (nombre, intervalle) = self
            .repetition
            .map_or((1, 0.0), |serie| (serie.exemplaires(), serie.intervalle));
        (0..nombre).map(move |k| premiere + f64::from(k) * intervalle)
    }

    /// Famille officielle du support d'après le dessin le plus contraignant qu'il porte.
    pub fn type_support(&self, supports_importes: &[TypeSupport]) -> TypeSupport {
        self.dessins
            .iter()
            .flatten()
            .filter_map(|&d| match d {
                Dessin::Modele(_) => Some(TypeSupport::Sp),
                Dessin::Importe(rang) => supports_importes.get(rang as usize).copied(),
            })
            .max()
            .unwrap_or(TypeSupport::Sp)
    }

    /// Remet `section_de_mat` sur `Auto` si la section choisie n'est plus compatible avec `supports_importes`.
    pub fn normaliser_section(&mut self, supports_importes: &[TypeSupport]) -> bool {
        if self.section_de_mat != SectionDeMat::Auto
            && !self
                .type_support(supports_importes)
                .sections()
                .contains(&self.section_de_mat)
        {
            self.section_de_mat = SectionDeMat::Auto;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Objet {
    Bande(BandeCyclable),
    Ligne(Ligne),
    Marque(Marque),
    Panneau(Panneau),
    Aplat(Aplat),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjetPose {
    pub objet: Objet,
    pub visible: bool,
    /// Règles enfreintes que l'utilisateur garde : leurs alertes ne comptent plus.
    #[serde(default, skip_serializing_if = "Regles::est_vide")]
    pub gardees: Regles,
}

impl Objet {
    /// Une marque ou un panneau dont rien n'est entre les bouts `premier` et `dernier` de la ligne de référence : il
    /// n'est pas dessiné.
    pub fn hors_de(&self, premier: f64, dernier: f64) -> bool {
        match self {
            Self::Marque(marque) => !dans_l_etendue(marque.abscisse, premier, dernier),
            // Un panneau au carrefour ne dépend pas de la ligne
            Self::Panneau(panneau) => {
                panneau.carrefour.is_none()
                    && !panneau
                        .abscisses()
                        .any(|a| dans_l_etendue(a, premier, dernier))
            }
            Self::Bande(_) | Self::Ligne(_) | Self::Aplat(_) => false,
        }
    }
}

/// Largeur (m) d'une ligne de `largeur_u` unités u, u valant `u_cm` cm.
pub fn largeur_de_ligne(largeur_u: f64, u_cm: f64) -> f64 {
    largeur_u * u_cm / 100.0
}

/// Largeur (m) de chaussée qui reste entre les bandes cyclables visibles et leurs lignes.
pub fn largeur_restante(chaussee: f64, objets: &[ObjetPose], u_cm: f64) -> f64 {
    let ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, u_cm);
    let prise: f64 = objets
        .iter()
        .filter(|pose| pose.visible)
        .filter_map(|pose| match pose.objet {
            Objet::Bande(bande) => Some(bande.largeur + ligne),
            Objet::Ligne(_) | Objet::Marque(_) | Objet::Panneau(_) | Objet::Aplat(_) => None,
        })
        .sum();
    chaussee - prise
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_largeur_restante_deduit_les_bandes_visibles() {
        let bande = |visible| ObjetPose {
            objet: Objet::Bande(BandeCyclable::default()),
            visible,
            gardees: Default::default(),
        };
        let ligne = ObjetPose {
            objet: Objet::Ligne(Ligne::default()),
            visible: true,
            gardees: Default::default(),
        };
        let restante = largeur_restante(7.10, &[bande(true), bande(false), ligne], 5.0);
        assert!((restante - 5.35).abs() < 1e-9, "{restante}");
    }

    #[test]
    fn un_objet_pose_se_relit() {
        let pose = ObjetPose {
            objet: Objet::Marque(Marque::default()),
            visible: true,
            gardees: Default::default(),
        };
        let texte = serde_json::to_string(&pose).expect("écriture");
        assert_eq!(serde_json::from_str::<ObjetPose>(&texte).ok(), Some(pose));
    }

    #[test]
    fn un_panneau_pose_se_relit() {
        let pose = ObjetPose {
            objet: Objet::Panneau(Panneau {
                dessins: [Some(Dessin::Importe(2)), None, None],
                repetition: Some(Repetition {
                    nombre: 4,
                    intervalle: 10.0,
                }),
                ..Panneau::default()
            }),
            visible: true,
            gardees: Default::default(),
        };
        let texte = serde_json::to_string(&pose).expect("écriture");
        assert_eq!(serde_json::from_str::<ObjetPose>(&texte).ok(), Some(pose));
    }

    #[test]
    fn un_ancien_panneau_se_lit_sans_carrefour() {
        let mut ancien = serde_json::to_value(Panneau::default()).expect("écriture");
        assert!(ancien.get("carrefour").is_none());
        ancien.as_object_mut().expect("objet").remove("inclinaison");
        let lu: Panneau = serde_json::from_value(ancien).expect("lecture");
        assert_eq!(lu, Panneau::default());
    }

    #[test]
    fn la_section_de_mat_se_normalise_selon_le_support() {
        let supports = [TypeSupport::Sd1, TypeSupport::Sd2, TypeSupport::Sd3];
        let mut panneau = Panneau {
            dessins: [Some(Dessin::Modele(Modele::default())), None, None],
            section_de_mat: SectionDeMat::Rond90,
            ..Panneau::default()
        };
        assert_eq!(panneau.type_support(&supports), TypeSupport::Sp);
        // Rond 90 mm refusé en SP → revient en Auto
        assert!(panneau.normaliser_section(&supports));
        assert_eq!(panneau.section_de_mat, SectionDeMat::Auto);

        // Ajout d'un dessin SD2 + SD1 : le plus contraignant (SD2) l'emporte et garde Rond 90 mm
        panneau.dessins[1] = Some(Dessin::Importe(1));
        panneau.dessins[2] = Some(Dessin::Importe(0));
        panneau.section_de_mat = SectionDeMat::Rond90;
        assert_eq!(panneau.type_support(&supports), TypeSupport::Sd2);
        assert!(!panneau.normaliser_section(&supports));
        assert_eq!(panneau.section_de_mat, SectionDeMat::Rond90);

        // En SD3, Rond 90 mm n'est plus proposé → normalisé à Auto
        panneau.dessins[0] = Some(Dessin::Importe(2));
        assert_eq!(panneau.type_support(&supports), TypeSupport::Sd3);
        assert!(panneau.normaliser_section(&supports));
        assert_eq!(panneau.section_de_mat, SectionDeMat::Auto);
    }
}
