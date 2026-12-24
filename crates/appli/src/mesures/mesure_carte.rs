// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesures tracées sur la carte (conception : `docs/VUE-DU-DESSUS.md` § 3bis) : outil actif, tracé en cours, résultat de
//! chaque mesure et ses textes. Ni dessin ni interface ici. Les calculs viennent de `coeur::dessus` (`surface`,
//! `incertitude`) ; la liste des mesures terminées est tenue par `Mesures` (`mesure_hauteur`), qui les annule et les
//! efface avec les hauteurs.

use coeur::dessus::incertitude::{acceleration_laterale, instant_iso};
use coeur::dessus::surface::{MESURE_MIN, aire, longueur, perimetre};
use coeur::repere::vers_local;
use geo::geodesie::LonLat;
use interface::theme::nombre;
use serde::{Deserialize, Serialize};
use services::panoramax::Photo;

use crate::dessus::vue_dessus::VueAffichee;
use crate::mesures::valeur_mesuree::ValeurMesuree;

/// Infobulle de l'incertitude (deux écarts-types, `docs/VUE-DU-DESSUS.md` § 3ter).
pub const INFOBULLE_INCERTITUDE: &str = "Deux écarts-types : environ 95 % des cas";

/// Outil de mesure de la carte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outil {
    Longueur,
    Surface,
}

/// Résultat d'une mesure de la carte.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Resultat {
    /// Longueur (m) et son incertitude à deux écarts-types (m) ; `None` sur le fond de carte seul (vue éteinte, ou bout
    /// hors de la vue).
    Longueur {
        metres: f64,
        incertitude: Option<f64>,
    },
    /// Aire (m²) et périmètre (m), sans incertitude.
    Surface { aire: f64, perimetre: f64 },
}

impl Resultat {
    /// Valeur de la liste des mesures.
    pub fn valeur(&self) -> ValeurMesuree {
        match *self {
            Resultat::Longueur {
                metres,
                incertitude: None,
            } => ValeurMesuree::sans_incertitude(metres, "sur le fond de carte"),
            Resultat::Longueur {
                metres,
                incertitude: Some(incertitude),
            } => ValeurMesuree::en_metres(metres, incertitude),
            Resultat::Surface { aire, perimetre } => ValeurMesuree {
                valeur: format!("{} m²", nombre(aire, 1)),
                precision: format!("· périmètre {} m", nombre(perimetre, 1)),
            },
        }
    }

    /// Étiquette posée sur la carte : « 4,32 m » ou « 12,5 m² ». Comme sur le site, l'incertitude reste dans la liste.
    pub fn etiquette(&self) -> String {
        match *self {
            Resultat::Longueur { metres, .. } => format!("{} m", nombre(metres, 2)),
            Resultat::Surface { aire, .. } => format!("{} m²", nombre(aire, 1)),
        }
    }

    /// Premier mot du nom de la mesure dans la liste.
    pub fn genre(&self) -> &'static str {
        match self {
            Resultat::Longueur { .. } => "Longueur",
            Resultat::Surface { .. } => "Surface",
        }
    }
}

/// Une mesure terminée : ses points, son résultat (figé au dernier clic) et la photo de la vue qui a servi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MesureCarte {
    /// « Longueur 2 » : donné par `Mesures` à l'ajout.
    pub nom: String,
    pub points: Vec<LonLat>,
    pub resultat: Resultat,
    /// Photo (UUID entier) dont la vue du dessus a donné l'incertitude ; `None` sans incertitude.
    pub photo: Option<String>,
}

impl MesureCarte {
    /// Longueur entre `a` et `b`. L'incertitude vient de la vue affichée sur la carte au moment du clic, avec
    /// l'accélération latérale du véhicule (0 si inconnue) ; elle manque si la vue est éteinte ou si un bout est hors de
    /// la vue. `None` si la longueur est sous [`MESURE_MIN`].
    fn longueur(
        a: LonLat,
        b: LonLat,
        vue: Option<&VueAffichee>,
        acceleration: f64,
    ) -> Option<Self> {
        let metres = longueur(a, b);
        if metres < MESURE_MIN {
            return None;
        }
        let incertitude = vue.and_then(|vue| {
            let depuis_la_camera = |p| vers_local(p, vue.pose.position);
            let erreur =
                vue.erreur_affichee(depuis_la_camera(a), depuis_la_camera(b), acceleration)?;
            Some((vue.photo.clone(), erreur))
        });
        Some(Self {
            nom: String::new(),
            points: vec![a, b],
            resultat: Resultat::Longueur {
                metres,
                incertitude: incertitude.as_ref().map(|(_, erreur)| *erreur),
            },
            photo: incertitude.map(|(photo, _)| photo),
        })
    }

