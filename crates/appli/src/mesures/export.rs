// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export des mesures de la liste, en CSV pour un tableur français ou en GeoJSON pour un SIG.
//!
//! Les mesures deviennent une couche (`coeur::sig`), écrite comme celles de l'onglet « SIG » : un point au pied d'une
//! hauteur, une ligne pour une largeur ou une longueur, un polygone pour une surface. Une mesure sans valeur (visée ou
//! sommet manquant, résultat refusé) n'est pas exportée, et le message de fin le dit.

use std::path::{Path, PathBuf};

use coeur::sig::csv::ecrire_csv;
use coeur::sig::geojson::ecrire_geojson;
use coeur::sig::{CoucheSig, Crs, Geometrie, ObjetSig, PointGeo, Valeur};
use coeur::triangulation::Triangulation;
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::FileDialog;
use services::panoramax::{Photo, lien_photo};

use crate::enregistrer_sous::{dossier_propose, enregistrer_sous, nom_du_fichier};
use crate::horloge;
use crate::mesures::mesure_carte::{MesureCarte, Resultat};
use crate::mesures::mesure_hauteur::{Mesure, Mesures, est_inclinee};
use crate::mesures::mesure_largeur::Largeur;
use crate::mesures::panneau_hauteur::{alertes, information_inclinaison};
use crate::mesures::panneau_largeur::ALERTE_NON_CALEE;

/// Colonnes du fichier, dans l'ordre. L'incertitude vaut deux écarts-types, dans l'unité de la valeur ; le périmètre est
/// en mètres.
const COLONNES: [&str; 10] = [
    "nom",
    "type",
    "valeur",
    "unite",
    "incertitude",
    "perimetre",
    "remarque",
    "prise_de_vue",
    "photos",
    "lien",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    GeoJson,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::GeoJson => "geojson",
        }
    }

    fn nom(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::GeoJson => "GeoJSON",
        }
    }

    fn encoder(self, couche: &CoucheSig) -> Result<Vec<u8>, String> {
        match self {
            Self::Csv => Ok(ecrire_csv(couche).into_bytes()),
            Self::GeoJson => ecrire_geojson(couche).map(String::into_bytes),
        }
    }
}

/// Une ligne du fichier.
struct Ligne {
    nom: String,
    genre: &'static str,
    valeur: f64,
    unite: &'static str,
    incertitude: Option<f64>,
    perimetre: Option<f64>,
    remarques: Vec<String>,
    /// Jours de prise de vue (`AAAA-MM-JJ`) des photos.
    jours: Vec<String>,
    photos: Vec<String>,
    /// Photo à ouvrir pour revoir la mesure.
    a_ouvrir: Option<String>,
    geometrie: Geometrie,
}

impl Ligne {
    fn en_objet(self, id: usize) -> ObjetSig {
        let valeurs = [
            Valeur::Texte(self.nom),
            Valeur::Texte(self.genre.to_owned()),
            au_centieme(self.valeur),
            Valeur::Texte(self.unite.to_owned()),
            self.incertitude.map_or(Valeur::Nulle, au_centieme),
            self.perimetre.map_or(Valeur::Nulle, au_centieme),
            texte(self.remarques.join(" ")),
            texte(self.jours.join(" ")),
            texte(self.photos.join(" ")),
            texte(
                self.a_ouvrir
                    .map(|photo| lien_photo(&photo))
                    .unwrap_or_default(),
            ),
        ];
        ObjetSig {
            id,
            id_origine: None,
            geometrie: self.geometrie,
            attributs: COLONNES
                .map(str::to_owned)
                .into_iter()
                .zip(valeurs)
                .collect(),
            recalages: Default::default(),
        }
    }
}

/// Au centième, comme à l'écran.
fn au_centieme(nombre: f64) -> Valeur {
    Valeur::Nombre((nombre * 100.0).round() / 100.0)
}

fn texte(texte: String) -> Valeur {
    if texte.is_empty() {
        Valeur::Nulle
    } else {
        Valeur::Texte(texte)
    }
}

fn point(position: LonLat) -> PointGeo {
    PointGeo {
        lon: position.lon,
        lat: position.lat,
        z: None,
    }
}

