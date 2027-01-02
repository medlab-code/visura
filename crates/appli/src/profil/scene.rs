// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Graphique du profil en travers, en lignes, surfaces et textes : sans interface, pour servir aussi à l'image et au PDF.
//! Reprend le graphique de `web-measures` (`src/profil.js`). Les positions sont en points, depuis le coin haut gauche.

use coeur::profil::{
    AnalyseFine, Carrefour, Cote, Devers, GenreOuvrage, NaturePente, Origine, OrigineBord, ParCote,
    Pente, Profil,
};
use interface::theme::nombre;

use super::coupe::{Coupe, Etendue};
use super::en_long;
use super::etiquettes::{self, Boite, Etiquette, Obstacles, Placement, Semis};
use super::preferences::{Element, Preferences};
use super::recalage::{Curseur, Poignee, Recalage, Reperes};

pub type Point = (f32, f32);

/// Couleur d'un élément : sa valeur dépend du thème et du support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encre {
    Texte,
    Discret,
    Grille,
    Sol,
    Terre,
    Plateforme,
    Accotement,
    Chute,
    Talus,
    Camera,
    Vigilance,
    /// Étiquette de pente du profil en long (`--raide` du site).
    Pente,
    /// Bande des travers, sous le profil en long.
    Bande,
    /// Eau de la BD TOPO (cours d'eau et plans d'eau).
    Eau,
    /// Nom d'un cours d'eau.
    EauTexte,
    /// Terrain brut (le fond franchi) sous le tablier d'un pont, en remplissage plus clair (`--fond-pont.sec` du site).
    FondPont,
    /// Le même quand une eau de la BD TOPO passe sous le pont (`--fond-pont.eau` du site).
    FondPontEau,
    /// Herbe au sol lue dans le nuage LiDAR HD (`--herbe` du site).
    Herbe,
    /// Hauteur maximale de la végétation lue dans le nuage LiDAR HD.
    Vegetation,
    /// Peinture au sol (lignes blanches) lue dans le nuage LiDAR HD (`--ligne-blanche` du site).
    Peinture,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Police {
    pub taille: f32,
    pub grasse: bool,
}

impl Police {
    /// Graduations et précisions.
    pub const LEGERE: Self = Self {
        taille: 12.0,
        grasse: false,
    };
    /// Ce que le graphique mesure.
    pub const FORTE: Self = Self {
        taille: 13.0,
        grasse: true,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Debut,
    Milieu,
    Fin,
}

/// Ligne de texte d'une étiquette.
#[derive(Clone, Debug, PartialEq)]
pub struct Ligne {
    pub texte: String,
    pub police: Police,
    pub encre: Encre,
}

impl Ligne {
    fn forte(texte: impl Into<String>, encre: Encre) -> Self {
        Self {
            texte: texte.into(),
            police: Police::FORTE,
            encre,
        }
    }

    fn legere(texte: impl Into<String>) -> Self {
        Self {
            texte: texte.into(),
            police: Police::LEGERE,
            encre: Encre::Discret,
        }
    }
}

/// Texte posé : `place` est le milieu de sa hauteur.
#[derive(Clone, Debug, PartialEq)]
pub struct Texte {
    pub ligne: Ligne,
    pub place: Point,
    pub align: Align,
    /// Sur un fond uni, pour rester lisible par-dessus les tracés.
    pub sur_fond: bool,
}

/// Résultat dessiné que le survol met en évidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resultat {
    pub element: Element,
    pub cote: Cote,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Forme {
    Trait {
        points: Vec<Point>,
        epaisseur: f32,
        encre: Encre,
        /// Longueurs d'un tiret et d'un vide ; trait plein sinon.
        tirets: Option<(f32, f32)>,
        resultat: Option<Resultat>,
    },
    /// De la ligne jusqu'à la hauteur `bas`.
    Surface {
        ligne: Vec<Point>,
        bas: f32,
        encre: Encre,
    },
    Triangle([Point; 3], Encre),
    Disque {
        centre: Point,
        rayon: f32,
        encre: Encre,
    },
    /// Carré rempli posé sur la plateforme : peinture lue dans le nuage (lignes blanches).
    Carre {
        centre: Point,
        cote: f32,
        encre: Encre,
    },
    Encadre(Boite, Encre),
}

impl Forme {
    fn plein(points: Vec<Point>, epaisseur: f32, encre: Encre) -> Self {
        Self::Trait {
            points,
            epaisseur,
            encre,
            tirets: None,
            resultat: None,
        }
    }

    fn en_tirets(points: Vec<Point>, epaisseur: f32, encre: Encre, tirets: (f32, f32)) -> Self {
        Self::Trait {
            points,
            epaisseur,
            encre,
            tirets: Some(tirets),
            resultat: None,
        }
    }
}

/// Profil à dessiner, avec ce que l'utilisateur veut en voir.
#[derive(Clone, Copy)]
pub struct Sujet<'a> {
    pub profil: &'a Profil,
    pub coupes: &'a [Coupe],
    pub etendue: &'a Etendue,
    pub origine: Origine,
    /// Hauteur de la caméra au-dessus de la plateforme (m).
    pub hauteur_camera: f64,
    pub carrefour: Option<&'a Carrefour>,
    pub abords_de_pont: bool,
    /// La photo est posée sur un tablier : chutes de bord et dévers non mesurés.
    pub sur_un_pont: bool,
    /// Analyse fine du nuage LiDAR HD de la photo, quand elle a été lancée et a abouti.
    pub nuage: Option<&'a AnalyseFine>,
    pub preferences: &'a Preferences,
    pub recalage: &'a Recalage,
}

impl<'a> Sujet<'a> {
    pub fn reperes(&self) -> Reperes<'a> {
        Reperes {
            profil: self.profil,
            coupes: self.coupes,
            recalage: self.recalage,
        }
    }

    /// Altitude du terrain sous un curseur, sur le travers où il est réglé.
    pub fn altitude_de(&self, curseur: &Curseur) -> Option<f64> {
        let coupe = match curseur.poignee {
            Poignee::Bord(_) | Poignee::Accotement(_) => self.photo(),
            Poignee::DepartDeChute(cote) | Poignee::ArriveeDeChute(cote) => {
                self.coupe(self.profil.cotes.du(cote).chute?.le_long)
            }
            Poignee::HautDuTalus(cote) | Poignee::PiedDuTalus(cote) => {
                self.coupe(self.profil.cotes.du(cote).talus?.le_long)
            }
        };
        coupe?.altitude(curseur.abscisse)
    }

    pub fn photo(&self) -> Option<&Coupe> {
        self.coupe(0.0)
    }

    pub fn coupe(&self, le_long: f64) -> Option<&Coupe> {
        self.coupes.iter().find(|c| c.le_long == le_long)
    }

    /// Ce profil a-t-il de quoi dessiner l'élément, qu'il soit masqué ou non ?
    pub fn contient(&self, element: Element) -> bool {
        let cotes = Cote::TOUS.map(|cote| self.profil.cotes.du(cote));
        let photo = self.photo();
        match element {
            // La cotation du tablier est une chute : celle du tablier au fond franchi dessous.
            Element::Chute => {
                cotes.iter().any(|c| c.chute.is_some())
                    || photo.is_some_and(|c| c.tablier.is_some())
            }
            Element::Talus => cotes.iter().any(|c| c.talus.is_some()),
            Element::Devers => self.profil.devers.is_some_and(|d| d != Devers::Indetermine),
            Element::Largeur => self.profil.largeur.is_some(),
            Element::Plateforme | Element::Bords => {
                photo.is_some_and(|c| c.bords != ParCote::default())
            }
            // Sur un tablier, la plateforme est celle du pont : les accotements n'y ont pas de sens.
            Element::Accotements => {
                !self.sur_un_pont && photo.is_some_and(|c| c.bords != ParCote::default())
            }
            Element::Separateur => {
                photo.is_some_and(|c| c.separateur.is_some())
                    || self.nuage.is_some_and(|n| n.separateur.is_some())
            }
            Element::Camera => true,
            Element::Herbe => self.nuage.is_some_and(|n| !n.herbe.is_empty()),
            Element::Vegetation => self.nuage.is_some_and(|n| !n.vegetation.is_empty()),
            Element::Peinture => self.nuage.is_some_and(|n| !n.lignes.is_empty()),
            Element::Pentes => self.profil.en_long.is_some(),
            Element::Cassure => self
                .profil
                .en_long
                .as_ref()
                .is_some_and(|long| long.cassure.is_some()),
            Element::Carrefours => self
                .profil
                .en_long
                .as_ref()
                .is_some_and(|long| !long.reperes.is_empty()),
            Element::Eau => {
                !self.profil.eau.cours.is_empty()
                    || !self.profil.eau.traverses.is_empty()
                    || !self.profil.eau.franchissements.is_empty()
                    || self.nuage.is_some_and(|n| !n.eau.is_empty())
            }
            Element::Ouvrages => self
                .profil
                .en_long
                .as_ref()
                .is_some_and(|long| !long.ouvrages.is_empty()),
            Element::Fond => self.profil.en_long.as_ref().is_some_and(|long| {
                long.ouvrages
                    .iter()
                    .any(|o| o.genre == GenreOuvrage::Pont && !o.relief.is_empty())
            }),
        }
    }

    /// À dessiner : présent et non masqué.
    pub fn montre(&self, element: Element) -> bool {
        self.preferences.montre(element) && self.contient(element)
    }
}

/// Marges autour du cadre du graphique.
const MARGE_GAUCHE: f32 = 44.0;
const MARGE_DROITE: f32 = 14.0;
/// Noms des bords et source.
const MARGE_HAUT: f32 = 42.0;
/// Graduations et sens.
const MARGE_BAS: f32 = 36.0;
/// Écart entre le travers, la clé de lecture et le profil en long.
const ECART: f32 = 8.0;
/// Clé de lecture : longueur d'un échantillon, écarts et hauteur d'une rangée.
const ECHANTILLON: f32 = 22.0;
const ECART_MOT: f32 = 5.0;
const ECART_CLE: f32 = 14.0;
const RANGEE_CLE: f32 = 18.0;
/// Cadre le plus petit que l'on dessine.
const LARGEUR_MIN: f32 = 160.0;
const HAUTEUR_MIN: f32 = 60.0;

/// Terre montrée sous le point le plus bas (m) : beaucoup si la place est libre, peu sinon.
const TERRE: f64 = 1.0;
const TERRE_MIN: f64 = 0.3;
/// Ciel au-dessus du point le plus haut (m).
const CIEL: f64 = 0.3;
/// Place gardée sous la chaussée pour sa largeur et son dévers.
const SOUS_LA_CHAUSSEE: f32 = 52.0;
/// Écart minimal entre deux graduations en distance.
const ECART_GRADUATIONS: f32 = 40.0;
/// Les noms de l'eau portent leurs connecteurs au-dessus du terrain, dans le ciel du graphique (points d'écran).
const HAUTEUR_ETIQUETTE_EAU: f32 = 70.0;
/// Hauteur de la pointe de la flèche de chute.
const POINTE: f32 = 8.0;
/// Flèche de la largeur d'un accotement, sous le bas des avertissements du haut du cadre.
const ECART_FLECHE: f32 = 12.0;
/// Deux lignes de texte au-dessus du cadre.
const LIGNES_DU_HAUT: [f32; 2] = [13.0, 28.0];

/// Correspondance entre le terrain et le graphique, à la même échelle en distance et en hauteur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cadre {
    pub boite: Boite,
    /// Abscisse du bord gauche et altitude du bord bas (m).
    pub debut: f64,
    pub fond: f64,
    /// Points d'écran par mètre.
    pub echelle: f64,
}

impl Cadre {
    fn new(boite: Boite, etendue: &Etendue, hauteur_camera: Option<f64>) -> Self {
        let (largeur, hauteur) = (
            f64::from(boite.droite - boite.gauche),
            f64::from(boite.bas - boite.haut),
        );
        let haut = etendue.haut.max(hauteur_camera.unwrap_or(0.0)) + CIEL;
        let portee = etendue.droite - etendue.gauche;
        let echelle_jusqu_a = |fond: f64| (largeur / portee).min(hauteur / (haut - fond));
        let mut fond = etendue.bas - TERRE;
        let mut echelle = echelle_jusqu_a(fond);
        if etendue.haut - fond > hauteur / echelle / 2.0 {
            fond = etendue.bas - TERRE_MIN;
            echelle = echelle_jusqu_a(fond);
        }
        // Baisser le fond réduit l'échelle : quelques pas suffisent.
        for _ in 0..8 {
            if (etendue.plateforme_bas - fond) * echelle >= f64::from(SOUS_LA_CHAUSSEE) {
                break;
            }
            fond = etendue.plateforme_bas - f64::from(SOUS_LA_CHAUSSEE) / echelle;
            echelle = echelle_jusqu_a(fond);
        }
        let milieu = (etendue.gauche + etendue.droite) / 2.0;
        Self {
            boite,
            debut: milieu - largeur / echelle / 2.0,
            fond: etendue.zero + fond,
            echelle,
        }
    }

    pub fn x(&self, abscisse: f64) -> f32 {
        self.boite.gauche + ((abscisse - self.debut) * self.echelle) as f32
    }

    pub fn y(&self, altitude: f64) -> f32 {
        self.boite.bas - ((altitude - self.fond) * self.echelle) as f32
    }

    /// Abscisse (m) sous la position `x` du graphique.
    pub fn abscisse(&self, x: f32) -> f64 {
        self.debut + f64::from(x - self.boite.gauche) / self.echelle
    }

    fn point(&self, (abscisse, altitude): (f64, f64)) -> Point {
        (self.x(abscisse), self.y(altitude))
    }

    fn ligne(&self, points: &[(f64, f64)]) -> Vec<Point> {
        points.iter().map(|&p| self.point(p)).collect()
    }
}

/// Graphique prêt à peindre.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub cadre: Cadre,
    /// Formes du graphique du travers : peintes coupées au cadre.
    pub formes: Vec<Forme>,
    /// Formes de la bande du profil en long, sous la clé : peintes coupées à sa boîte.
    pub formes_du_long: Vec<Forme>,
    /// Formes de la clé de lecture, sous le graphique : peintes sans coupe.
    pub formes_de_la_cle: Vec<Forme>,
    /// Boîte de la bande du profil en long, en coordonnées de scène.
    pub boite_du_long: Boite,
    /// Une canopée dépasse le haut du cadre : le texte « canopée +… m » est posé.
    pub canopee: bool,
    pub textes: Vec<Texte>,
}

/// Largeur d'un texte, d'après le support.
pub type Mesure<'a> = &'a dyn Fn(&str, Police) -> f32;