    /// Aire et périmètre du contour. `None` si l'aire est sous [`MESURE_MIN`].
    fn surface(contour: &[LonLat]) -> Option<Self> {
        let aire = aire(contour);
        if aire < MESURE_MIN {
            return None;
        }
        Some(Self {
            nom: String::new(),
            points: contour.to_vec(),
            resultat: Resultat::Surface {
                aire,
                perimetre: perimetre(contour),
            },
            photo: None,
        })
    }
}

/// Accélération latérale (m/s²) au passage de `photo`, d'après sa fiche et celles de ses voisines si elles sont déjà
/// en mémoire (aucune requête) ; 0 si l'une manque ou n'a pas de date lisible.
pub fn acceleration(photo: &Photo, precedente: Option<&Photo>, suivante: Option<&Photo>) -> f64 {
    let (Some(precedente), Some(suivante)) = (precedente, suivante) else {
        return 0.0;
    };
    let point = |fiche: &Photo| {
        let instant = instant_iso(fiche.date.as_deref()?)?;
        Some((vers_local(fiche.position, photo.position), instant))
    };
    match (point(precedente), point(photo), point(suivante)) {
        (Some(a), Some(b), Some(c)) => acceleration_laterale([a, b, c]),
        _ => 0.0,
    }
}

/// Un clic de la carte avec l'outil actif.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clic {
    pub position: LonLat,
    /// Second clic d'un double clic.
    pub double: bool,
    /// Surface : le clic tombe sur le premier sommet du tracé.
    pub sur_premier_sommet: bool,
}

/// Ce qu'un clic a donné.
#[derive(Clone, Debug, PartialEq)]
pub enum Issue {
    /// Le tracé continue, ou rien n'était à faire.
    EnCours,
    /// Mesure terminée, à ajouter à la liste.
    Terminee(MesureCarte),
    /// Le tracé est fini mais trop petit : refusé.
    TropPetite,
}

/// Outil actif et tracé en cours.
#[derive(Default)]
pub struct OutilsCarte {
    outil: Option<Outil>,
    trace: Vec<LonLat>,
}

/// Sommets nécessaires pour fermer une surface.
const SOMMETS_MIN_SURFACE: usize = 3;

impl OutilsCarte {
    pub fn outil(&self) -> Option<Outil> {
        self.outil
    }

    /// Points posés du tracé en cours.
    pub fn trace(&self) -> &[LonLat] {
        &self.trace
    }

    /// Un clic sur le bouton de l'outil : l'allume, ou l'éteint s'il est déjà actif. Le tracé en cours est abandonné.
    pub fn basculer(&mut self, outil: Outil) {
        self.trace.clear();
        self.outil = if self.outil == Some(outil) {
            None
        } else {
            Some(outil)
        };
    }

    /// Échap ou clic droit : abandonne le tracé en cours, sinon éteint l'outil. Faux si l'outil était déjà éteint.
    pub fn abandonner(&mut self) -> bool {
        if self.outil.is_none() {
            return false;
        }
        if self.trace.is_empty() {
            self.outil = None;
        } else {
            self.trace.clear();
        }
        true
    }

    /// Traite un clic : pose un point, ou termine la mesure. `vue` et `acceleration` servent à l'incertitude d'une
    /// longueur, figée à ce clic.
    pub fn poser(&mut self, clic: Clic, vue: Option<&VueAffichee>, acceleration: f64) -> Issue {
        match self.outil {
            None => Issue::EnCours,
            Some(Outil::Longueur) => self.poser_longueur(clic.position, vue, acceleration),
            Some(Outil::Surface) => self.poser_surface(clic),
        }
    }

    fn poser_longueur(
        &mut self,
        position: LonLat,
        vue: Option<&VueAffichee>,
        acceleration: f64,
    ) -> Issue {
        let [premier] = self.trace[..] else {
            self.trace = vec![position];
            return Issue::EnCours;
        };
        self.trace.clear();
        match MesureCarte::longueur(premier, position, vue, acceleration) {
            Some(mesure) => Issue::Terminee(mesure),
            None => Issue::TropPetite,
        }
    }