/// Jours de prise de vue des photos, sans répétition, dans l'ordre ; une photo sans date n'en donne pas.
fn jours<'a>(photos: impl Iterator<Item = &'a Photo>) -> Vec<String> {
    let mut jours: Vec<String> = photos
        .filter_map(|photo| Some(photo.date.as_deref()?.get(..10)?.to_owned()))
        .collect();
    jours.sort();
    jours.dedup();
    jours
}

/// Une ligne par sommet de la hauteur, puis une par écart entre deux sommets voisins.
fn lignes_de_la_hauteur(mesure: &Mesure) -> Vec<Ligne> {
    let Ok(pied) = &mesure.calcul.triangulation else {
        return Vec::new();
    };
    let plusieurs = mesure.calcul.sommets.len() >= 2;
    let nom = |detail: String| {
        if plusieurs {
            format!("{} – {detail}", mesure.saisie.nom)
        } else {
            mesure.saisie.nom.clone()
        }
    };
    let sommets = mesure.calcul.sommets.iter().enumerate().map(|(i, sommet)| {
        let nom = nom(format!("Sommet {}", i + 1));
        (nom, "Hauteur", Some(&sommet.hauteur))
    });
    let ecarts = mesure.calcul.ecarts.iter().enumerate().map(|(i, ecart)| {
        let nom = nom(format!("Écart {}–{}", i + 1, i + 2));
        (nom, "Écart de hauteur", ecart.as_ref())
    });
    sommets
        .chain(ecarts)
        .filter_map(|(nom, genre, hauteur)| {
            let hauteur = hauteur?.as_ref().ok()?;
            Some(Ligne {
                nom,
                genre,
                valeur: hauteur.valeur,
                unite: "m",
                incertitude: hauteur.incertitude_affichee(),
                perimetre: None,
                remarques: remarques_de_la_hauteur(mesure, hauteur.incertitude),
                jours: jours(mesure.saisie.visees.iter().map(|visee| &visee.fiche)),
                photos: mesure
                    .saisie
                    .photos()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                a_ouvrir: mesure.photo_a_ouvrir().map(str::to_owned),
                geometrie: position_du_pied(pied),
            })
        })
        .collect()
}

fn position_du_pied(pied: &Triangulation) -> Geometrie {
    Geometrie::Point(point(pied.position))
}

/// Les alertes de la liste, et ce que le panneau dit d'une droite inclinée.
fn remarques_de_la_hauteur(mesure: &Mesure, incertitude: Option<f64>) -> Vec<String> {
    let axe = mesure.axe_qui_compte("");
    let sans_incertitude = incertitude
        .is_none()
        .then(|| "Incertitude non calculable.".to_owned());
    let inclinee = est_inclinee(axe).then(|| information_inclinaison(axe));
    sans_incertitude
        .into_iter()
        .chain(inclinee)
        .chain(alertes(mesure))
        .collect()
}

fn ligne_de_la_largeur(largeur: &Largeur) -> Ligne {
    let non_calee = (!largeur.calee).then(|| format!("{ALERTE_NON_CALEE}."));
    Ligne {
        nom: largeur.nom.clone(),
        genre: "Largeur",
        valeur: largeur.valeur(),
        unite: "m",
        incertitude: Some(largeur.incertitude),
        perimetre: None,
        remarques: non_calee.into_iter().collect(),
        jours: jours(std::iter::once(&largeur.fiche)),
        photos: vec![largeur.fiche.id.clone()],
        a_ouvrir: Some(largeur.fiche.id.clone()),
        geometrie: Geometrie::Ligne(largeur.bords_sur_la_carte().map(point).to_vec()),
    }
}

/// Mesure de la carte. Sa photo est celle de la vue du dessus qui a donné l'incertitude.
fn ligne_de_la_carte(mesure: &MesureCarte) -> Ligne {
    let mut points: Vec<PointGeo> = mesure.points.iter().copied().map(point).collect();
    let (valeur, unite, incertitude, perimetre, remarque, geometrie) = match mesure.resultat {
        Resultat::Longueur {
            metres,
            incertitude,
        } => {
            let remarque = incertitude
                .is_none()
                .then(|| "Mesurée sur le fond de carte.".to_owned());
            let ligne = Geometrie::Ligne(points);
            (metres, "m", incertitude, None, remarque, ligne)
        }
        Resultat::Surface { aire, perimetre } => {
            // Un anneau se referme sur son premier point.
            points.extend(points.first().copied());
            let polygone = Geometrie::Polygone(vec![points]);
            (aire, "m²", None, Some(perimetre), None, polygone)
        }
    };
    Ligne {
        nom: mesure.nom.clone(),
        genre: mesure.resultat.genre(),
        valeur,
        unite,
        incertitude,
        perimetre,
        remarques: remarque.into_iter().collect(),
        jours: Vec::new(),
        photos: mesure.photo.iter().cloned().collect(),
        a_ouvrir: mesure.photo.clone(),
        geometrie,
    }
}