/// Compose le graphique complet (travers, clé et profil en long) ; `None` si la place est trop petite.
pub fn composer(sujet: &Sujet, taille: (f32, f32), mesurer: Mesure) -> Option<Scene> {
    composer_avec(sujet, taille, mesurer, true, true)
}

/// Compose le graphique du travers seul avec sa clé de lecture.
#[allow(dead_code)]
pub fn composer_travers(sujet: &Sujet, taille: (f32, f32), mesurer: Mesure) -> Option<Scene> {
    composer_avec(sujet, taille, mesurer, false, true)
}

/// Compose le graphique du travers seul sans sa clé de lecture (export PDF : la clé est dessinée dans son bandeau).
pub fn composer_travers_sans_cle(
    sujet: &Sujet,
    taille: (f32, f32),
    mesurer: Mesure,
) -> Option<Scene> {
    composer_avec(sujet, taille, mesurer, false, false)
}

/// Part fixe minimale de la hauteur totale réservée au profil en long.
const PART_EN_LONG: f32 = 0.25;
/// Hauteur verticale ajoutée au relief du travers pour ses étiquettes (eau, flèches, etc.).
const MARGE_ETIQUETTES_TRAVERS: f32 = 88.0;

fn hauteur_utile_travers(sujet: &Sujet, largeur: f32) -> f32 {
    let largeur_cadre = f64::from(largeur - MARGE_GAUCHE - MARGE_DROITE);
    let portee = sujet.etendue.droite - sujet.etendue.gauche;
    if largeur_cadre <= 0.0 || portee <= 0.0 {
        return HAUTEUR_MIN;
    }
    let echelle = largeur_cadre / portee;
    let haut = sujet.etendue.haut.max(sujet.hauteur_camera) + CIEL;
    let fond = (sujet.etendue.bas - TERRE)
        .min(sujet.etendue.plateforme_bas - f64::from(SOUS_LA_CHAUSSEE) / echelle);
    (((haut - fond).max(0.0) * echelle) as f32 + MARGE_ETIQUETTES_TRAVERS).max(HAUTEUR_MIN)
}

/// Le travers d'une image exportée ne prend pas plus, même sur un fort relief.
const TRAVERS_MAX_EXPORT: f32 = 300.0;

/// Hauteur d'une image exportée, avec ou sans le profil en long : la place utile à chaque graphique, sans vide au-dessus.
pub fn hauteur_a_exporter(sujet: &Sujet, largeur: f32, mesurer: Mesure, avec_long: bool) -> f32 {
    let long = if avec_long {
        en_long::hauteur_souhaitee(sujet, largeur, mesurer).map_or(0.0, |long| ECART + long)
    } else {
        0.0
    };
    let travers = hauteur_utile_travers(sujet, largeur).min(TRAVERS_MAX_EXPORT);
    (MARGE_HAUT + travers + MARGE_BAS + hauteur_de_la_cle(sujet, largeur, mesurer) + long).ceil()
}

/// Voies d'un carrefour, en clair : « la D70, l'impasse de l'Abreuvoir ».
pub fn noms_des_voies(voies: &[String]) -> String {
    let noms: Vec<String> = voies.iter().map(|voie| nom_de_la_voie(voie)).collect();
    noms.join(", ")
}

/// Nom d'une voie de la BD TOPO en clair, avec son article ; tel quel s'il n'est pas reconnu.
pub fn nom_de_la_voie(voie: &str) -> String {
    coeur::pont::noms::route(voie).unwrap_or_else(|| voie.to_owned())
}

fn composer_avec(
    sujet: &Sujet,
    (largeur, hauteur): (f32, f32),
    mesurer: Mesure,
    avec_long: bool,
    avec_cle: bool,
) -> Option<Scene> {
    let photo = sujet.photo()?;
    let hauteur_cle = if avec_cle {
        hauteur_de_la_cle(sujet, largeur, mesurer)
    } else {
        0.0
    };
    // Profil en long sous la clé de lecture : au moins 0,25 de la fenêtre, et davantage s'il manque de place
    // alors que le haut du profil en travers reste libre.
    let en_long = if avec_long {
        let place_base = (hauteur * PART_EN_LONG).round();
        let disponible = (hauteur - MARGE_HAUT - MARGE_BAS - ECART - hauteur_cle).max(0.0);
        let plafond = (disponible - HAUTEUR_MIN).max(0.0);
        let place_long = match en_long::hauteur_souhaitee(sujet, largeur, mesurer) {
            Some(souhaitee) => {
                let libre_pour_long = (disponible - hauteur_utile_travers(sujet, largeur)).max(0.0);
                // Un peu à l'étroit plutôt qu'absent, tant que le travers garde la moitié de la place
                let minimale = en_long::hauteur_minimale(sujet, largeur, mesurer)
                    .filter(|&minimale| minimale <= disponible / 2.0)
                    .unwrap_or(0.0);
                place_base
                    .max(souhaitee.min(libre_pour_long))
                    .max(minimale)
                    .min(plafond)
            }
            None => place_base.min(plafond),
        };
        en_long::composer(sujet, largeur, place_long, mesurer)
    } else {
        None
    };
    // Haut de la clé de lecture, et bas du cadre qui en découle
    let haut_cle = match &en_long {
        Some(long) => hauteur - long.hauteur - ECART - hauteur_cle,
        None => hauteur - hauteur_cle,
    };
    let bas = haut_cle - MARGE_BAS;
    let boite = Boite {
        gauche: MARGE_GAUCHE,
        haut: MARGE_HAUT,
        droite: largeur - MARGE_DROITE,
        bas,
    };
    if boite.droite - boite.gauche < LARGEUR_MIN
        || boite.bas - boite.haut < HAUTEUR_MIN
        || sujet.etendue.droite <= sujet.etendue.gauche
    {
        return None;
    }
    // La caméra flotte à sa hauteur de prise de vue, dans le cadre aussi
    let mut atelier = Atelier {
        sujet,
        photo,
        cadre: Cadre::new(boite, sujet.etendue, Some(sujet.hauteur_camera)),
        largeur,
        mesurer,
        formes: Vec::new(),
        formes_de_la_cle: Vec::new(),
        textes: Vec::new(),
        etiquettes: Vec::new(),
        boites: Vec::new(),
        traces: Semis::default(),
        courbes: Semis::default(),
        canopee: false,
    };
    atelier.grille(haut_cle);
    atelier.terrain();
    atelier.talus();
    atelier.plateforme();
    atelier.bords();
    atelier.separateur();
    atelier.eau();
    atelier.nuage_fine();
    atelier.camera();
    atelier.chutes();
    atelier.source();
    let bas_des_avertissements = atelier.avertissements();
    atelier.accotements(bas_des_avertissements);
    if avec_cle {
        atelier.cle(haut_cle);
    }
    let mut scene = atelier.finir();
    // Le profil en long, décalé sous la clé de lecture, coupé à sa bande au moment de peindre
    if let Some(long) = en_long {
        let vers_le_bas = hauteur - long.hauteur;
        scene.formes_du_long = long
            .formes
            .into_iter()
            .map(|f| decaler(f, vers_le_bas))
            .collect();
        scene.textes.extend(
            long.textes
                .into_iter()
                .map(|t| decaler_texte(t, vers_le_bas)),
        );
        scene.boite_du_long = Boite {
            gauche: en_long::MARGE_GAUCHE,
            haut: vers_le_bas,
            droite: largeur - en_long::MARGE_DROITE,
            bas: hauteur,
        };
    }
    Some(scene)
}

/// Décale une forme de `vers_le_bas` points vers le bas (profil en long, sous le travers).
fn decaler(forme: Forme, vers_le_bas: f32) -> Forme {
    let deplacer = |p: &mut Point| p.1 += vers_le_bas;
    match forme {
        Forme::Trait {
            mut points,
            epaisseur,
            encre,
            tirets,
            resultat,
        } => {
            points.iter_mut().for_each(deplacer);
            Forme::Trait {
                points,
                epaisseur,
                encre,
                tirets,
                resultat,
            }
        }
        Forme::Surface {
            mut ligne,
            bas,
            encre,
        } => {
            ligne.iter_mut().for_each(deplacer);
            Forme::Surface {
                ligne,
                bas: bas + vers_le_bas,
                encre,
            }
        }
        Forme::Triangle(mut points, encre) => {
            points.iter_mut().for_each(deplacer);
            Forme::Triangle(points, encre)
        }
        Forme::Disque {
            mut centre,
            rayon,
            encre,
        } => {
            deplacer(&mut centre);
            Forme::Disque {
                centre,
                rayon,
                encre,
            }
        }
        Forme::Carre {
            mut centre,
            cote,
            encre,
        } => {
            deplacer(&mut centre);
            Forme::Carre {
                centre,
                cote,
                encre,
            }
        }
        Forme::Encadre(mut boite, encre) => {
            boite.haut += vers_le_bas;
            boite.bas += vers_le_bas;
            Forme::Encadre(boite, encre)
        }
    }
}

/// Décale un texte de `vers_le_bas` points vers le bas.
fn decaler_texte(mut texte: Texte, vers_le_bas: f32) -> Texte {
    texte.place.1 += vers_le_bas;
    texte
}

/// Scène en construction.
struct Atelier<'a> {
    sujet: &'a Sujet<'a>,
    photo: &'a Coupe,
    cadre: Cadre,
    largeur: f32,
    mesurer: Mesure<'a>,
    formes: Vec<Forme>,
    formes_de_la_cle: Vec<Forme>,
    textes: Vec<Texte>,
    etiquettes: Vec<Etiquette>,
    /// Textes fixes, que les étiquettes évitent.
    boites: Vec<Boite>,
    traces: Semis,
    courbes: Semis,
    /// Une canopée dépasse le haut du cadre.
    canopee: bool,
}