    /// Un sommet de plus, sauf pour le second clic d'un double clic et pour un clic sur le premier sommet : ceux-ci
    /// ferment le contour, à partir de trois sommets, et sinon ne font rien.
    fn poser_surface(&mut self, clic: Clic) -> Issue {
        if !(clic.double || clic.sur_premier_sommet) {
            self.trace.push(clic.position);
            return Issue::EnCours;
        }
        if self.trace.len() < SOMMETS_MIN_SURFACE {
            return Issue::EnCours;
        }
        let contour = std::mem::take(&mut self.trace);
        match MesureCarte::surface(&contour) {
            Some(mesure) => Issue::Terminee(mesure),
            None => Issue::TropPetite,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coeur::dessus::cadre::cadre;
    use coeur::dessus::contour::Contour;
    use coeur::dessus::pose::{Connu, PoseDessus, poser};
    use coeur::dessus::terrain::PlanRoute;
    use coeur::repere::{PointLocal, vers_geographique};

    use crate::photo::essais::fiche_a_360;

    const CAMERA: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    /// Point à (`est`, `nord`) mètres de la caméra.
    fn a(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, CAMERA)
    }

    fn clic(position: LonLat) -> Clic {
        Clic {
            position,
            double: false,
            sur_premier_sommet: false,
        }
    }

    /// Vue du dessus vers le nord, sur LiDAR HD, de la photo « p ».
    fn vue() -> VueAffichee {
        let route = PlanRoute {
            pente: 0.0,
            devers: 0.0,
            niveau: 300.0,
        };
        let pose: PoseDessus = poser(&Connu {
            position: CAMERA,
            cap: 0.0,
            verticales: None,
            verticales_elargies: None,
            profil: None,
            hauteurs_sequence: &[],
            hauteur_photo: None,
            route: Some(&route),
            case_sol_plat: false,
            sur_un_pont: false,
        });
        VueAffichee {
            photo: "p".to_owned(),
            pose,
            cadre: cadre(CAMERA, 0.0, false, false),
            contour: Contour::Ellipse,
            voisines: Vec::new(),
            maillage: None,
            positions_verifiees: false,
            ecart_restant: None,
        }
    }

    fn terminee(issue: Issue) -> MesureCarte {
        match issue {
            Issue::Terminee(mesure) => mesure,
            autre => panic!("mesure attendue, obtenu {autre:?}"),
        }
    }

    #[test]
    fn la_longueur_se_mesure_en_deux_clics_et_l_outil_reste_actif() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Longueur);
        assert_eq!(outils.poser(clic(a(0.0, 3.0)), None, 0.0), Issue::EnCours);
        assert_eq!(outils.trace().len(), 1);
        let mesure = terminee(outils.poser(clic(a(0.0, 7.0)), None, 0.0));
        let Resultat::Longueur { metres, .. } = mesure.resultat else {
            panic!("longueur attendue");
        };
        assert!((metres - 4.0).abs() < 0.01, "{metres}");
        assert!(outils.trace().is_empty());
        assert_eq!(outils.outil(), Some(Outil::Longueur));
        // La suivante recommence
        assert_eq!(outils.poser(clic(a(1.0, 1.0)), None, 0.0), Issue::EnCours);
    }

    #[test]
    fn une_mesure_trop_petite_est_refusee() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Longueur);
        outils.poser(clic(a(0.0, 3.0)), None, 0.0);
        assert_eq!(
            outils.poser(clic(a(0.0, 3.01)), None, 0.0),
            Issue::TropPetite
        );
        assert!(outils.trace().is_empty());
        // Une surface plate (trois points alignés) vaut zéro : refusée aussi
        outils.basculer(Outil::Surface);
        for nord in [0.0, 5.0, 10.0] {
            outils.poser(clic(a(0.0, nord)), None, 0.0);
        }
        let ferme = Clic {
            double: true,
            ..clic(a(0.0, 10.0))
        };
        assert_eq!(outils.poser(ferme, None, 0.0), Issue::TropPetite);
    }

    #[test]
    fn la_surface_se_ferme_par_le_premier_sommet() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Surface);
        for (est, nord) in [(0.0, 0.0), (4.0, 0.0), (4.0, 3.0)] {
            assert_eq!(outils.poser(clic(a(est, nord)), None, 0.0), Issue::EnCours);
        }
        let ferme = Clic {
            sur_premier_sommet: true,
            ..clic(a(0.0, 0.0))
        };
        let mesure = terminee(outils.poser(ferme, None, 0.0));
        assert_eq!(mesure.points.len(), 3, "le premier sommet n'est pas répété");
        let Resultat::Surface { aire, perimetre } = mesure.resultat else {
            panic!("surface attendue");
        };
        assert!((aire - 6.0).abs() < 0.01 && (perimetre - 12.0).abs() < 0.01);
        assert!(outils.trace().is_empty());
    }

    #[test]
    fn la_surface_se_ferme_par_un_double_clic_sans_sommet_en_double() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Surface);
        // Un double clic = un clic simple, puis un clic « double » au même endroit
        for (est, nord) in [(0.0, 0.0), (4.0, 0.0), (4.0, 3.0)] {
            outils.poser(clic(a(est, nord)), None, 0.0);
        }
        let double = Clic {
            double: true,
            ..clic(a(4.0, 3.0))
        };
        let mesure = terminee(outils.poser(double, None, 0.0));
        assert_eq!(mesure.points.len(), 3);
    }

    #[test]
    fn avant_trois_sommets_la_fermeture_ne_fait_rien() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Surface);
        outils.poser(clic(a(0.0, 0.0)), None, 0.0);
        outils.poser(clic(a(4.0, 0.0)), None, 0.0);
        let double = Clic {
            double: true,
            ..clic(a(4.0, 0.0))
        };
        assert_eq!(outils.poser(double, None, 0.0), Issue::EnCours);
        let premier = Clic {
            sur_premier_sommet: true,
            ..clic(a(0.0, 0.0))
        };
        assert_eq!(outils.poser(premier, None, 0.0), Issue::EnCours);
        assert_eq!(outils.trace().len(), 2, "aucun sommet de plus");
    }

    #[test]
    fn abandonner_vide_le_trace_puis_eteint_l_outil() {
        let mut outils = OutilsCarte::default();
        assert!(!outils.abandonner(), "outil éteint : rien à abandonner");
        outils.basculer(Outil::Surface);
        outils.poser(clic(a(0.0, 0.0)), None, 0.0);
        assert!(outils.abandonner());
        assert!(outils.trace().is_empty());
        assert_eq!(outils.outil(), Some(Outil::Surface));
        assert!(outils.abandonner());
        assert_eq!(outils.outil(), None);
        assert!(!outils.abandonner());
    }

    #[test]
    fn un_nouveau_clic_sur_le_bouton_actif_l_eteint() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Longueur);
        outils.poser(clic(a(0.0, 0.0)), None, 0.0);
        outils.basculer(Outil::Surface);
        assert_eq!(outils.outil(), Some(Outil::Surface));
        assert!(
            outils.trace().is_empty(),
            "changer d'outil abandonne le tracé"
        );
        outils.basculer(Outil::Surface);
        assert_eq!(outils.outil(), None);
        // Éteint, un clic ne pose rien
        assert_eq!(outils.poser(clic(a(0.0, 0.0)), None, 0.0), Issue::EnCours);
        assert!(outils.trace().is_empty());
    }

    #[test]
    fn la_vue_donne_l_incertitude_et_sa_photo() {
        let (a, b) = (a(-1.0, 6.0), a(1.0, 6.0));
        let mesure = MesureCarte::longueur(a, b, Some(&vue()), 0.0).expect("mesure");
        let Resultat::Longueur {
            metres,
            incertitude: Some(incertitude),
        } = mesure.resultat
        else {
            panic!("incertitude attendue : {:?}", mesure.resultat);
        };
        assert!((metres - 2.0).abs() < 0.01);
        assert!(incertitude > 0.0 && incertitude < 1.0, "{incertitude}");
        assert_eq!(mesure.photo.as_deref(), Some("p"));
    }

    #[test]
    fn sans_vue_ou_hors_de_la_vue_il_n_y_a_pas_d_incertitude() {
        let sans_vue = MesureCarte::longueur(a(-1.0, 6.0), a(1.0, 6.0), None, 0.0).expect("mesure");
        // Un bout à 40 m de la caméra, hors des 15 m de la vue
        let hors =
            MesureCarte::longueur(a(0.0, 6.0), a(0.0, 40.0), Some(&vue()), 0.0).expect("mesure");
        for mesure in [sans_vue, hors] {
            assert!(matches!(
                mesure.resultat,
                Resultat::Longueur {
                    incertitude: None,
                    ..
                }
            ));
            assert_eq!(mesure.photo, None);
            assert!(
                mesure
                    .resultat
                    .valeur()
                    .texte()
                    .ends_with("(sur le fond de carte)")
            );
        }
    }

    #[test]
    fn l_incertitude_est_figee_au_dernier_clic() {
        let mut outils = OutilsCarte::default();
        outils.basculer(Outil::Longueur);
        let premiere = vue();
        outils.poser(clic(a(-1.0, 6.0)), Some(&premiere), 0.0);
        let mesure = terminee(outils.poser(clic(a(1.0, 6.0)), Some(&premiere), 0.0));
        // La pose change ensuite (réglette, autre photo) : la mesure déjà faite ne bouge pas.
        let mut autre = vue();
        autre.pose.hauteur = 3.5;
        autre.photo = "q".to_owned();
        let seconde =
            MesureCarte::longueur(a(-1.0, 6.0), a(1.0, 6.0), Some(&autre), 0.0).expect("mesure");
        assert_ne!(mesure.resultat, seconde.resultat);
        assert_eq!(mesure.photo.as_deref(), Some("p"));
        assert_eq!(
            MesureCarte::longueur(a(-1.0, 6.0), a(1.0, 6.0), Some(&premiere), 0.0)
                .expect("mesure")
                .resultat,
            mesure.resultat
        );
    }

    #[test]
    fn l_acceleration_agrandit_l_incertitude() {
        let (p, q) = (a(-1.0, 6.0), a(1.0, 6.0));
        let incertitude =
            |acceleration| match MesureCarte::longueur(p, q, Some(&vue()), acceleration)
                .expect("mesure")
                .resultat
            {
                Resultat::Longueur {
                    incertitude: Some(e),
                    ..
                } => e,
                autre => panic!("{autre:?}"),
            };
        assert!(incertitude(8.0) > incertitude(0.0));
    }

    #[test]
    fn les_textes_ont_la_virgule_decimale() {
        let avec = Resultat::Longueur {
            metres: 4.321,
            incertitude: Some(0.123),
        };
        assert_eq!(avec.etiquette(), "4,32 m");
        assert_eq!(avec.valeur().texte(), "4,32 m ± 0,12 m");
        let sans = Resultat::Longueur {
            metres: 4.321,
            incertitude: None,
        };
        assert_eq!(sans.etiquette(), "4,32 m");
        assert_eq!(sans.valeur().texte(), "4,32 m (sur le fond de carte)");
        let surface = Resultat::Surface {
            aire: 12.46,
            perimetre: 15.23,
        };
        assert_eq!(surface.etiquette(), "12,5 m²");
        assert_eq!(surface.valeur().texte(), "12,5 m² · périmètre 15,2 m");
    }

    /// Fiche à `nord` mètres au nord de la caméra, prise à `seconde` secondes d'une heure fixe.
    fn fiche(id: &str, nord: f64, seconde: u32) -> Photo {
        Photo {
            id: id.to_owned(),
            position: a(0.0, nord),
            date: Some(format!("2025-06-01T10:00:{seconde:02}+02:00")),
            ..fiche_a_360(Some(0.0))
        }
    }

    #[test]
    fn l_acceleration_vient_des_fiches_deja_en_memoire() {
        // Trois points sur un arc de cercle de 30 m de rayon, à 10 m/s : 100 / 30 = 3,3 m/s²
        let sur_le_cercle = |angle: f64| a(30.0 * (1.0 - angle.cos()), 30.0 * angle.sin());
        let angle = 10.0_f64 / 30.0;
        let avec = |id: &str, point: LonLat, seconde: u32| Photo {
            position: point,
            ..fiche(id, 0.0, seconde)
        };
        let precedente = avec("a", sur_le_cercle(0.0), 0);
        let photo = avec("b", sur_le_cercle(angle), 1);
        let suivante = avec("c", sur_le_cercle(2.0 * angle), 2);
        let acceleration = acceleration(&photo, Some(&precedente), Some(&suivante));
        assert!((acceleration - 100.0 / 30.0).abs() < 0.1, "{acceleration}");
        // Une voisine absente de la mémoire ou sans date : 0
        assert_eq!(super::acceleration(&photo, None, Some(&suivante)), 0.0);
        let sans_date = Photo {
            date: None,
            ..suivante
        };
        assert_eq!(
            super::acceleration(&photo, Some(&precedente), Some(&sans_date)),
            0.0
        );
    }
}