/// Ce qui est exporté : la couche, et le nombre de mesures avec et sans valeur.
struct Contenu {
    couche: CoucheSig,
    exportees: usize,
    sans_valeur: usize,
}

fn contenu(mesures: &Mesures) -> Contenu {
    let hauteurs: Vec<Vec<Ligne>> = mesures
        .liste()
        .iter()
        .filter(|mesure| !mesure.est_vide())
        .map(lignes_de_la_hauteur)
        .collect();
    let sans_valeur = hauteurs.iter().filter(|lignes| lignes.is_empty()).count();
    let exportees =
        hauteurs.len() - sans_valeur + mesures.largeurs().len() + mesures.cartes().len();
    let lignes = hauteurs
        .into_iter()
        .flatten()
        .chain(mesures.largeurs().iter().map(ligne_de_la_largeur))
        .chain(mesures.cartes().iter().map(ligne_de_la_carte));
    let couche = CoucheSig {
        objets: lignes.enumerate().map(|(id, l)| l.en_objet(id)).collect(),
        colonnes: COLONNES.map(str::to_owned).to_vec(),
        crs_origine: Crs::Wgs84,
        entites_gardees: Vec::new(),
        nb_ignores: 0,
    };
    Contenu {
        couche,
        exportees,
        sans_valeur,
    }
}

/// Vrai si au moins une mesure a une valeur à exporter.
fn a_une_valeur(mesures: &Mesures) -> bool {
    !mesures.largeurs().is_empty()
        || !mesures.cartes().is_empty()
        || mesures
            .liste()
            .iter()
            .any(|mesure| !mesure.calcul.hauteurs_acceptees().is_empty())
}

fn message_de_fin(nom: &str, exportees: usize, sans_valeur: usize) -> String {
    let debut = match exportees {
        1 => format!("1 mesure enregistrée : {nom}"),
        n => format!("{n} mesures enregistrées : {nom}"),
    };
    match sans_valeur {
        0 => debut,
        1 => format!("{debut} (1 mesure sans valeur laissée de côté)"),
        n => format!("{debut} ({n} mesures sans valeur laissées de côté)"),
    }
}

/// Nom proposé : `mesures-AAAA-MM-JJ.csv`.
fn nom_propose(format: Format) -> String {
    let [annee, mois, jour, ..] = horloge::maintenant();
    format!(
        "mesures-{annee:04}-{mois:02}-{jour:02}.{}",
        format.extension()
    )
}

/// Fin d'export : message et dossier écrit (`None` si l'utilisateur a annulé), ou erreur.
type FinExport = Result<Option<(String, PathBuf)>, String>;

/// État de l'export : fichier en cours, dernier message et son dossier.
#[derive(Default)]
pub struct ExportMesures {
    tache: Option<Tache<FinExport>>,
    message: Option<String>,
    dossier: Option<PathBuf>,
}