impl Atelier<'_> {
    fn montre(&self, element: Element) -> bool {
        self.sujet.montre(element)
    }

    fn visible(&self, coupe: &Coupe) -> Vec<(f64, f64)> {
        coupe.entre(self.sujet.etendue.gauche, self.sujet.etendue.droite)
    }

    fn largeur_du_texte(&self, ligne: &Ligne) -> f32 {
        (self.mesurer)(&ligne.texte, ligne.police)
    }

    /// Ajoute une forme que les étiquettes évitent.
    fn tracer(&mut self, forme: Forme) {
        if let Forme::Trait { points, .. } = &forme {
            self.traces.ajouter(points);
        }
        self.formes.push(forme);
    }

    fn ecrire(&mut self, ligne: Ligne, place: Point, align: Align) {
        self.textes.push(Texte {
            ligne,
            place,
            align,
            sur_fond: false,
        });
    }

    fn grille(&mut self, bas: f32) {
        let Cadre { boite, echelle, .. } = self.cadre;
        let etendue = self.sujet.etendue;
        let pas = [2.0, 5.0, 10.0]
            .into_iter()
            .find(|pas| (pas * echelle) as f32 >= ECART_GRADUATIONS)
            .unwrap_or(20.0);
        for k in (etendue.gauche / pas).ceil() as i32..=(etendue.droite / pas).floor() as i32 {
            let abscisse = f64::from(k) * pas;
            let x = self.cadre.x(abscisse);
            self.formes.push(Forme::plein(
                vec![(x, boite.haut), (x, boite.bas)],
                1.0,
                Encre::Grille,
            ));
            let texte = format!("{} m", nombre(abscisse.abs(), 0));
            self.ecrire(Ligne::legere(texte), (x, boite.bas + 10.0), Align::Milieu);
        }
        let hauteur = f64::from(boite.bas - boite.haut) / echelle;
        let pas = [0.25, 0.5, 1.0, 2.0, 5.0]
            .into_iter()
            .find(|pas| hauteur / pas <= 7.0)
            .unwrap_or(10.0);
        let fond = self.cadre.fond - etendue.zero;
        for k in (fond / pas).ceil() as i32..=((fond + hauteur) / pas).floor() as i32 {
            let relative = f64::from(k) * pas;
            let y = self.cadre.y(etendue.zero + relative);
            let points = vec![(boite.gauche, y), (boite.droite, y)];
            self.formes.push(if k == 0 {
                Forme::en_tirets(points, 1.0, Encre::Discret, (4.0, 3.0))
            } else {
                Forme::plein(points, 1.0, Encre::Grille)
            });
            let signe = if k > 0 { "+" } else { "" };
            let texte = format!("{signe}{}", nombre(relative, if pas < 1.0 { 2 } else { 0 }));
            self.ecrire(Ligne::legere(texte), (boite.gauche - 6.0, y), Align::Fin);
        }
        let y = bas - 9.0;
        let origine = match self.sujet.origine {
            Origine::Camera => "distance à la caméra",
            Origine::Axe => "distance à l'axe de la route",
        };
        for (texte, x, align) in [
            ("← gauche", boite.gauche, Align::Debut),
            (origine, (boite.gauche + boite.droite) / 2.0, Align::Milieu),
            ("droite →", boite.droite, Align::Fin),
        ] {
            self.ecrire(Ligne::legere(texte), (x, y), align);
        }
    }

    /// Travers où un résultat dessiné a été mesuré, s'il n'est pas celui de la photo.
    fn travers_de_mesure(&self, cote: Cote) -> Vec<f64> {
        let resultat = self.sujet.profil.cotes.du(cote);
        let chute = resultat.chute.filter(|_| self.montre(Element::Chute));
        let talus = resultat.talus.filter(|_| self.montre(Element::Talus));
        let mut sortie: Vec<f64> = [chute.map(|c| c.le_long), talus.map(|t| t.le_long)]
            .into_iter()
            .flatten()
            .filter(|&le_long| le_long != 0.0)
            .collect();
        sortie.dedup();
        sortie
    }

    fn terrain(&mut self) {
        let sujet = self.sujet;
        let mesures: Vec<(Cote, f64)> = Cote::TOUS
            .into_iter()
            .flat_map(|cote| {
                self.travers_de_mesure(cote)
                    .into_iter()
                    .map(move |le_long| (cote, le_long))
            })
            .collect();
        for coupe in sujet.coupes.iter().filter(|c| c.le_long != 0.0) {
            let points = self.cadre.ligne(&self.visible(coupe));
            self.courbes.ajouter(&points);
            let mesure = mesures.iter().any(|&(_, le_long)| le_long == coupe.le_long);
            self.tracer(if mesure {
                Forme::plein(points, 1.5, Encre::Discret)
            } else {
                Forme::en_tirets(points, 1.0, Encre::Discret, (3.0, 3.0))
            });
        }
        for (cote, le_long) in mesures {
            self.nommer_le_travers(cote, le_long);
        }
        let sol = self.cadre.ligne(&self.visible(self.photo));
        self.courbes.ajouter(&sol);
        self.formes.push(Forme::Surface {
            ligne: sol.clone(),
            bas: self.cadre.boite.bas,
            encre: Encre::Terre,
        });
        self.tracer(Forme::plein(sol, 2.5, Encre::Sol));
    }

    /// « travers à +5 m », au bout du travers, du côté mesuré.
    fn nommer_le_travers(&mut self, cote: Cote, le_long: f64) {
        let Some(points) = self.sujet.coupe(le_long).map(|c| self.visible(c)) else {
            return;
        };
        let (bout, align) = match cote {
            Cote::Gauche => (points.first(), Align::Debut),
            Cote::Droit => (points.last(), Align::Fin),
        };
        let Some(&bout) = bout else { return };
        let ancre = self.cadre.point(bout);
        self.etiquettes.push(Etiquette {
            lignes: vec![Ligne::legere(nom_du_travers(le_long))],
            ancre,
            depart: (ancre.0 - 2.0 * cote.signe() as f32, ancre.1 - 11.0),
            align,
            placement: Placement::Contre,
            au_dessus: false,
            hauteur: 0.0,
            plafond: None,
            priorite: 4,
            liaison: Encre::Discret,
        });
    }

    fn talus(&mut self) {
        if !self.montre(Element::Talus) {
            return;
        }
        for cote in Cote::TOUS {
            let Some(talus) = self.sujet.profil.cotes.du(cote).talus else {
                continue;
            };
            let Some(bord) = self.sujet.coupe(talus.le_long).and_then(|c| c.bord(cote)) else {
                continue;
            };
            let parties = talus.parties.map_or(vec![talus.pente], Vec::from);
            for pente in parties {
                let [haut, pied] = [pente.haut, pente.pied].map(|p| {
                    self.cadre
                        .point((bord + cote.signe() * p.distance, p.altitude))
                });
                self.tracer(Forme::Trait {
                    points: vec![haut, pied],
                    epaisseur: 5.0,
                    encre: Encre::Talus,
                    tirets: None,
                    resultat: Some(Resultat {
                        element: Element::Talus,
                        cote,
                    }),
                });
                let recale = if talus.manuel { " (recalé)" } else { "" };
                let milieu = ((haut.0 + pied.0) / 2.0, (haut.1 + pied.1) / 2.0);
                self.etiquettes.push(Etiquette {
                    lignes: vec![Ligne::forte(
                        format!("{}{recale}", nom_de_la_pente(&pente)),
                        Encre::Talus,
                    )],
                    ancre: milieu,
                    depart: (milieu.0, milieu.1 - 14.0),
                    align: Align::Milieu,
                    placement: Placement::Rangee,
                    au_dessus: false,
                    hauteur: 0.0,
                    plafond: None,
                    priorite: 2,
                    liaison: Encre::Talus,
                });
            }
        }
    }

    /// Bande grise entre les bords, et au-dessous sa largeur et son dévers.
    fn plateforme(&mut self) {
        let (gauche, droite) = self.photo.plateforme();
        let points = self.cadre.ligne(&self.photo.dessus());
        if droite <= gauche || points.len() < 2 {
            return;
        }
        let plus_bas = points.iter().fold(0.0_f32, |bas, p| bas.max(p.1));
        if self.montre(Element::Plateforme) {
            self.tracer(Forme::plein(points, 5.5, Encre::Plateforme));
        }
        // Le nom du pont de la BD TOPO, posé au-dessus de son tablier
        if let (Some(tablier), Some(nom)) = (self.photo.tablier, self.nom_du_pont()) {
            let centre = self.cadre.point((
                (self.sujet.etendue.gauche + self.sujet.etendue.droite) / 2.0,
                tablier,
            ));
            self.etiquettes.push(Etiquette {
                lignes: vec![Ligne::legere(nom)],
                ancre: (centre.0, centre.1 - 3.0),
                depart: (centre.0, centre.1 - 20.0),
                align: Align::Milieu,
                placement: Placement::Rangee,
                au_dessus: true,
                hauteur: 0.0,
                plafond: None,
                priorite: 4,
                liaison: Encre::Discret,
            });
        }
        let mut lignes = Vec::new();
        if let Some(largeur) = self.sujet.profil.largeur
            && self.montre(Element::Largeur)
        {
            let texte = format!("plateforme {} m", nombre(largeur.valeur, 1));
            lignes.push(Ligne::forte(texte, Encre::Texte));
        }
        if let Some(devers) = self.sujet.profil.devers.and_then(nom_du_devers)
            && self.montre(Element::Devers)
        {
            lignes.push(Ligne::forte(devers, Encre::Texte));
        }
        if lignes.is_empty() {
            return;
        }
        let milieu = (gauche + droite) / 2.0;
        let altitude = self.photo.tablier.or(self.photo.altitude(milieu));
        let ancre = self
            .cadre
            .point((milieu, altitude.unwrap_or(self.sujet.etendue.zero)));
        self.etiquettes.push(Etiquette {
            lignes,
            ancre,
            depart: (ancre.0, plus_bas + 20.0),
            align: Align::Milieu,
            placement: Placement::Contre,
            au_dessus: false,
            hauteur: 0.0,
            plafond: None,
            priorite: 3,
            liaison: Encre::Discret,
        });
    }

    /// Trait de chaque bord, son nom et d'où il vient, au-dessus du cadre.
    fn bords(&mut self) {
        if !self.montre(Element::Bords) {
            return;
        }
        for cote in Cote::TOUS {
            let (Some(bord), Some(abscisse)) = (self.photo.bords.du(cote), self.photo.bord(cote))
            else {
                continue;
            };
            let (nom, precision) = nom_du_bord(bord.origine);
            let lignes = [Ligne::forte(nom, Encre::Texte), Ligne::legere(precision)];
            let x = self.cadre.x(abscisse);
            let haut = self.cadre.boite.haut;
            let pied = self
                .photo
                .altitude_du_dessus(abscisse)
                .map_or(self.cadre.boite.bas, |z| self.cadre.y(z));
            let points = vec![(x, haut - 6.0), (x, pied)];
            self.tracer(if est_mesure(bord.origine) {
                Forme::plein(points, 1.2, Encre::Texte)
            } else {
                Forme::en_tirets(points, 1.2, Encre::Texte, (9.0, 5.0))
            });
            // Nom vers l'extérieur, sauf s'il sortait du graphique.
            let large = lignes
                .iter()
                .map(|l| self.largeur_du_texte(l))
                .fold(0.0, f32::max)
                + 8.0;
            let vers_la_gauche = match cote {
                Cote::Gauche => x - large > 2.0,
                Cote::Droit => x + large > self.largeur - 2.0,
            };
            let (x, align) = if vers_la_gauche {
                (x - 4.0, Align::Fin)
            } else {
                (x + 4.0, Align::Debut)
            };
            let boite = Boite::du_texte((x, LIGNES_DU_HAUT[0]), align, large, 2);
            self.boites.push(boite);
            for (ligne, y) in lignes.into_iter().zip(LIGNES_DU_HAUT) {
                self.ecrire(ligne, (x, y), align);
            }
        }
    }

    /// Trait jaune pâle à la largeur de chaque accotement, et sa flèche depuis le bord : un repère, il n'entre dans aucun calcul.
    fn accotements(&mut self, bas_des_avertissements: f32) {
        if !self.montre(Element::Accotements) {
            return;
        }
        let Boite {
            gauche,
            droite,
            bas,
            ..
        } = self.cadre.boite;
        let y = bas_des_avertissements + ECART_FLECHE;
        for cote in Cote::TOUS {
            let Some(bord) = self.photo.bord(cote) else {
                continue;
            };
            let largeur = self.sujet.recalage.accotement(cote);
            let abscisse = bord + cote.signe() * largeur;
            let (depart, x) = (self.cadre.x(bord), self.cadre.x(abscisse));
            if !(gauche..=droite).contains(&x) {
                continue;
            }
            let sol = self.photo.altitude(abscisse);
            let pied = sol.map_or(bas, |z| self.cadre.y(z));
            let trait_ = |points| Forme::plein(points, 1.5, Encre::Accotement);
            self.tracer(trait_(vec![(x, y - 8.0), (x, pied)]));
            self.tracer(trait_(vec![(depart, y), (x, y)]));
            // Vers l'intérieur de la flèche à chaque bout
            let dedans = (x - depart).signum() * ((x - depart).abs() / 2.0).min(6.0);
            for (bout, recul) in [(depart, dedans), (x, -dedans)] {
                let pointe = [(bout, y), (bout + recul, y - 3.0), (bout + recul, y + 3.0)];
                self.formes.push(Forme::Triangle(pointe, Encre::Accotement));
            }
            let milieu = f32::midpoint(depart, x);
            let texte = format!("accotement {} m", nombre(largeur, 2));
            self.etiquettes.push(Etiquette {
                lignes: vec![Ligne::forte(texte, Encre::Accotement)],
                ancre: (milieu, y),
                depart: (milieu, y + 12.0),
                align: Align::Milieu,
                placement: Placement::Contre,
                au_dessus: true,
                hauteur: 0.0,
                plafond: None,
                priorite: 6,
                liaison: Encre::Accotement,
            });
        }
    }

    fn separateur(&mut self) {
        let nuage = self.sujet.nuage.and_then(|n| n.separateur);
        let Some((debut, fin)) = nuage
            .or(self.photo.separateur.map(|s| (s.debut, s.fin)))
            .filter(|_| self.montre(Element::Separateur))
        else {
            return;
        };
        let milieu = (debut + fin) / 2.0;
        let altitude = self
            .photo
            .tablier
            .or(self.photo.altitude(milieu))
            .unwrap_or(self.sujet.etendue.zero);
        let (x, y) = self.cadre.point((milieu, altitude));
        self.tracer(Forme::plein(
            vec![(x, y - 2.0), (x, y - 18.0)],
            3.0,
            Encre::Texte,
        ));
        self.etiquettes.push(Etiquette {
            lignes: vec![Ligne::legere("séparateur de chaussée")],
            ancre: (x, y - 10.0),
            depart: (x, y - 28.0),
            align: Align::Milieu,
            placement: Placement::Rangee,
            au_dessus: true,
            hauteur: 0.0,
            plafond: None,
            priorite: 5,
            liaison: Encre::Discret,
        });
    }

    /// Dessous du tablier (points d'écran) : les étiquettes posées sur le fond franchi ne montent pas dessus,
    /// elles s'écartent sur les côtés où le terrain laisse la place.
    fn plafond_du_tablier(&self) -> Option<f32> {
        let tablier = self.photo.tablier?;
        Some(self.cadre.point((0.0, tablier)).1 - 6.0)
    }

    /// Nom du pont de la photo dans la BD TOPO : celui de l'ouvrage à tablier qui la porte.
    fn nom_du_pont(&self) -> Option<&str> {
        let long = self.sujet.profil.en_long.as_ref()?;
        let ouvrage = long
            .ouvrages
            .iter()
            .find(|o| o.de <= 0.0 && 0.0 <= o.a && o.tablier.is_some())?;
        ouvrage.nom.as_deref()
    }

    /// Eau de la BD TOPO : bande bleue horizontale au niveau de l'eau sur les surfaces traversées — le point le plus
    /// bas du terrain sur la traversée, car l'eau est plate et le laser n'y voit que sa surface —, coupée aux limites
    /// du graphique et interrompue là où le terrain remonte (rive, levée de terre) ; triangle bleu et nom relié par un
    /// connecteur bleu sur chaque cours d'eau croisé, placé comme les autres étiquettes.
    fn eau(&mut self) {
        if !self.montre(Element::Eau) {
            return;
        }
        for traversee in &self.sujet.profil.eau.traverses {
            let (de, a) = (traversee.de.min(traversee.a), traversee.de.max(traversee.a));
            // Coupée aux limites du graphique, comme la ligne du terrain.
            let (de, a) = (
                de.max(self.sujet.etendue.gauche),
                a.min(self.sujet.etendue.droite),
            );
            let points = self.photo.entre(de, a);
            let Some(niveau) = points.iter().map(|&(_, z)| z).reduce(f64::min) else {
                continue;
            };
            for (debut, fin) in etendues_au_niveau(&points, niveau) {
                let points = [(debut, niveau), (fin, niveau)]
                    .map(|(x, z)| {
                        let (px, py) = self.cadre.point((x, z));
                        (px, py - 3.0)
                    })
                    .into();
                self.tracer(Forme::plein(points, 5.0, Encre::Eau));
            }
            // Le nom de l'eau traversée, au-dessus de sa bande, relié comme les autres étiquettes.
            let (x, y) = self.cadre.point(((de + a) / 2.0, niveau));
            self.etiquettes.push(Etiquette {
                lignes: vec![Ligne {
                    texte: nom_de_la_surface(traversee.nom.as_deref(), &traversee.nature),
                    police: Police::LEGERE,
                    encre: Encre::EauTexte,
                }],
                ancre: (x, y - 3.0),
                depart: (x, y - 28.0),
                align: Align::Milieu,
                placement: Placement::Rangee,
                au_dessus: true,
                hauteur: HAUTEUR_ETIQUETTE_EAU,
                plafond: self.plafond_du_tablier(),
                priorite: 5,
                liaison: Encre::Eau,
            });
        }
        for cours in &self.sujet.profil.eau.cours {
            let etendue =
                (self.sujet.etendue.gauche..=self.sujet.etendue.droite).contains(&cours.x);
            let Some(altitude) = self.photo.altitude(cours.x).filter(|_| etendue) else {
                continue;
            };
            let (x, y) = self.cadre.point((cours.x, altitude));
            self.formes.push(Forme::Triangle(
                [(x - 6.0, y - 14.0), (x + 6.0, y - 14.0), (x, y - 4.0)],
                Encre::Eau,
            ));
            let nom = nom_du_cours(cours.nom.as_deref(), &cours.nature);
            self.etiquettes.push(Etiquette {
                lignes: vec![Ligne {
                    texte: nom,
                    police: Police::LEGERE,
                    encre: Encre::EauTexte,
                }],
                // Le connecteur arrive au sommet du triangle ; sa place de départ est assez loin
                // (> RELIEE) pour que la liaison soit toujours dessinée, comme pour la chute.
                ancre: (x, y - 14.0),
                depart: (x, y - 34.0),
                align: Align::Milieu,
                placement: Placement::Rangee,
                au_dessus: true,
                hauteur: HAUTEUR_ETIQUETTE_EAU,
                plafond: self.plafond_du_tablier(),
                priorite: 5,
                liaison: Encre::Eau,
            });
        }
    }

    /// Analyse fine du nuage LiDAR HD : herbe au sol posée sur le terrain ou le tablier (pointillé), lignes blanches
    /// en carrés sur la plateforme, hauteur maximale de la végétation (ligne lissée) et surface de
    /// l'eau, coupée en haut du cadre et interrompue là où elles s'interrompent (portage du site,
    /// `drawVegetation` et `drawWater`).
    fn nuage_fine(&mut self) {
        let Some(nuage) = self.sujet.nuage else {
            return;
        };
        let (gauche, droite) = (self.sujet.etendue.gauche, self.sujet.etendue.droite);
        if self.montre(Element::Herbe) {
            let morceaux = nuage.herbe.iter().flat_map(|&(debut, fin)| {
                self.photo.dessus_entre(debut.max(gauche), fin.min(droite))
            });
            for points in morceaux {
                if points.len() < 2 {
                    continue;
                }
                let mut ligne = self.cadre.ligne(&points);
                for point in &mut ligne {
                    point.1 -= 3.0;
                }
                self.tracer(Forme::en_tirets(ligne, 3.0, Encre::Herbe, (2.0, 3.0)));
            }
        }
        if self.montre(Element::Peinture) {
            let (bord_gauche, bord_droit) = self.photo.plateforme();
            let (debut_terrain, fin_terrain) = (
                self.photo.points.first().map_or(gauche, |&(x, _)| x),
                self.photo.points.last().map_or(droite, |&(x, _)| x),
            );
            // Sur la plateforme seulement, à 1 m près : ailleurs, herbe ou cailloux clairs en bande étroite
            for &ligne in &nuage.lignes {
                if ligne < gauche.max(debut_terrain).max(bord_gauche - 1.0)
                    || ligne > droite.min(fin_terrain).min(bord_droit + 1.0)
                {
                    continue;
                }
                let altitude = self
                    .photo
                    .altitude_du_dessus(ligne)
                    .unwrap_or(self.sujet.etendue.zero);
                let (x, y) = self.cadre.point((ligne, altitude));
                self.formes.push(Forme::Carre {
                    centre: (x, y - 3.0),
                    cote: 6.0,
                    encre: Encre::Peinture,
                });
            }
        }
        if self.montre(Element::Vegetation) {
            let lissee = vegetation_lissee(&nuage.vegetation);
            for partie in parties_de(&lissee, gauche, droite) {
                let mut ligne: Vec<Point> = self
                    .cadre
                    .ligne(&partie)
                    .into_iter()
                    .map(|(x, y)| (x, y.max(self.cadre.boite.haut)))
                    .collect();
                // La ligne part du haut du cadre : elle ne coupe pas les étiquettes posées au-dessus.
                if ligne.len() < 2 {
                    continue;
                }
                self.tracer(Forme::plein(
                    std::mem::take(&mut ligne),
                    2.0,
                    Encre::Vegetation,
                ));
            }
            self.nommer_la_canopee(&lissee, gauche, droite);
        }
        if self.montre(Element::Eau) {
            for partie in parties_de(&nuage.eau, gauche, droite) {
                let mut ligne: Vec<Point> = self
                    .cadre
                    .ligne(&partie)
                    .into_iter()
                    .map(|(x, y)| (x, y.max(self.cadre.boite.haut)))
                    .collect();
                if ligne.len() < 2 {
                    continue;
                }
                self.tracer(Forme::plein(std::mem::take(&mut ligne), 3.0, Encre::Eau));
            }
        }
    }

    /// Une canopée plus haute que le cadre : sa hauteur au-dessus de la plateforme, écrite en haut du
    /// graphique, sans connecteur, à la place du site (`drawVegetation`). Le plus haut de chaque côté
    /// nomme le sien ; sans place libre à côté des textes déjà posés, la légende le dit seule.
    fn nommer_la_canopee(&mut self, lissee: &[(f64, f64)], gauche: f64, droite: f64) {
        let sommet = self.cadre.fond
            + f64::from(self.cadre.boite.bas - self.cadre.boite.haut) / self.cadre.echelle;
        let zero = self.sujet.etendue.zero;
        let mut sommets: [Option<(f64, f64)>; 2] = [None; 2];
        for &(x, z) in lissee
            .iter()
            .filter(|&(x, _)| (gauche..=droite).contains(x))
        {
            let cote = usize::from(x >= 0.0);
            if sommets[cote].is_none_or(|(_, haut)| z > haut) {
                sommets[cote] = Some((x, z));
            }
        }
        for (x, z) in sommets.into_iter().flatten() {
            if z <= sommet {
                continue;
            }
            self.canopee = true;
            let (px, _) = self.cadre.point((x, z));
            let x_texte = px.clamp(
                self.cadre.boite.gauche + 50.0,
                self.cadre.boite.droite - 50.0,
            );
            let y_texte = self.cadre.boite.haut + etiquettes::HAUT_RANGEE;
            let ligne = Ligne {
                texte: format!("canopée +{} m", nombre(z - zero, 0)),
                police: Police::LEGERE,
                encre: Encre::Vegetation,
            };
            let boite = Boite::du_texte(
                (x_texte, y_texte),
                Align::Milieu,
                self.largeur_du_texte(&ligne),
                1,
            );
            if self.boites.iter().any(|b| b.touche(&boite)) {
                continue;
            }
            self.boites.push(boite);
            self.ecrire(ligne, (x_texte, y_texte), Align::Milieu);
        }
    }

    /// Point bleu : la caméra, à sa hauteur de prise de vue, à l'échelle du graphique.
    fn camera(&mut self) {
        if !self.montre(Element::Camera) {
            return;
        }
        let zero = self.sujet.etendue.zero;
        let centre = self.cadre.point((0.0, zero + self.sujet.hauteur_camera));
        let pied = self.cadre.point((0.0, zero));
        self.tracer(Forme::en_tirets(
            vec![pied, centre],
            1.2,
            Encre::Discret,
            (2.0, 3.0),
        ));
        self.traces.ajouter(&[centre]);
        self.formes.push(Forme::Disque {
            centre,
            rayon: 5.0,
            encre: Encre::Camera,
        });
        self.etiquettes.push(Etiquette {
            lignes: vec![Ligne::legere("caméra")],
            ancre: centre,
            depart: (centre.0 + 9.0, centre.1),
            align: Align::Debut,
            placement: Placement::Contre,
            au_dessus: true,
            hauteur: 0.0,
            plafond: None,
            priorite: 6,
            liaison: Encre::Discret,
        });
    }

    /// Hauteur du tablier au-dessus de la surface dessous (le fond franchi) : une cotation verticale, du tablier
    /// au point le plus bas du fond sous la plateforme, flèches aux deux bouts, étiquette reliée comme les autres.
    fn chute_du_tablier(&mut self) {
        let Some(tablier) = self.photo.tablier else {
            return;
        };
        let Some((abscisse, fond)) = self.photo.fond_sous_le_tablier() else {
            return;
        };
        let haut = self.cadre.point((abscisse, tablier));
        let bas = self.cadre.point((abscisse, fond));
        // La cotation, entre les deux pointes
        self.tracer(Forme::plein(
            vec![(haut.0, haut.1 + POINTE), (bas.0, bas.1 - POINTE)],
            2.0,
            Encre::Chute,
        ));
        // Pointe vers le tablier en haut, vers le fond en bas
        self.formes.push(Forme::Triangle(
            [
                haut,
                (haut.0 - 4.0, haut.1 + POINTE),
                (haut.0 + 4.0, haut.1 + POINTE),
            ],
            Encre::Chute,
        ));
        self.formes.push(Forme::Triangle(
            [
                bas,
                (bas.0 - 4.0, bas.1 - POINTE),
                (bas.0 + 4.0, bas.1 - POINTE),
            ],
            Encre::Chute,
        ));
        let milieu = ((haut.0 + bas.0) / 2.0, (haut.1 + bas.1) / 2.0);
        self.etiquettes.push(Etiquette {
            lignes: vec![Ligne::forte(
                format!("chute {} m", nombre(tablier - fond, 1)),
                Encre::Chute,
            )],
            ancre: milieu,
            depart: (milieu.0, milieu.1 - 14.0),
            align: Align::Milieu,
            placement: Placement::Rangee,
            au_dessus: false,
            hauteur: 0.0,
            plafond: self.plafond_du_tablier(),
            priorite: 1,
            liaison: Encre::Chute,
        });
    }

    /// Niveau du bord prolongé jusqu'au point le plus bas, et flèche de la chute.
    fn chutes(&mut self) {
        if !self.montre(Element::Chute) {
            return;
        }
        self.chute_du_tablier();
        for cote in Cote::TOUS {
            let Some(chute) = self.sujet.profil.cotes.du(cote).chute else {
                continue;
            };
            let Some((bord, depart_x, haut)) = self.sujet.coupe(chute.le_long).and_then(|c| {
                let bord = c.bord(cote)?;
                let depart_x = bord + cote.signe() * chute.depart;
                Some((bord, depart_x, c.altitude(depart_x)?))
            }) else {
                continue;
            };
            let pied = bord + cote.signe() * chute.distance;
            let depart = self.cadre.point((depart_x, haut));
            let coude = self.cadre.point((pied, haut));
            let bout = self.cadre.point((pied, haut - chute.hauteur));
            self.tracer(Forme::en_tirets(
                vec![depart, coude],
                1.2,
                Encre::Chute,
                (4.0, 3.0),
            ));
            self.tracer(Forme::Trait {
                points: vec![coude, (bout.0, (bout.1 - POINTE).max(coude.1))],
                epaisseur: 2.0,
                encre: Encre::Chute,
                tirets: None,
                resultat: Some(Resultat {
                    element: Element::Chute,
                    cote,
                }),
            });
            let epaule = bout.1 - POINTE;
            self.formes.push(Forme::Triangle(
                [bout, (bout.0 - 4.0, epaule), (bout.0 + 4.0, epaule)],
                Encre::Chute,
            ));
            let au_moins = if chute.au_moins { "≥ " } else { "" };
            let recalee = if chute.manuel { " (recalée)" } else { "" };
            let texte = format!("chute {au_moins}{} m{recalee}", nombre(chute.hauteur, 1));
            let milieu = (bout.0, (coude.1 + bout.1) / 2.0);
            self.etiquettes.push(Etiquette {
                lignes: vec![Ligne::forte(texte, Encre::Chute)],
                ancre: milieu,
                depart: (milieu.0, milieu.1 - 14.0),
                align: Align::Milieu,
                placement: Placement::Rangee,
                au_dessus: false,
                hauteur: 0.0,
                plafond: None,
                priorite: 1,
                liaison: Encre::Chute,
            });
        }
    }

    /// Modèle de terrain et incertitude des hauteurs, en haut, à la place libre la plus proche du milieu de la chaussée.
    fn source(&mut self) {
        let profil = self.sujet.profil;
        let lignes = [
            Ligne::forte(format!("Mesure {}", profil.source.nom()), Encre::Texte),
            Ligne::legere(format!(
                "hauteurs à ±{} m",
                nombre(profil.incertitude_hauteur, 1)
            )),
        ];
        let largeur = lignes
            .iter()
            .map(|l| self.largeur_du_texte(l))
            .fold(0.0, f32::max)
            + 8.0;
        let (gauche, droite) = self.photo.plateforme();
        let milieu = self.cadre.x((gauche + droite) / 2.0);
        let boite = |x: f32| Boite::du_texte((x, LIGNES_DU_HAUT[0]), Align::Milieu, largeur, 2);
        let place = (0..(self.largeur / 10.0) as i32)
            .flat_map(|k| [milieu - 10.0 * k as f32, milieu + 10.0 * k as f32])
            .find(|&x| {
                let boite = boite(x);
                boite.gauche >= 2.0
                    && boite.droite <= self.largeur - 2.0
                    && !self.boites.iter().any(|b| b.touche(&boite))
            });
        // Sans place, elle reste dite dans la légende.
        let Some(x) = place else { return };
        self.boites.push(boite(x));
        for (ligne, y) in lignes.into_iter().zip(LIGNES_DU_HAUT) {
            self.ecrire(ligne, (x, y), Align::Milieu);
        }
    }

    /// Ce qui rend le profil peu sûr, dans le coin haut droit du cadre ; rend le bas de leur dernière rangée. Graphique
    /// étroit : réduits à leur sujet s'ils ne tiennent pas côte à côte, la légende dit le reste.
    fn avertissements(&mut self) -> f32 {
        let photo = self.photo;
        let textes: Vec<(&str, &str)> = [
            (self.sujet.carrefour).map(|_| ("Carrefour", " : bords peu sûrs")),
            // Sur le tablier, l'avertissement suivant suffit
            (self.sujet.abords_de_pont && photo.tablier.is_none())
                .then_some(("Abords d'un pont", " : relief peut-être faux")),
            photo.tablier.map(|_| {
                let suite = if photo.surface.is_empty() {
                    " : chutes de bord et dévers non mesurés"
                } else {
                    " : chutes de bord non mesurées"
                };
                ("Sur le tablier", suite)
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let ligne = |texte: String| Ligne::forte(format!("⚠ {texte}"), Encre::Vigilance);
        let mut lignes: Vec<Ligne> = textes
            .iter()
            .map(|(titre, suite)| ligne(format!("{titre}{suite}")))
            .collect();
        let largeur = |l: &Ligne| self.largeur_du_texte(l) + 14.0;
        let place = self.cadre.boite.droite - self.cadre.boite.gauche - 2.0;
        if lignes.iter().map(|l| largeur(l) + 6.0).sum::<f32>() - 6.0 > place {
            lignes = textes
                .iter()
                .map(|(titre, _)| ligne((*titre).to_owned()))
                .collect();
        }
        let bout = self.cadre.boite.droite - 2.0;
        let (mut droite, mut haut) = (bout, self.cadre.boite.haut + 2.0);
        for ligne in lignes {
            let largeur = self.largeur_du_texte(&ligne) + 14.0;
            // Même réduits, ils ne tiennent pas : le suivant va dessous plutôt que sur les graduations.
            if droite < bout && droite - largeur < self.cadre.boite.gauche {
                (droite, haut) = (bout, haut + 24.0);
            }
            let boite = Boite {
                gauche: droite - largeur,
                haut,
                droite,
                bas: haut + 22.0,
            };
            self.formes.push(Forme::Encadre(boite, Encre::Vigilance));
            let place = (droite - largeur / 2.0, (boite.haut + boite.bas) / 2.0);
            self.ecrire(ligne, place, Align::Milieu);
            self.boites.push(boite);
            droite = boite.gauche - 6.0;
        }
        haut + 22.0
    }

    /// Un échantillon et un mot par élément dessiné, sous le graphique.
    fn cle(&mut self, haut: f32) {
        let mots: Vec<_> = mots_de_la_cle(self.sujet)
            .into_iter()
            .filter(|mot| mot.montre)
            .collect();
        let places = places_de_la_cle(&mots, self.largeur, self.mesurer);
        for (mot, (x, rangee)) in mots.into_iter().zip(places) {
            let y = haut + (rangee as f32 + 0.5) * RANGEE_CLE;
            self.formes_de_la_cle.push(Forme::Trait {
                points: vec![(x, y), (x + ECHANTILLON, y)],
                epaisseur: mot.epaisseur,
                encre: mot.encre,
                tirets: mot.tirets,
                resultat: None,
            });
            self.ecrire(
                Ligne::legere(mot.texte),
                (x + ECHANTILLON + ECART_MOT, y),
                Align::Debut,
            );
        }
    }

    /// Place les étiquettes, les dernières, entre tout ce qui est dessiné.
    fn finir(self) -> Scene {
        let Self {
            cadre,
            mesurer,
            mut formes,
            formes_de_la_cle,
            mut textes,
            etiquettes,
            boites,
            traces,
            courbes,
            canopee,
            ..
        } = self;
        let obstacles = Obstacles {
            cadre: cadre.boite,
            traces,
            courbes,
            boites,
        };
        let largeur = |lignes: &[Ligne]| {
            lignes
                .iter()
                .map(|l| mesurer(&l.texte, l.police))
                .fold(0.0, f32::max)
        };
        for posee in etiquettes::placer(etiquettes, obstacles, largeur) {
            if let Some(&bout) = posee.liaison.last() {
                formes.push(Forme::plein(posee.liaison, 1.0, posee.etiquette.liaison));
                formes.push(Forme::Disque {
                    centre: bout,
                    rayon: 2.5,
                    encre: posee.etiquette.liaison,
                });
            }
            let (x, y) = posee.place;
            for (rang, ligne) in posee.etiquette.lignes.into_iter().enumerate() {
                textes.push(Texte {
                    ligne,
                    place: (x, y + rang as f32 * etiquettes::INTERLIGNE),
                    align: posee.align,
                    sur_fond: true,
                });
            }
        }
        Scene {
            cadre,
            formes,
            formes_du_long: Vec::new(),
            formes_de_la_cle,
            boite_du_long: cadre.boite,
            canopee,
            textes,
        }
    }
}

/// Échantillon de la clé de lecture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mot {
    pub(crate) texte: String,
    pub(crate) montre: bool,
    pub(crate) encre: Encre,
    pub(crate) epaisseur: f32,
    pub(crate) tirets: Option<(f32, f32)>,
}

/// Éléments que ce profil contient, masqués ou non.
pub(crate) fn mots_de_la_cle(sujet: &Sujet) -> Vec<Mot> {
    let montre = |element| sujet.preferences.montre(element);
    let mot = |texte: &str, montre, encre, epaisseur, tirets| Mot {
        texte: texte.to_owned(),
        montre,
        encre,
        epaisseur,
        tirets,
    };
    let mut mots = vec![mot("terrain de la photo", true, Encre::Sol, 2.5, None)];
    if let Some(texte) = nom_des_voisins(sujet) {
        mots.push(mot(&texte, true, Encre::Discret, 1.0, Some((3.0, 3.0))));
    }
    if sujet.contient(Element::Plateforme) {
        let dessinee = montre(Element::Plateforme);
        mots.push(mot("plateforme", dessinee, Encre::Plateforme, 5.5, None));
    }
    let bords: Vec<bool> = sujet.photo().map_or(Vec::new(), |photo| {
        Cote::TOUS
            .iter()
            .filter_map(|&cote| photo.bords.du(cote).map(|b| est_mesure(b.origine)))
            .collect()
    });
    for (mesure, nom, tirets) in [
        (true, "bord mesuré", None),
        (false, "bord supposé", Some((9.0, 5.0))),
    ] {
        if bords.contains(&mesure) {
            let dessines = montre(Element::Bords);
            mots.push(mot(nom, dessines, Encre::Texte, 1.2, tirets));
        }
    }
    for (element, nom, encre, epaisseur) in [
        (Element::Accotements, "accotement", Encre::Accotement, 1.5),
        (Element::Separateur, "séparateur", Encre::Texte, 3.0),
        (Element::Chute, "chute", Encre::Chute, 2.0),
        (Element::Talus, "talus", Encre::Talus, 5.0),
    ] {
        if sujet.contient(element) {
            mots.push(mot(nom, montre(element), encre, epaisseur, None));
        }
    }
    if sujet.contient(Element::Eau) {
        mots.push(mot("eau", montre(Element::Eau), Encre::Eau, 5.0, None));
    }
    if sujet.contient(Element::Herbe) {
        mots.push(mot(
            "herbe au sol",
            montre(Element::Herbe),
            Encre::Herbe,
            3.0,
            Some((2.0, 3.0)),
        ));
    }
    if sujet.contient(Element::Vegetation) {
        mots.push(mot(
            "végétation",
            montre(Element::Vegetation),
            Encre::Vegetation,
            2.0,
            None,
        ));
    }
    mots
}

/// « travers à ±5 et 10 m », d'après les travers retenus ; `None` sans voisin.
pub fn nom_des_voisins(sujet: &Sujet) -> Option<String> {
    let mut distances: Vec<f64> = sujet
        .coupes
        .iter()
        .map(|c| c.le_long.abs())
        .filter(|&d| d > 0.0)
        .collect();
    distances.sort_by(f64::total_cmp);
    distances.dedup();
    let distances: Vec<String> = distances.iter().map(|&d| nombre(d, 0)).collect();
    (!distances.is_empty()).then(|| format!("travers à ±{} m", distances.join(" et ")))
}

/// Début et rangée de chaque mot.
fn places_de_la_cle(mots: &[Mot], largeur: f32, mesurer: Mesure) -> Vec<(f32, usize)> {
    let (mut x, mut rangee) = (MARGE_GAUCHE, 0);
    mots.iter()
        .map(|mot| {
            let place = ECHANTILLON + ECART_MOT + mesurer(&mot.texte, Police::LEGERE);
            if x > MARGE_GAUCHE && x + place > largeur - MARGE_DROITE {
                (x, rangee) = (MARGE_GAUCHE, rangee + 1);
            }
            let debut = x;
            x += place + ECART_CLE;
            (debut, rangee)
        })
        .collect()
}

/// Comptée avec les éléments masqués : cocher une case ne change pas la place du graphique.
fn hauteur_de_la_cle(sujet: &Sujet, largeur: f32, mesurer: Mesure) -> f32 {
    let places = places_de_la_cle(&mots_de_la_cle(sujet), largeur, mesurer);
    places
        .last()
        .map_or(0.0, |&(_, rangee)| (rangee + 1) as f32 * RANGEE_CLE)
}

pub fn nom_du_travers(le_long: f64) -> String {
    let signe = if le_long > 0.0 { "+" } else { "−" };
    format!("travers à {signe}{} m", nombre(le_long.abs(), 0))
}

/// Nom à écrire pour un cours d'eau : toponyme de la BD TOPO, sinon sa nature en minuscules, sinon « cours d'eau ».
pub fn nom_du_cours(nom: Option<&str>, nature: &str) -> String {
    nom.map(str::to_owned)
        .or_else(|| (!nature.is_empty()).then(|| nature.to_lowercase()))
        .unwrap_or_else(|| "cours d'eau".to_owned())
}

/// Nom d'une surface d'eau traversée : toponyme, sinon la nature en minuscules, sinon « surface d'eau ».
fn nom_de_la_surface(nom: Option<&str>, nature: &str) -> String {
    nom.map(str::to_owned)
        .or_else(|| (!nature.is_empty()).then(|| nature.to_lowercase()))
        .unwrap_or_else(|| "surface d'eau".to_owned())
}

/// Tolérance de niveau pour la bande d'eau : la précision annoncée de la lecture LiDAR HD.
const TOLERANCE_EAU: f64 = 0.2;

/// Étendues consécutives du terrain au niveau `niveau`, à la tolérance près : l'eau dessinée s'interrompt là où le
/// terrain remonte (rive, levée de terre). Une étendue est (première abscisse, dernière abscisse).
fn etendues_au_niveau(points: &[(f64, f64)], niveau: f64) -> Vec<(f64, f64)> {
    let mut etendues = Vec::new();
    let mut courante: Option<(f64, f64)> = None;
    for &(x, z) in points {
        if z <= niveau + TOLERANCE_EAU {
            courante = Some(match courante {
                Some((debut, _)) => (debut, x),
                None => (x, x),
            });
        } else if let Some(etendue) = courante.take() {
            etendues.push(etendue);
        }
    }
    if let Some(etendue) = courante {
        etendues.push(etendue);
    }
    etendues
}

/// Segments d'une série de cases (abscisse, altitude) entre les bornes : coupés là où elles sortent des
/// bornes ou s'écartent de plus d'un demi-mètre de la précédente (portage du site : « M » après un trou).
fn parties_de(cases: &[(f64, f64)], gauche: f64, droite: f64) -> Vec<Vec<(f64, f64)>> {
    let mut parties: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut partie: Vec<(f64, f64)> = Vec::new();
    let couper = |partie: &mut Vec<(f64, f64)>, parties: &mut Vec<Vec<(f64, f64)>>| {
        if partie.len() > 1 {
            parties.push(std::mem::take(partie));
        } else {
            partie.clear();
        }
    };
    for &(x, z) in cases {
        if !(gauche..=droite).contains(&x) {
            couper(&mut partie, &mut parties);
            continue;
        }
        if partie
            .last()
            .is_some_and(|&(precedente, _)| x - precedente > 0.5 + 1e-6)
        {
            couper(&mut partie, &mut parties);
        }
        partie.push((x, z));
    }
    couper(&mut partie, &mut parties);
    parties
}

/// Hauteurs de végétation lissées, portage du site (`drawVegetation`) : le plus haut des cases voisines
/// à ±0,25 m — une case où le laser n'a touché que des branches basses ne creuse pas — puis la moyenne
/// sur ±1 m — le feuillage des arbres sans dents de scie. Fenêtres glissantes en O(N).
fn vegetation_lissee(veg: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if veg.is_empty() {
        return Vec::new();
    }
    let n = veg.len();
    // Maximum glissant sur ±0,25 m, par deque monotone.
    let mut haut = vec![0.0_f64; n];
    let mut fenetre: Vec<usize> = Vec::new();
    let (mut push, mut vieille) = (0, 0);
    for (i, &(xi, _)) in veg.iter().enumerate() {
        while push < n && veg[push].0 <= xi + 0.25 + 1e-6 {
            let zv = veg[push].1;
            while fenetre.len() > vieille
                && let Some(&dernier) = fenetre.last()
                && veg[dernier].1 <= zv
            {
                fenetre.pop();
            }
            fenetre.push(push);
            push += 1;
        }
        while vieille < fenetre.len() && veg[fenetre[vieille]].0 < xi - 0.25 - 1e-6 {
            vieille += 1;
        }
        haut[i] = fenetre.get(vieille).map_or(veg[i].1, |&k| veg[k].1);
    }
    // Moyenne glissante sur ±1 m.
    let mut lissee = Vec::with_capacity(n);
    let (mut premier, mut dernier, mut somme) = (0, 0, 0.0);
    for &(x, _) in veg.iter() {
        while dernier < n && veg[dernier].0 <= x + 1.0 + 1e-6 {
            somme += haut[dernier];
            dernier += 1;
        }
        while premier < dernier && veg[premier].0 < x - 1.0 - 1e-6 {
            somme -= haut[premier];
            premier += 1;
        }
        lissee.push((x, somme / (dernier - premier).max(1) as f64));
    }
    lissee
}

/// « talus 45 % », « paroi 150 % », ou « paroi » seule : le modèle de terrain adoucit un mur, son pourcentage serait faux.
fn nom_de_la_pente(pente: &Pente) -> String {
    let pourcentage = nombre(100.0 * pente.valeur(), 0);
    match pente.nature() {
        NaturePente::Talus => format!("talus {pourcentage} %"),
        NaturePente::Paroi => format!("paroi {pourcentage} %"),
        NaturePente::ParoiVerticale => "paroi".to_owned(),
    }
}

/// Le bord a été lu sur ce travers, ou placé par l'utilisateur ; sinon, c'est une hypothèse.
fn est_mesure(origine: OrigineBord) -> bool {
    origine.est_lu() || origine == OrigineBord::Manuel
}

fn nom_du_bord(origine: OrigineBord) -> (&'static str, &'static str) {
    match origine {
        OrigineBord::Relief => ("bord", "rupture de pente"),
        OrigineBord::Tablier => ("bord", "lu sur le tablier"),
        OrigineBord::Voisins => ("bord supposé", "travers voisins"),
        OrigineBord::LargeurType => ("bord supposé", "largeur type"),
        OrigineBord::Manuel => ("bord", "réglé"),
    }
}

/// Dévers arrondi au point : l'écart entre travers n'autorise pas mieux.
pub fn valeur_du_devers(pente: f64) -> String {
    if pente.abs() < 0.5 {
        "moins de 1 %".to_owned()
    } else {
        format!("{} %", nombre(pente.abs(), 0))
    }
}

/// En bref sur le graphique ; `None` s'il n'est pas déterminé.
fn nom_du_devers(devers: Devers) -> Option<String> {
    let fleche = |pente: f64| match pente {
        p if p.abs() < 0.5 => "",
        p if p > 0.0 => " →",
        _ => " ←",
    };
    let valeur = valeur_du_devers;
    match devers {
        Devers::Unique(pente) => Some(format!("dévers {}{}", valeur(pente), fleche(pente))),
        Devers::Toit(pente) => Some(format!("toit {}", valeur(pente))),
        Devers::ParMoitie { gauche, droite } => Some(format!(
            "dévers{} {} | {}{}",
            fleche(gauche),
            valeur(gauche),
            valeur(droite),
            fleche(droite)
        )),
        Devers::Indetermine => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::{Cas, largeur_approchee};
    use coeur::profil::{AnalyseFine, CoursEau, Eau, Franchissement, TraverseeEau};

    const TAILLE: (f32, f32) = (1100.0, 360.0);

    fn composee(cas: &Cas) -> Scene {
        composer(&cas.sujet(), TAILLE, &largeur_approchee).expect("assez de place")
    }

    #[test]
    fn la_fleche_d_accotement_passe_sous_les_avertissements_d_un_graphique_etroit() {
        let mut cas = Cas::en_remblai();
        cas.regler(Poignee::Accotement(Cote::Droit), 5.0);
        cas.carrefour = Some(Carrefour {
            distance: 10.0,
            voies: vec!["D70".to_owned()],
        });
        let sujet = Sujet {
            abords_de_pont: true,
            ..cas.sujet()
        };
        let scene = composer(&sujet, (280.0, 330.0), &largeur_approchee).expect("assez de place");
        let bas = scene
            .formes
            .iter()
            .filter_map(|forme| match forme {
                Forme::Encadre(boite, Encre::Vigilance) => Some(boite.bas),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(bas.len() == 2 && bas[0] < bas[1], "deux rangées : {bas:?}");
        let pointes: Vec<_> = scene
            .formes
            .iter()
            .filter_map(|forme| match forme {
                Forme::Triangle(points, Encre::Accotement) => Some(points),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(!pointes.is_empty(), "flèche dessinée");
        assert!(pointes.iter().all(|(_, y)| *y > bas[1]), "{pointes:?}");
    }

    /// Plus haut : le relief sous un ouvrage demande un grand profil en long.
    fn composee_haute(cas: &Cas) -> Scene {
        composer(&cas.sujet(), (1100.0, 720.0), &largeur_approchee).expect("assez de place")
    }

    fn contient(scene: &Scene, debut: &str) -> bool {
        scene
            .textes
            .iter()
            .any(|t| t.ligne.texte.starts_with(debut))
    }

    fn composee_avec_nuage(cas: &Cas, nuage: &AnalyseFine) -> Scene {
        let sujet = Sujet {
            nuage: Some(nuage),
            ..cas.sujet()
        };
        composer(&sujet, TAILLE, &largeur_approchee).expect("assez de place")
    }

    fn nuage_en_remblai(vegetation: Vec<(f64, f64)>) -> AnalyseFine {
        AnalyseFine {
            points_sol: 100,
            reference: 100.0,
            lignes: Vec::new(),
            herbe: Vec::new(),
            separateur: None,
            vegetation,
            eau: Vec::new(),
        }
    }

    #[test]
    fn la_canopee_coupee_en_haut_est_nommee() {
        let cas = Cas::en_remblai();
        // Une canopée à 10 m au-dessus de la plateforme, de part et d'autre de la route.
        let nuage = nuage_en_remblai(vec![(-8.0, 260.0), (8.0, 260.0)]);
        let scene = composee_avec_nuage(&cas, &nuage);
        assert!(scene.canopee, "la canopée est dite à la légende");
        let nommee: Vec<&Texte> = scene
            .textes
            .iter()
            .filter(|t| t.ligne.texte.starts_with("canopée +"))
            .collect();
        assert_eq!(nommee.len(), 2, "un texte par côté");
        for texte in nommee {
            // Posé en haut du cadre, à la place du site, il n'en sort pas.
            assert!(texte.place.0 >= scene.cadre.boite.gauche + 40.0);
            assert!(texte.place.0 <= scene.cadre.boite.droite - 40.0);
            assert!(texte.place.1 >= scene.cadre.boite.haut);
        }
    }

    #[test]
    fn la_canopee_dans_le_cadre_n_est_pas_nommee() {
        let cas = Cas::en_remblai();
        let nuage = nuage_en_remblai(vec![(-8.0, 250.2), (8.0, 250.2)]);
        let scene = composee_avec_nuage(&cas, &nuage);
        assert!(!scene.canopee);
        assert!(!contient(&scene, "canopée"));
    }

    #[test]
    fn la_cle_et_le_long_ont_leurs_formes_a_part() {
        let scene = composee_haute(&Cas::en_remblai());
        assert!(
            !scene.formes_du_long.is_empty(),
            "le profil en long est dessiné"
        );
        assert!(!scene.formes_de_la_cle.is_empty(), "la clé est dessinée");
        // La clé est sous le cadre : coupé à lui, son échantillon disparaîtrait.
        for forme in &scene.formes_de_la_cle {
            let Forme::Trait { points, .. } = forme else {
                continue;
            };
            assert!(points.iter().all(|&(_, y)| y >= scene.cadre.boite.bas));
        }
    }

    #[test]
    fn le_graphique_dit_tout_ce_que_le_profil_contient() {
        let scene = composee(&Cas::en_remblai());
        for debut in [
            "chute ",
            "talus ",
            "plateforme ",
            "bord",
            "caméra",
            "Mesure LiDAR HD",
            "hauteurs à ±0,2 m",
            "← gauche",
            "droite →",
            "distance à la caméra",
            "terrain de la photo",
            "travers à ±5 et 10 m",
        ] {
            assert!(contient(&scene, debut), "« {debut} » manque");
        }
    }

    /// La caméra est dessinée à sa hauteur de prise de vue, à l'échelle, même sans position vérifiée :
    /// plus de repli « axe » posé à 8 px au-dessus de la plateforme.
    #[test]
    fn la_camera_est_a_sa_hauteur_meme_sans_position_verifiee() {
        let cas = Cas::en_remblai();
        let sujet = Sujet {
            origine: Origine::Axe,
            ..cas.sujet()
        };
        let scene = composer(&sujet, TAILLE, &largeur_approchee).expect("assez de place");
        assert!(
            contient(&scene, "caméra"),
            "le point porte l'étiquette « caméra »"
        );
        assert!(!contient(&scene, "axe"), "plus de mention « axe »");
        let zero = sujet.etendue.zero;
        let attendu = scene.cadre.point((0.0, zero + sujet.hauteur_camera)).1;
        assert!(
            scene.formes.iter().any(|f| matches!(
                f,
                Forme::Disque {
                    centre,
                    encre: Encre::Camera,
                    ..
                } if (centre.1 - attendu).abs() < 0.5
            )),
            "le point bleu est à la hauteur de la caméra, à l'échelle"
        );
    }

    #[test]
    fn l_echelle_est_la_meme_en_distance_et_en_hauteur() {
        let cadre = composee(&Cas::en_remblai()).cadre;
        let (a, b) = (cadre.point((0.0, 100.0)), cadre.point((1.0, 101.0)));
        assert!(((b.0 - a.0) - (a.1 - b.1)).abs() < 1e-3);
        assert!((cadre.abscisse(cadre.x(3.25)) - 3.25).abs() < 1e-4);
    }

    #[test]
    fn masquer_un_element_le_retire_sans_deplacer_le_graphique() {
        let mut cas = Cas::en_remblai();
        let complet = composee(&cas);
        for element in Element::TOUS {
            cas.preferences.montrer(element, false);
        }
        cas.preferences.coupes_voisines = [false; 2];
        cas.recalculer();
        let epure = composee(&cas);
        assert_eq!(epure.cadre.echelle, complet.cadre.echelle);
        assert_eq!(epure.cadre.debut, complet.cadre.debut);
        for debut in ["chute ", "talus ", "plateforme ", "bord", "caméra"] {
            assert!(!contient(&epure, debut), "« {debut} » reste");
        }
    }

    #[test]
    fn le_pont_montre_le_fond_franchi_sous_son_tablier() {
        let scene = composee_haute(&Cas::sur_un_pont());
        // Le fond brut sous le tablier, en remplissage plus clair, et son nom
        assert!(scene.formes_du_long.iter().any(|f| matches!(
            f,
            Forme::Surface {
                encre: Encre::FondPont,
                ..
            }
        )));
        assert!(contient(&scene, "terrain naturel (LiDAR)"));
        assert!(contient(&scene, "pont"));
        // Masqué : plus de fond dessous ; le marqueur part avec les ouvrages
        let mut cas = Cas::sur_un_pont();
        cas.preferences.montrer(Element::Fond, false);
        assert!(
            composee_haute(&cas)
                .formes_du_long
                .iter()
                .all(|f| !matches!(
                    f,
                    Forme::Surface {
                        encre: Encre::FondPont,
                        ..
                    }
                ))
        );
        cas.preferences.montrer(Element::Ouvrages, false);
        assert!(!contient(&composee_haute(&cas), "pont"));
    }

    /// L'altitude RTK du sol sous la caméra (photo posée dessus) mesure le tablier : la légende le dit.
    #[test]
    fn la_legende_dit_d_ou_vient_le_tablier() {
        let dit = |cas: &Cas, source: &str| {
            crate::profil::legende::lecture(&cas.sujet(), false)
                .iter()
                .any(|ligne| ligne.contains(source))
        };
        let mut cas = Cas::sur_le_tablier();
        cas.releve.tablier_rtk = Some(250.0);
        cas.recalculer();
        assert!(dit(&cas, "altitude RTK de la photo"));
        // Sans le point RTK, le tablier vient de la droite des culées
        cas.releve.tablier_rtk = None;
        cas.recalculer();
        assert!(dit(&cas, "droite entre les culées"));
    }

    #[test]
    fn le_creux_comble_est_un_tiret_au_dessus_du_profil() {
        let scene = composee_haute(&Cas::sur_un_creux());
        assert!(contient(&scene, "creux comblé"));
        assert!(scene.formes.iter().any(|f| matches!(
            f,
            Forme::Trait {
                encre: Encre::Texte,
                tirets: Some(_),
                ..
            }
        )));
    }

    #[test]
    fn le_tablier_previent_que_chutes_et_devers_ne_sont_pas_mesures() {
        let scene = composee_haute(&Cas::sur_le_tablier());
        assert!(scene.textes.iter().any(|t| {
            t.ligne
                .texte
                .contains("Sur le tablier : chutes de bord et dévers non mesurés")
        }));
        // Pont plus loin sur la route : pas d'avertissement.
        assert!(
            !composee_haute(&Cas::sur_un_pont())
                .textes
                .iter()
                .any(|t| t.ligne.texte.contains("Sur le tablier"))
        );
    }

    /// Tablier lu dans le nuage : bords mesurés, dévers écrit, et l'avertissement ne parle plus que des chutes.
    #[test]
    fn le_tablier_du_nuage_montre_ses_bords_et_son_devers() {
        let mut cas = Cas::sur_le_tablier();
        let points = crate::profil::essais::points_du_tablier(&cas.releve);
        assert!(cas.releve.poser_le_tablier(&points));
        cas.recalculer();
        let scene = composee_haute(&cas);
        let ecrit = |mots: &str| scene.textes.iter().any(|t| t.ligne.texte.contains(mots));
        for attendu in [
            "Sur le tablier : chutes de bord non mesurées",
            "lu sur le tablier",
            "dévers",
        ] {
            assert!(ecrit(attendu), "{attendu}");
        }
        assert!(!ecrit("largeur type"));
    }

    /// Sur un tablier, la plateforme est celle du pont : les accotements n'ont pas de sens, ni trait, ni
    /// étiquette, ni clé de lecture.
    #[test]
    fn sur_un_tablier_les_accotements_quittent_le_graphique() {
        assert!(!contient(
            &composee_haute(&Cas::sur_le_tablier()),
            "accotement"
        ));
        // Hors tablier, ils reviennent
        assert!(contient(&composee_haute(&Cas::en_remblai()), "accotement"));
    }

    /// Sur un tablier, la hauteur de chute est cotée du tablier au fond dessous, au point le plus bas du fond
    /// sous la plateforme : un trait vertical fléché aux deux bouts, et son étiquette.
    #[test]
    fn le_tablier_cote_sa_hauteur_de_chute() {
        // La cotation : trait de 2 points d'épaisseur, sans tiret, sans côté de bord
        let cotation = |f: &Forme| {
            matches!(
                f,
                Forme::Trait {
                    encre: Encre::Chute,
                    tirets: None,
                    resultat: None,
                    epaisseur: 2.0,
                    ..
                }
            )
        };
        let scene = composee_haute(&Cas::sur_le_tablier());
        assert!(contient(&scene, "chute"), "la cotation du tablier");
        assert!(scene.formes.iter().any(cotation));
        // Hors tablier, la seule chute dessinée est celle d'un bord : pas de cotation
        assert!(
            !composee_haute(&Cas::en_remblai())
                .formes
                .iter()
                .any(cotation)
        );
    }

    /// Photo posée sur un pont dont le MNT lit le fond franchi : la plateforme se pose à l'altitude du tablier,
    /// au-dessus du terrain dessous, et le graphique la prend comme hauteur 0.
    #[test]
    fn la_plateforme_se_pose_sur_le_tablier_au_dessus_du_fond() {
        let cas = Cas::sur_le_tablier();
        let sujet = cas.sujet();
        let photo = sujet.photo().expect("travers de la photo");
        let tablier = photo.tablier.expect("plateforme posée sur le tablier");
        assert!(
            photo.altitude(0.0).expect("fond lu") < tablier - 0.5,
            "le fond franchi descend sous le tablier"
        );
        assert_eq!(sujet.etendue.zero, tablier);
        // Dessinée à plat, à la hauteur du tablier
        let scene = composee_haute(&cas);
        assert!(scene.formes.iter().any(|f| matches!(
            f,
            Forme::Trait {
                encre: Encre::Plateforme,
                ..
            }
        )));
        for forme in &scene.formes {
            // La bande du profil en long suit le tablier incliné ; la plateforme du travers, elle, est à plat
            if let Forme::Trait {
                points,
                epaisseur: 5.5,
                encre: Encre::Plateforme,
                ..
            } = forme
            {
                assert!(
                    points.iter().all(|p| (p.1 - points[0].1).abs() < 1.0),
                    "plateforme à plat au tablier"
                );
            }
        }
    }

    /// Le profil en long pose la plateforme du tablier sur son trait du sol (3 points au-dessus), pas en dessous.
    #[test]
    fn le_long_pose_la_plateforme_sur_le_tablier() {
        let cas = Cas::sur_le_tablier();
        let long = en_long::composer(&cas.sujet(), 1100.0, 500.0, &largeur_approchee)
            .expect("assez de place");
        let sol = long
            .formes
            .iter()
            .filter_map(|f| match f {
                Forme::Trait {
                    points,
                    epaisseur: 2.5,
                    encre: Encre::Sol,
                    ..
                } => Some(points),
                _ => None,
            })
            .next()
            .expect("trait du sol");
        let bandes: Vec<&Vec<Point>> = long
            .formes
            .iter()
            .filter_map(|f| match f {
                Forme::Trait {
                    points,
                    epaisseur: 6.0,
                    encre: Encre::Plateforme,
                    ..
                } => Some(points),
                _ => None,
            })
            .collect();
        assert!(!bandes.is_empty(), "plateforme du tablier dessinée en long");
        for bande in &bandes {
            for &(x, y) in bande.iter() {
                // Altitude écran du sol à ce x, interpolée entre ses deux points qui l'encadrent
                let Some((p, q)) = sol.iter().zip(sol.iter().skip(1)).find(|(_, q)| q.0 >= x)
                else {
                    panic!("x hors du trait du sol");
                };
                let sy = p.1 + (q.1 - p.1) * (x - p.0) / (q.0 - p.0);
                assert!(
                    (sy - y - 3.0).abs() <= 0.6,
                    "la plateforme doit être posée 3 points au-dessus du tablier"
                );
            }
        }
    }

    /// Le fond franchi tient dans le cadre du long, sans recouvrir la terre des abords, et l'eau reste au creux.
    #[test]
    fn le_long_montre_tout_le_fond_franchi() {
        let mut cas = Cas::sur_le_tablier();
        let ouvrages = &mut cas.calcule.profil.en_long.as_mut().expect("long").ouvrages;
        ouvrages[0].fond = Some(coeur::profil::Fond::Eau);
        let long = en_long::composer(&cas.sujet(), 1100.0, 250.0, &largeur_approchee)
            .expect("assez de place");
        let etendue = |ligne: &[Point]| (ligne[0].0, ligne[ligne.len() - 1].0);
        let surfaces = |voulue: Encre| -> Vec<(f32, f32)> {
            let formes = long.formes.iter();
            formes
                .filter_map(|f| match f {
                    Forme::Surface { ligne, bas, encre } if *encre == voulue => {
                        assert!(ligne.iter().all(|p| p.1 <= *bas), "le fond sort du cadre");
                        Some(etendue(ligne))
                    }
                    _ => None,
                })
                .collect()
        };
        let (terre, berges, eau) = (
            surfaces(Encre::Terre),
            surfaces(Encre::FondPont),
            surfaces(Encre::FondPontEau),
        );
        assert_eq!((terre.len(), berges.len(), eau.len()), (2, 2, 1));
        assert!(terre[0].1 <= berges[0].0 && berges[1].1 <= terre[1].0);
        assert!(berges[0].1 <= eau[0].0 && eau[0].1 <= berges[1].0);
    }

    #[test]
    fn l_eau_du_fond_s_arrete_aux_berges() {
        let fond = [
            (-4.0, 99.0),
            (-2.0, 97.1),
            (0.0, 97.0),
            (2.0, 97.2),
            (4.0, 98.0),
            (6.0, 97.1),
        ];
        assert_eq!(en_long::creux_en_eau(&fond), 1..4);
        assert_eq!(en_long::creux_en_eau(&[]), 0..0);
    }

    #[test]
    fn une_descente_s_ecrit_sans_signe_moins() {
        let mut cas = Cas::en_remblai();
        let long = cas.calcule.profil.en_long.as_mut().expect("long");
        (long.pente, long.cassure) = (-1.8, None);
        let sujet = cas.sujet();
        let long = sujet.profil.en_long.as_ref().expect("long");
        assert_eq!(
            en_long::titre(long, &sujet),
            "Profil en long : descente de 1,8 %"
        );
    }

    /// Les traits de bord s'arrêtent sur le tablier, non sur le fond franchi.
    #[test]
    fn les_bords_s_arretent_au_tablier() {
        let cas = Cas::sur_le_tablier();
        let scene = composee(&cas);
        let tablier = cas
            .sujet()
            .photo()
            .and_then(|c| c.tablier)
            .expect("tablier");
        let y = scene.cadre.point((0.0, tablier)).1;
        let haut = scene.cadre.boite.haut - 6.0;
        let pieds: Vec<f32> = scene
            .formes
            .iter()
            .filter_map(|f| match f {
                Forme::Trait { points, .. } if points.len() == 2 && points[0].1 == haut => {
                    Some(points[1].1)
                }
                _ => None,
            })
            .collect();
        assert_eq!(pieds.len(), 2);
        assert!(
            pieds.iter().all(|pied| (pied - y).abs() < 6.0),
            "{pieds:?} contre {y}"
        );
    }

    /// Le tablier d'un grand pont dépasse la grille (±50 m) : la plateforme y est coupée, elle ne déborde pas
    /// des côtés du graphique.
    #[test]
    fn la_plateforme_du_long_ne_deborde_pas_du_graphique() {
        let cas = Cas::sur_un_grand_pont();
        let long = en_long::composer(&cas.sujet(), 1100.0, 500.0, &largeur_approchee)
            .expect("assez de place");
        let bandes: Vec<&Vec<Point>> = long
            .formes
            .iter()
            .filter_map(|f| match f {
                Forme::Trait {
                    points,
                    epaisseur: 6.0,
                    encre: Encre::Plateforme,
                    ..
                } => Some(points),
                _ => None,
            })
            .collect();
        assert!(!bandes.is_empty(), "plateforme du grand pont dessinée");
        let (bord_gauche, bord_droite) = (en_long::MARGE_GAUCHE, 1100.0 - en_long::MARGE_DROITE);
        for bande in &bandes {
            for &(x, _) in bande.iter() {
                assert!(
                    x >= bord_gauche - 0.5 && x <= bord_droite + 0.5,
                    "la plateforme déborde du graphique"
                );
            }
        }
    }

    #[test]
    fn les_etiquettes_ne_se_recouvrent_pas() {
        let scene = composee(&Cas::en_remblai());
        let boites: Vec<Boite> = scene
            .textes
            .iter()
            .map(|t| {
                let largeur = largeur_approchee(&t.ligne.texte, t.ligne.police);
                let boite = Boite::du_texte(t.place, t.align, largeur, 1);
                // Deux lignes d'une même étiquette se touchent.
                Boite {
                    haut: boite.haut + 1.0,
                    bas: boite.bas - 1.0,
                    ..boite
                }
            })
            .collect();
        for (i, a) in boites.iter().enumerate() {
            for (j, b) in boites.iter().enumerate().skip(i + 1) {
                assert!(
                    !a.touche(b),
                    "« {} » sur « {} »",
                    scene.textes[i].ligne.texte,
                    scene.textes[j].ligne.texte
                );
            }
        }
    }

    /// Pont nommé dans la BD TOPO : son nom est posé au-dessus du tablier du travers, et il remplace le mot
    /// « pont » au profil en long.
    #[test]
    fn le_nom_du_pont_se_dessine() {
        let cas = Cas::sur_le_pont_nomme();
        let scene = composee(&cas);
        // Au travers : au-dessus du tablier
        let tablier = cas
            .sujet()
            .photo()
            .expect("travers de la photo")
            .tablier
            .expect("posée sur le tablier");
        let y_tablier = scene.cadre.point((0.0, tablier)).1;
        let places: Vec<Point> = scene
            .textes
            .iter()
            .filter(|t| t.ligne.texte == "pont de la Vouge")
            .filter(|t| t.place.1 < scene.cadre.boite.bas)
            .map(|t| t.place)
            .collect();
        assert!(!places.is_empty(), "nom du pont affiché au travers");
        for place in places {
            assert!(
                place.1 - 8.0 <= y_tablier + 1.5,
                "le nom du pont est posé au-dessus du tablier"
            );
        }
        // Au profil en long : le nom remplace le mot « pont »
        assert!(
            scene
                .textes
                .iter()
                .any(|t| t.ligne.texte == "pont de la Vouge")
        );
        assert!(!scene.textes.iter().any(|t| t.ligne.texte == "pont"));
    }

    /// Eau du fond sous un tablier : son nom reste sous le tablier, il s'écarte sur les côtés au lieu de se coller
    /// au-dessous.
    #[test]
    fn l_eau_sous_un_tablier_ne_monte_pas_au_dessus() {
        let mut cas = Cas::sur_le_tablier();
        cas.calcule.profil.eau = Eau {
            cours: vec![CoursEau {
                x: -5.0,
                nom: Some("le ruisseau".to_owned()),
                nature: "Ruisseau".to_owned(),
            }],
            traverses: vec![TraverseeEau {
                de: -8.0,
                a: -2.0,
                nom: Some("la mare".to_owned()),
                nature: "Plan d'eau".to_owned(),
            }],
            franchissements: vec![],
        };
        let scene = composee_haute(&cas);
        let tablier = cas
            .sujet()
            .photo()
            .expect("travers de la photo")
            .tablier
            .expect("posée sur le tablier");
        let y_tablier = scene.cadre.point((0.0, tablier)).1;
        for texte in &scene.textes {
            if ["la mare", "le ruisseau"].contains(&texte.ligne.texte.as_str()) {
                // Le haut d'un texte d'une ligne est 8 points au-dessus de sa place (son milieu de hauteur).
                assert!(
                    texte.place.1 - 8.0 >= y_tablier - 6.0 - 0.5,
                    "« {} » monte au-dessus du tablier",
                    texte.ligne.texte
                );
            }
        }
    }

    #[test]
    fn l_eau_de_la_bd_topo_se_dessine() {
        let mut cas = Cas::en_remblai();
        assert!(!contient(&composee(&cas), "la Vouge"));
        cas.calcule.profil.eau = Eau {
            cours: vec![CoursEau {
                x: 3.0,
                nom: Some("la Vouge".to_owned()),
                nature: "Ruisseau".to_owned(),
            }],
            traverses: vec![TraverseeEau {
                de: 6.0,
                a: 8.0,
                nom: Some("l'étang".to_owned()),
                nature: "Plan d'eau".to_owned(),
            }],
            franchissements: vec![Franchissement {
                le_long: 15.0,
                nom: Some("la Vouge".to_owned()),
                nature: "Ruisseau".to_owned(),
            }],
        };
        let scene = composee(&cas);
        assert!(contient(&scene, "la Vouge"));
        // Le nom de l'eau traversée est posé au-dessus de sa bande
        assert!(contient(&scene, "l'étang"));
        // La clé de lecture parle de l'eau
        assert!(contient(&scene, "eau"));
        // Un plan d'eau plus large que la vue : sa bande ne doit pas déborder du graphique
        cas.calcule.profil.eau.traverses.push(TraverseeEau {
            de: -60.0,
            a: 60.0,
            nom: None,
            nature: "Plan d'eau".to_owned(),
        });
        let scene = composee(&cas);
        let bandes: Vec<&Vec<Point>> = scene
            .formes
            .iter()
            .filter_map(|forme| match forme {
                Forme::Trait {
                    points,
                    epaisseur: 5.0,
                    encre: Encre::Eau,
                    ..
                } => Some(points),
                _ => None,
            })
            .collect();
        assert!(!bandes.is_empty());
        let cadre = &scene.cadre;
        let (gauche, droite) = (
            cadre.x(cas.calcule.etendue.gauche),
            cadre.x(cas.calcule.etendue.droite),
        );
        for bande in &bandes {
            assert!(bande.len() >= 2);
            // L'eau est plate : toute la bande est à la même hauteur.
            let ys: Vec<f32> = bande.iter().map(|p| p.1).collect();
            assert!(
                ys.iter().all(|y| (y - ys[0]).abs() < 1e-3),
                "la bande grimpe : {ys:?}"
            );
            // Rien hors du graphique.
            assert!(bande.iter().all(|p| p.0 >= gauche && p.0 <= droite));
        }
        // Sur [6, 8], le terrain descend le long du talus et ne revient au fond qu'à 7,5 m : la bande
        // s'interrompt à la pente au lieu de la couvrir.
        let bande = bandes
            .iter()
            .find(|b| b[0].0 >= cadre.x(6.0) && b[0].0 <= cadre.x(8.0))
            .expect("bande du plan d'eau sur le talus");
        assert!(bande[0].0 >= cadre.x(7.4));
        // Le nom du cours d'eau est relié à son triangle par un connecteur bleu : trait fin, puis point à son ancre.
        let (x, _) = cadre.point((3.0, 0.0));
        assert!(scene.formes.iter().any(|forme| match forme {
            Forme::Trait {
                points,
                epaisseur: 1.0,
                encre: Encre::Eau,
                ..
            } => points.last().is_some_and(|&(px, _)| (px - x).abs() < 1.0),
            _ => false,
        }));
        assert!(scene.formes.iter().any(|forme| matches!(
            forme,
            Forme::Disque {
                encre: Encre::Eau,
                ..
            }
        )));
        // Sur le profil en long, le cours d'eau franchi porte un triangle bleu et son nom en bleu léger
        assert!(
            scene
                .formes
                .iter()
                .any(|forme| matches!(forme, Forme::Triangle(_, Encre::Eau)))
        );
        assert!(scene.textes.iter().any(|t| t.ligne.texte == "la Vouge"
            && t.ligne.police == Police::LEGERE
            && t.ligne.encre == Encre::EauTexte));
        // La légende aussi, avec les distances
        let lecture = crate::profil::legende::lecture(&cas.sujet(), false);
        assert!(lecture.iter().any(|ligne| ligne.starts_with(
            "Bleu : eau de la BD TOPO (la Vouge à 3,0 m à droite, l'étang de 6,0 à 8,0 m à droite"
        )));
        assert!(
            lecture
                .iter()
                .any(|ligne| ligne.contains("Triangle bleu : cours d'eau que la route franchit"))
        );
        // Masquée, l'eau ne se dessine plus
        cas.preferences.montrer(Element::Eau, false);
        assert!(!contient(&composee(&cas), "la Vouge"));
        assert!(!contient(&composee(&cas), "l'étang"));
        let lecture = crate::profil::legende::lecture(&cas.sujet(), false);
        assert!(!lecture.iter().any(|ligne| ligne.contains("Triangle bleu")));
    }

    #[test]
    fn un_carrefour_proche_est_signale() {
        let mut cas = Cas::en_remblai();
        assert!(!contient(&composee(&cas), "⚠"));
        cas.carrefour = Some(Carrefour {
            distance: 8.0,
            voies: vec!["D16".to_owned()],
        });
        assert!(contient(&composee(&cas), "⚠ Carrefour"));
    }

    #[test]
    fn les_avertissements_restent_dans_un_graphique_etroit() {
        let mut cas = Cas::en_remblai();
        cas.carrefour = Some(Carrefour {
            distance: 8.0,
            voies: vec!["D16".to_owned()],
        });
        let sujet = Sujet {
            abords_de_pont: true,
            ..cas.sujet()
        };
        for largeur in [280.0, 460.0, 1100.0] {
            let scene =
                composer(&sujet, (largeur, 360.0), &largeur_approchee).expect("assez de place");
            let boites: Vec<Boite> = scene
                .formes
                .iter()
                .filter_map(|forme| match forme {
                    Forme::Encadre(boite, Encre::Vigilance) => Some(*boite),
                    _ => None,
                })
                .collect();
            assert_eq!(boites.len(), 2);
            assert!(boites.iter().all(|b| b.gauche >= MARGE_GAUCHE), "{largeur}");
            assert_eq!(boites[0].haut == boites[1].haut, largeur > 400.0);
            assert_eq!(contient(&scene, "⚠ Carrefour :"), largeur > 1000.0);
        }
    }

    /// À la plus petite taille de la fenêtre, aucun texte du graphique n'en recouvre un autre.
    #[test]
    fn les_etiquettes_ne_se_recouvrent_pas_dans_un_petit_graphique() {
        let mut cas = Cas::en_remblai();
        cas.regler(Poignee::Accotement(Cote::Droit), 5.0);
        cas.regler(Poignee::Accotement(Cote::Gauche), -5.0);
        cas.carrefour = Some(Carrefour {
            distance: 8.0,
            voies: vec!["D16".to_owned()],
        });
        let sujet = Sujet {
            abords_de_pont: true,
            ..cas.sujet()
        };
        for taille in [(420.0, 260.0), (480.0, 300.0), (560.0, 330.0)] {
            let scene = composer(&sujet, taille, &largeur_approchee).expect("assez de place");
            let cadre = scene.cadre.boite;
            let boites: Vec<(&str, Boite)> = scene
                .textes
                .iter()
                .filter(|t| t.place.1 > cadre.haut && t.place.1 < cadre.bas)
                .map(|t| {
                    let largeur = largeur_approchee(&t.ligne.texte, t.ligne.police);
                    // Deux lignes d'une même étiquette se touchent : hauteur de boîte réduite
                    let boite = Boite::du_texte(t.place, t.align, largeur, 1);
                    let boite = Boite {
                        haut: boite.haut + 2.0,
                        bas: boite.bas - 2.0,
                        ..boite
                    };
                    (t.ligne.texte.as_str(), boite)
                })
                .collect();
            for (rang, (texte, boite)) in boites.iter().enumerate() {
                for (autre, sa_boite) in &boites[rang + 1..] {
                    assert!(!boite.touche(sa_boite), "{taille:?} : {texte} sur {autre}");
                }
            }
        }
    }

    #[test]
    fn sans_place_rien_n_est_dessine() {
        let cas = Cas::en_remblai();
        for taille in [(100.0, 360.0), (1100.0, 90.0), (0.0, 0.0)] {
            assert_eq!(composer(&cas.sujet(), taille, &largeur_approchee), None);
        }
    }

    #[test]
    fn le_devers_dit_son_sens_et_ne_s_invente_pas() {
        assert_eq!(
            nom_du_devers(Devers::Unique(2.6)).as_deref(),
            Some("dévers 3 % →")
        );
        assert_eq!(
            nom_du_devers(Devers::Toit(2.0)).as_deref(),
            Some("toit 2 %")
        );
        let moities = Devers::ParMoitie {
            gauche: -2.0,
            droite: 0.2,
        };
        assert_eq!(
            nom_du_devers(moities).as_deref(),
            Some("dévers ← 2 % | moins de 1 %")
        );
        assert_eq!(nom_du_devers(Devers::Indetermine), None);
    }

    /// Image exportée : le profil en long y est toujours, et le travers n'a pas de grand vide au-dessus de lui.
    #[test]
    fn l_image_exportee_a_la_hauteur_de_ses_graphiques() {
        for mut cas in [Cas::en_remblai(), Cas::sur_le_tablier()] {
            for zone in [10.0, 25.0] {
                cas.preferences.zone = zone;
                cas.recalculer();
                let sujet = cas.sujet();
                let hauteur = hauteur_a_exporter(&sujet, 760.0, &largeur_approchee, true);
                let scene =
                    composer(&sujet, (760.0, hauteur), &largeur_approchee).expect("scène composée");
                assert!(!scene.formes_du_long.is_empty(), "zone de {zone} m");
                let haut = sujet.etendue.haut.max(sujet.hauteur_camera);
                let vide = scene.cadre.y(sujet.etendue.zero + haut) - scene.cadre.boite.haut;
                assert!(vide <= 130.0, "zone de {zone} m : {vide} points de vide");
            }
        }
    }

    /// Le nom du ruisseau, long, passe au-dessus du carrefour dont il couperait le pointillé, sans laisser de vide.
    #[test]
    fn les_noms_du_long_s_etagent_sans_rangee_vide() {
        let mut cas = Cas::sur_le_tablier();
        let profil = &mut cas.calcule.profil;
        profil.en_long.as_mut().expect("long").reperes = vec![coeur::profil::Repere {
            distance: 15.0,
            voies: vec!["D70".to_owned()],
            voie: None,
            genre: coeur::profil::GenreRepere::Carrefour,
        }];
        profil.eau.franchissements = vec![Franchissement {
            le_long: 2.0,
            nom: Some("Ruisseau de Commarin".to_owned()),
            nature: "Ruisseau".to_owned(),
        }];
        let long = en_long::composer(&cas.sujet(), 760.0, 400.0, &largeur_approchee).expect("long");
        let hauteur = |debut: &str| {
            let texte = long
                .textes
                .iter()
                .find(|t| t.ligne.texte.starts_with(debut));
            texte.expect(debut).place.1
        };
        let (pont, eau) = (hauteur("pont"), hauteur("Ruisseau"));
        let carrefour = hauteur("carrefour");
        assert!(pont < eau && eau < carrefour, "{pont}, {eau}, {carrefour}");
        assert!(carrefour - pont < 30.0, "une rangée chacun");
    }

    /// Sur un pont, la pointe du triangle bleu est au bas du fond franchi, pas sur le tablier ; fond masqué, elle reste
    /// sur la route.
    #[test]
    fn le_triangle_du_cours_d_eau_descend_sous_le_tablier() {
        let mut cas = Cas::sur_le_tablier();
        cas.calcule.profil.eau.franchissements = vec![Franchissement {
            le_long: 2.0,
            nom: None,
            nature: "Ruisseau".to_owned(),
        }];
        let ordonnees = |cas: &Cas| {
            let long =
                en_long::composer(&cas.sujet(), 760.0, 400.0, &largeur_approchee).expect("long");
            let pointe = long.formes.iter().find_map(|forme| match forme {
                Forme::Triangle(points, Encre::Eau) => Some(points[2].1),
                _ => None,
            });
            let tablier = long.formes.iter().find_map(|forme| match forme {
                Forme::Trait {
                    points,
                    encre: Encre::Plateforme,
                    ..
                } => Some(points[0].1),
                _ => None,
            });
            (pointe.expect("triangle"), tablier.expect("tablier"))
        };
        let (pointe, tablier) = ordonnees(&cas);
        assert!(pointe > tablier + 50.0, "{pointe} contre {tablier}");
        cas.preferences.montrer(Element::Fond, false);
        let (pointe, tablier) = ordonnees(&cas);
        assert!((pointe - tablier).abs() < 5.0, "{pointe} contre {tablier}");
    }

    #[test]
    fn l_etiquette_de_pente_evite_le_cours_d_eau_et_la_camera() {
        let mut cas = Cas::en_remblai();
        cas.calcule.profil.eau.franchissements = vec![Franchissement {
            le_long: 2.0,
            nom: None,
            nature: "Ruisseau".to_owned(),
        }];
        let long = en_long::composer(&cas.sujet(), 760.0, 400.0, &largeur_approchee).expect("long");
        let triangle = long.formes.iter().find_map(|forme| match forme {
            Forme::Triangle(points, Encre::Eau) => Some(points[2].0),
            _ => None,
        });
        let pente = long
            .textes
            .iter()
            .find(|t| t.ligne.encre == Encre::Pente && t.align == Align::Milieu)
            .expect("étiquette de pente");
        let demi = largeur_approchee(&pente.ligne.texte, pente.ligne.police) / 2.0;
        let ecart = (pente.place.0 - triangle.expect("triangle")).abs();
        assert!(ecart > demi + 6.0, "{ecart} pour {demi}");
    }

    #[test]
    fn les_voies_du_carrefour_sont_en_clair_et_d_une_seule_encre() {
        let mut cas = Cas::en_remblai();
        let long = cas.calcule.profil.en_long.as_mut().expect("long");
        long.reperes = vec![coeur::profil::Repere {
            distance: 15.0,
            voies: vec!["IMP DE L'ABREUVOIR".to_owned(), "D70".to_owned()],
            voie: None,
            genre: coeur::profil::GenreRepere::Carrefour,
        }];
        // Graphique étroit : le nom se coupe
        let long = en_long::composer(&cas.sujet(), 420.0, 300.0, &largeur_approchee).expect("long");
        let debut = long
            .textes
            .iter()
            .position(|t| t.ligne.texte.starts_with("carrefour"))
            .expect("carrefour nommé");
        let x = long.textes[debut].place.0;
        let nom: Vec<&Texte> = long.textes[debut..]
            .iter()
            .take_while(|t| t.place.0 == x)
            .collect();
        let mots: Vec<&str> = nom.iter().map(|t| t.ligne.texte.as_str()).collect();
        assert!(mots.len() > 1);
        assert_eq!(
            mots.join(" "),
            "carrefour avec l'impasse de l'Abreuvoir, la D70"
        );
        assert!(nom.iter().all(|t| t.ligne.encre == Encre::Texte));
    }

    #[test]
    fn le_profil_en_long_occupe_au_moins_vingt_cinq_pour_cent_de_la_hauteur() {
        let cas = Cas::en_remblai();
        for (largeur, hauteur) in [(760.0_f32, 460.0_f32), (1100.0, 800.0)] {
            let scene = composer(&cas.sujet(), (largeur, hauteur), &largeur_approchee)
                .expect("scène composée");
            let hauteur_long = scene.boite_du_long.bas - scene.boite_du_long.haut;
            assert!(
                hauteur_long >= hauteur * 0.25 - 1.0,
                "pour {hauteur} pt : obtenu {hauteur_long}"
            );
        }
    }

    #[test]
    fn le_profil_en_long_recupere_la_place_libre_en_haut_du_travers() {
        let cas = Cas::en_remblai();
        let base = cas.sujet();
        let mut profil = base.profil.clone();
        // Fort relief en long (~10 m) sur une fenêtre haute : le travers laisse de la place libre en haut.
        let mut long = profil.en_long.clone().expect("profil en long");
        long.points = vec![(-50.0, 0.0), (0.0, 5.0), (50.0, 10.0)];
        long.pente = 10.0;
        long.cassure = None;
        profil.en_long = Some(long);
        let mut sujet = base;
        sujet.profil = &profil;
        let scene = composer(&sujet, (1000.0, 700.0), &largeur_approchee).expect("scène composée");
        let hauteur_long = scene.boite_du_long.bas - scene.boite_du_long.haut;
        assert!(
            hauteur_long > 700.0 * 0.25 + 10.0,
            "devrait dépasser 25 % (175 pt) grâce à la place libre : {hauteur_long}"
        );
        // Même sans profil en long, le travers sur une telle hauteur est déjà borné par la largeur :
        // vérifier que son échelle n'a pas été réduite.
        let sans_long =
            composer_travers(&sujet, (1000.0, 700.0), &largeur_approchee).expect("scène sans long");
        assert!(
            (scene.cadre.echelle - sans_long.cadre.echelle).abs() < 1e-6,
            "l'échelle du travers ne doit pas diminuer : {} vs {}",
            scene.cadre.echelle,
            sans_long.cadre.echelle
        );
    }

    #[test]
    fn les_hauteurs_du_long_ne_se_chevauchent_pas_dans_une_bande_basse() {
        let cas = Cas::en_remblai();
        let place = (60..400)
            .map(|place| place as f32)
            .find(|&place| {
                en_long::composer(&cas.sujet(), 500.0, place, &largeur_approchee).is_some()
            })
            .expect("place minimale");
        let long = en_long::composer(&cas.sujet(), 500.0, place, &largeur_approchee)
            .expect("profil en long composé");
        let hauteurs: Vec<f32> = long
            .textes
            .iter()
            .filter(|t| t.align == Align::Fin && t.place.0 < en_long::MARGE_GAUCHE)
            .map(|t| t.place.1)
            .collect();
        assert!(!hauteurs.is_empty(), "le 0 reste chiffré");
        for paire in hauteurs.windows(2) {
            assert!((paire[0] - paire[1]).abs() >= 12.0, "{hauteurs:?}");
        }
    }

    #[test]
    fn les_etiquettes_du_long_ne_debordent_pas_du_graphique() {
        let cas = Cas::en_remblai();
        let base = cas.sujet();
        let mut profil = base.profil.clone();
        let mut long = profil.en_long.clone().expect("profil en long");
        long.points = vec![(-50.0, 0.0), (0.0, 4.0), (50.0, 8.0)];
        long.pente = 8.0;
        long.ouvrages = vec![coeur::profil::Ouvrage {
            de: -20.0,
            a: 20.0,
            genre: coeur::profil::GenreOuvrage::Pont,
            nom: Some("Viaduc de la rivière très long nom".to_owned()),
            relief: vec![(-20.0, 0.0), (0.0, -2.0), (20.0, 0.0)],
            fond: Some(coeur::profil::Fond::Eau),
            tablier: None,
        }];
        long.reperes = vec![coeur::profil::Repere {
            distance: 48.0,
            genre: coeur::profil::GenreRepere::Carrefour,
            voie: None,
            voies: vec!["Chemin rural très long du Moulin".to_owned()],
        }];
        profil.en_long = Some(long);
        let mut sujet = base;
        sujet.profil = &profil;
        let largeur = 760.0;
        let long = en_long::composer(&sujet, largeur, 260.0, &largeur_approchee)
            .expect("profil en long composé");
        let bord_gauche = en_long::MARGE_GAUCHE;
        let bord_droite = largeur - en_long::MARGE_DROITE;

        // Titre plus gros que Police::FORTE (13 pt)
        let titre = long
            .textes
            .iter()
            .find(|t| t.ligne.texte.starts_with("Profil en long"))
            .expect("titre présent");
        assert!(
            titre.ligne.police.taille > Police::FORTE.taille,
            "titre trop petit : {}",
            titre.ligne.police.taille
        );

        // Aucun texte de repère, de pente ou de titre ne déborde des bords du graphique
        for t in &long.textes {
            let l = largeur_approchee(&t.ligne.texte, t.ligne.police);
            let (de, a) = match t.align {
                Align::Debut => (t.place.0, t.place.0 + l),
                Align::Milieu => (t.place.0 - l / 2.0, t.place.0 + l / 2.0),
                Align::Fin => (t.place.0 - l, t.place.0),
            };
            // Les graduations verticales à gauche de MARGE_GAUCHE et les graduations horizontales d'axe
            // (« −50 m » / « +50 m » centrées sur les bords du cadre) restent dans la largeur totale.
            if (t.align == Align::Fin && (t.place.0 - (bord_gauche - 6.0)).abs() < 0.1)
                || (t.align == Align::Milieu
                    && t.ligne.police == Police::LEGERE
                    && t.ligne.texte.ends_with(" m"))
            {
                assert!(
                    de >= 0.0 && a <= largeur,
                    "graduation hors largeur : '{}' [{de}..{a}]",
                    t.ligne.texte
                );
                continue;
            }
            assert!(
                de >= bord_gauche - 2.0 && a <= bord_droite + 2.0,
                "texte hors cadre : '{}' [{de}..{a}] vs [{bord_gauche}..{bord_droite}]",
                t.ligne.texte
            );
            assert!(
                t.place.1 >= 0.0 && t.place.1 <= long.hauteur,
                "texte hors hauteur : '{}' y={}",
                t.ligne.texte,
                t.place.1
            );
        }
    }

    #[test]
    fn vegetation_lissee_supporte_vide_et_nan() {
        assert!(vegetation_lissee(&[]).is_empty());
        let brute = [(0.0, f64::NAN), (1.0, 2.0), (0.5, 3.0)];
        assert_eq!(vegetation_lissee(&brute).len(), 3);
    }
}