impl ExportMesures {
    /// Pourquoi le bouton d'export est grisé ; `None` s'il peut servir.
    pub fn raison_de_l_interdiction(&self, mesures: &Mesures) -> Option<&'static str> {
        if self.tache.is_some() {
            return Some("Un export est déjà en cours");
        }
        (!a_une_valeur(mesures)).then_some("Aucune mesure à exporter")
    }

    /// Message du dernier export (réussite ou erreur), tant qu'un autre n'a pas commencé.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Dossier du dernier export réussi, tant qu'un autre n'a pas commencé.
    pub fn dossier(&self) -> Option<&Path> {
        self.dossier.as_deref()
    }

    /// Fige les mesures, puis demande où les enregistrer et les écrit, sur un fil de fond.
    pub fn lancer(
        &mut self,
        contexte: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
        mesures: &Mesures,
        format: Format,
    ) {
        if self.raison_de_l_interdiction(mesures).is_some() {
            return;
        }
        let Contenu {
            couche,
            exportees,
            sans_valeur,
        } = contenu(mesures);
        let extension = format.extension();
        let mut dialogue = FileDialog::new()
            .set_title(format!("Exporter les mesures en {}", format.nom()))
            .set_file_name(nom_propose(format))
            .add_filter(format.nom(), &[extension])
            .set_parent(fenetre);
        if let Some(dossier) = dossier_propose() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
        self.dossier = None;
        self.tache = Some(Tache::lancer(contexte, move || {
            let chemin = enregistrer_sous(dialogue, extension, || format.encoder(&couche))?;
            Ok(chemin.map(|chemin| {
                let message = message_de_fin(&nom_du_fichier(&chemin), exportees, sans_valeur);
                let dossier = chemin.parent().map(Path::to_path_buf).unwrap_or_default();
                (message, dossier)
            }))
        }));
    }

    /// À appeler à chaque image : relève la fin de l'export et garde son message.
    pub fn relever(&mut self) {
        let Some(tache) = &mut self.tache else {
            return;
        };
        let fin = match tache.relever() {
            Some(fin) => fin,
            None if tache.en_cours() => return,
            // Le fil a paniqué avant de répondre : plus rien à attendre.
            None => Err("l'export s'est interrompu".to_owned()),
        };
        self.tache = None;
        match fin {
            Ok(Some((message, dossier))) => {
                self.dossier = (!dossier.as_os_str().is_empty()).then_some(dossier);
                self.message = Some(message);
            }
            Ok(None) => {
                self.dossier = None;
                self.message = None;
            }
            Err(erreur) => {
                self.dossier = None;
                self.message = Some(format!("Export impossible : {erreur}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use coeur::sig::csv::lire_csv;
    use coeur::sig::geojson::lire_geojson;

    use super::*;
    use crate::mesures::seance::essais::session_de_la_version_1;

    const LIEU: LonLat = LonLat {
        lon: 4.7,
        lat: 47.3,
    };

    /// Une hauteur de 2,23 m, une largeur de 6,40 m et une longueur de 12,35 m (fichier témoin de la séance), et une
    /// surface.
    fn mesures() -> Mesures {
        let mut mesures = session_de_la_version_1().mesures;
        mesures.ajouter_carte(MesureCarte {
            nom: String::new(),
            points: vec![
                LIEU,
                LonLat { lon: 4.71, ..LIEU },
                LonLat { lat: 47.31, ..LIEU },
            ],
            resultat: Resultat::Surface {
                aire: 146.204,
                perimetre: 52.8,
            },
            photo: None,
        });
        mesures
    }

    fn valeur<'a>(couche: &'a CoucheSig, rang: usize, colonne: &str) -> &'a Valeur {
        &couche.objets[rang].attributs[colonne]
    }

    #[test]
    fn chaque_mesure_a_sa_ligne_avec_sa_valeur_ses_photos_et_son_lien() {
        let Contenu {
            couche,
            exportees,
            sans_valeur,
        } = contenu(&mesures());
        assert_eq!((couche.objets.len(), exportees, sans_valeur), (4, 4, 0));
        for (rang, (genre, nombre, unite, forme)) in [
            ("Hauteur", 2.23, "m", "Point"),
            ("Largeur", 6.4, "m", "Ligne"),
            ("Longueur", 12.35, "m", "Ligne"),
            ("Surface", 146.2, "m²", "Polygone"),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(*valeur(&couche, rang, "type"), Valeur::Texte(genre.into()));
            assert_eq!(*valeur(&couche, rang, "valeur"), Valeur::Nombre(nombre));
            assert_eq!(*valeur(&couche, rang, "unite"), Valeur::Texte(unite.into()));
            assert_eq!(couche.objets[rang].geometrie.nom_type(), forme);
        }
        assert_eq!(*valeur(&couche, 0, "photos"), Valeur::Texte("a b".into()));
        assert_eq!(
            *valeur(&couche, 1, "lien"),
            Valeur::Texte("https://api.panoramax.xyz/#focus=pic&pic=large".into())
        );
        assert!(matches!(valeur(&couche, 1, "incertitude"), Valeur::Nombre(i) if *i > 0.0));
        assert_eq!(
            *valeur(&couche, 2, "remarque"),
            Valeur::Texte("Mesurée sur le fond de carte.".into())
        );
        assert_eq!(*valeur(&couche, 3, "perimetre"), Valeur::Nombre(52.8));
        let Geometrie::Polygone(anneaux) = &couche.objets[3].geometrie else {
            panic!("polygone attendu");
        };
        assert_eq!(anneaux[0].first(), anneaux[0].last(), "anneau fermé");
    }

    #[test]
    fn les_deux_formats_se_relisent_avec_les_memes_valeurs() {
        let couche = contenu(&mesures()).couche;
        let csv = Format::Csv.encoder(&couche).unwrap();
        let lignes = String::from_utf8(csv.clone()).unwrap();
        assert!(
            lignes.starts_with("\u{FEFF}nom;type;valeur;unite;"),
            "{lignes}"
        );
        assert!(lignes.contains("\nLargeur 1;Largeur;6,4;m;"), "{lignes}");
        let geojson = String::from_utf8(Format::GeoJson.encoder(&couche).unwrap()).unwrap();
        for relue in [lire_csv(&csv).unwrap(), lire_geojson(&geojson).unwrap()] {
            assert_eq!(relue.objets.len(), couche.objets.len());
            for (avant, apres) in couche.objets.iter().zip(&relue.objets) {
                assert_eq!(apres.geometrie, avant.geometrie);
                assert_eq!(apres.attributs["valeur"], avant.attributs["valeur"]);
                assert_eq!(apres.attributs["photos"], avant.attributs["photos"]);
            }
        }
    }

    #[test]
    fn l_incertitude_d_une_hauteur_vaut_deux_ecarts_types_comme_a_l_ecran() {
        let mesures = mesures();
        let mesure = &mesures.liste()[0];
        let hauteur = mesure.calcul.sommets[0].hauteur.as_ref().unwrap();
        let attendue = 2.0 * hauteur.incertitude.unwrap();
        let exportee = lignes_de_la_hauteur(mesure)[0].incertitude.unwrap();
        assert!((exportee - attendue).abs() < 1e-9);
        let precision = format!("± {} m", format!("{attendue:.2}").replace('.', ","));
        let texte = mesure.resume();
        assert!(texte.contains(&precision), "{texte} : {precision}");
    }

    #[test]
    fn plusieurs_sommets_donnent_leurs_hauteurs_et_leurs_ecarts() {
        let mut session = session_de_la_version_1();
        session.mesures.choisir(0);
        session.mesures.ajouter_sommet();
        session
            .mesures
            .poser_sommet(session.preparations.calage(), "a", 1, 1.0);
        session.mesures.actualiser(&session.preparations);
        let lignes = lignes_de_la_hauteur(&session.mesures.liste()[0]);
        let noms: Vec<&str> = lignes.iter().map(|ligne| ligne.nom.as_str()).collect();
        assert_eq!(
            noms,
            [
                "Hauteur 1 – Sommet 1",
                "Hauteur 1 – Sommet 2",
                "Hauteur 1 – Écart 1–2"
            ]
        );
        let ecart = lignes[1].valeur - lignes[0].valeur;
        assert!((lignes[2].valeur - ecart).abs() < 1e-9);
    }

    #[test]
    fn une_mesure_sans_valeur_est_laissee_de_cote_et_le_message_le_dit() {
        let mut mesures = mesures();
        let fiche = mesures.largeurs()[0].fiche.clone();
        let direction = mesures.largeurs()[0].directions[0];
        mesures.nouvelle_mesure();
        mesures.poser_visee(&fiche, direction);
        let contenu = contenu(&mesures);
        assert_eq!((contenu.exportees, contenu.sans_valeur), (4, 1));
        assert_eq!(
            message_de_fin("m.csv", 4, 1),
            "4 mesures enregistrées : m.csv (1 mesure sans valeur laissée de côté)"
        );
    }

    #[test]
    fn le_bouton_est_grise_sans_valeur_ou_pendant_un_export() {
        let libre = ExportMesures::default();
        assert_eq!(libre.raison_de_l_interdiction(&mesures()), None);
        assert!(
            libre
                .raison_de_l_interdiction(&Mesures::default())
                .is_some()
        );
        let en_cours = ExportMesures {
            tache: Some(Tache::lancer(&Context::default(), || Ok(None))),
            ..ExportMesures::default()
        };
        assert!(en_cours.raison_de_l_interdiction(&mesures()).is_some());
    }
}
