// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export de la vue du dessus en GeoTIFF (Lambert 93, pour un SIG).
//!
//! Déroulement : au clic, `main.rs` copie tout de suite la texture de la vue affichée dans un tampon (`CopieImage`) et
//! fige ses coins, sa photo et sa date ; une photo arrivée ensuite ne change donc rien au fichier. Le reste se passe
//! sur un fil de fond (`Tache`) : lecture du tampon, encodage puis écriture dans un fichier temporaire, renommé une fois
//! complet. Comme une capture de la photo, le fichier va sans rien demander dans le dossier Images de l'utilisateur
//! (sous-dossier `Visura`), nommé d'après le lieu (voir `fichier_image`). Le résultat s'affiche dans l'onglet « Vue du
//! dessus ». Une seule exportation à la fois.

use std::path::{Path, PathBuf};

use coeur::dessus::geotiff::{depremultiplier, geotiff};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use services::fichier::ecrire_atomique;

use crate::dessus::rendu_dessus::CopieImage;
use crate::dessus::vue_dessus::VueAffichee;
use crate::horloge::{self, DateHeure};
use crate::photo::fichier_image;

/// Fin d'une exportation : le nom du fichier écrit et son dossier, ou l'erreur.
type Fin = Result<(String, PathBuf), String>;

/// Ce que la vue affichée a de figé au clic : son image et de quoi décrire le fichier.
struct Figee {
    copie: CopieImage,
    coins: [LonLat; 4],
    description: String,
    /// Nom du fichier, sans son extension.
    nom: String,
}

/// État de l'export : demande de l'onglet, exportation en cours, dernier message et son dossier.
#[derive(Default)]
pub struct ExportDessus {
    demande: bool,
    tache: Option<Tache<Fin>>,
    message: Option<String>,
    dossier: Option<PathBuf>,
}

impl ExportDessus {
    /// Pourquoi le bouton est grisé ; `None` s'il peut servir.
    pub fn raison_de_l_interdiction(&self, vue_sur_la_carte: bool) -> Option<&'static str> {
        if self.tache.is_some() {
            Some("Un export est déjà en cours")
        } else if !vue_sur_la_carte {
            Some("Aucune vue du dessus n'est affichée sur la carte")
        } else {
            None
        }
    }

    /// L'onglet demande l'export ; `main.rs` le lance à la fin de l'image.
    pub fn demander(&mut self) {
        self.demande = true;
    }

    /// Vrai une fois par demande.
    pub fn prendre_la_demande(&mut self) -> bool {
        std::mem::take(&mut self.demande)
    }

    /// Message du dernier export (réussite ou erreur), tant qu'un autre n'a pas commencé.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Dossier du dernier export réussi, tant qu'un autre n'a pas commencé.
    pub fn dossier(&self) -> Option<&Path> {
        self.dossier.as_deref()
    }

    /// Une erreur avant le lancement (copie de la texture impossible, vue disparue).
    pub fn echouer(&mut self, erreur: &str) {
        self.dossier = None;
        self.message = Some(format!("Export GeoTIFF impossible : {erreur}"));
    }

    /// Lance l'export de la vue figée : `copie` est celle de la texture de `vue`, `date` celle de sa photo,
    /// `nom_du_lieu` le nom de fichier tiré de son lieu, s'il est connu.
    pub fn lancer(
        &mut self,
        contexte: &Context,
        copie: CopieImage,
        vue: &VueAffichee,
        date: Option<&str>,
        nom_du_lieu: Option<&str>,
    ) {
        let cadre = &vue.cadre;
        if copie.taille() != (cadre.largeur_px, cadre.hauteur_px) {
            self.echouer("l'image rendue n'a plus la taille de la vue affichée");
            return;
        }
        let figee = Figee {
            copie,
            coins: cadre.coins,
            description: description(
                &vue.photo,
                date,
                2.0 * cadre.demi_large,
                2.0 * cadre.demi_long,
            ),
            nom: nom_de_la_vue(nom_du_lieu, horloge::maintenant(), &vue.photo),
        };
        self.message = None;
        self.dossier = None;
        self.tache = Some(Tache::lancer(contexte, move || exporter(figee)));
    }

    /// À appeler à chaque image : relève la fin de l'exportation et prépare son message.
    pub fn relever(&mut self) {
        let Some(tache) = &mut self.tache else {
            return;
        };
        let Some(fin) = tache.relever() else {
            // Le fil a paniqué avant de répondre : plus rien à attendre.
            if !tache.en_cours() {
                self.tache = None;
                self.echouer("l'export s'est interrompu");
            }
            return;
        };
        self.tache = None;
        match fin {
            Ok((nom, dossier)) => {
                self.dossier = Some(dossier);
                self.message = Some(format!("GeoTIFF enregistré : {nom}"));
            }
            Err(erreur) => self.echouer(&erreur),
        }
    }
}

/// Nom du fichier sans son extension : celui du lieu ou, s'il est inconnu, la date et la photo, suivies de
/// `-vue-du-dessus`.
fn nom_de_la_vue(nom_du_lieu: Option<&str>, date: DateHeure, photo: &str) -> String {
    nom_du_lieu.map_or_else(
        || {
            format!(
                "{}-vue-du-dessus",
                fichier_image::nom_sans_lieu(date, photo)
            )
        },
        str::to_owned,
    )
}

/// Date `JJ/MM/AAAA` tirée du début ISO `AAAA-MM-JJ` de la fiche ; `None` si elle n'a pas cette forme (jamais inventée).
fn jour_de(date: Option<&str>) -> Option<String> {
    let jour = date?.get(..10)?;
    let forme_ok = jour.bytes().enumerate().all(|(rang, octet)| match rang {
        4 | 7 => octet == b'-',
        _ => octet.is_ascii_digit(),
    });
    forme_ok.then(|| format!("{}/{}/{}", &jour[8..10], &jour[5..7], &jour[0..4]))
}

/// Description inscrite dans le fichier : photo, jour (s'il est connu) et dimensions du cadre en mètres.
fn description(photo: &str, date: Option<&str>, largeur_m: f64, longueur_m: f64) -> String {
    let du = jour_de(date)
        .map(|jour| format!(" du {jour}"))
        .unwrap_or_default();
    format!("Vue du dessus, photo Panoramax {photo}{du}, {largeur_m} x {longueur_m} m")
}

/// Sur le fil de fond : lit l'image, l'encode et l'écrit dans le dossier des captures.
fn exporter(figee: Figee) -> Fin {
    let (largeur, hauteur) = figee.copie.taille();
    let mut octets = figee.copie.lire()?;
    depremultiplier(&mut octets);
    let image = geotiff(largeur, hauteur, &octets, figee.coins, &figee.description)?;
    let dossier = fichier_image::dossier()?;
    let nom = fichier_image::nom_libre(&dossier, &figee.nom, "tif");
    ecrire_atomique(&dossier.join(&nom), &image)?;
    Ok((nom, dossier))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    const UUID: &str = "0a1b2c3d-1111-2222-3333-444455556666";

    #[test]
    fn le_nom_est_celui_du_lieu_ou_a_defaut_la_date_et_la_photo() {
        let date = [2026, 12, 24, 9, 5, 7];
        let lieu = "D114D_PR_0_0241_Commarin";
        assert_eq!(nom_de_la_vue(Some(lieu), date, UUID), lieu);
        assert_eq!(
            nom_de_la_vue(None, date, UUID),
            format!("visura-2026-12-24-090507-{UUID}-vue-du-dessus")
        );
    }

    #[test]
    fn la_description_donne_la_photo_entiere_le_jour_et_les_dimensions() {
        assert_eq!(
            description(UUID, Some("2024-05-17T10:20:30+00:00"), 16.0, 30.0),
            format!("Vue du dessus, photo Panoramax {UUID} du 17/05/2024, 16 x 30 m")
        );
        assert_eq!(
            description(UUID, Some("2024-05-17T10:20:30Z"), 30.0, 30.0),
            format!("Vue du dessus, photo Panoramax {UUID} du 17/05/2024, 30 x 30 m")
        );
    }

    #[test]
    fn sans_date_ou_avec_une_date_illisible_le_jour_est_omis() {
        let attendu = format!("Vue du dessus, photo Panoramax {UUID}, 16 x 30 m");
        assert_eq!(description(UUID, None, 16.0, 30.0), attendu);
        assert_eq!(description(UUID, Some("hier"), 16.0, 30.0), attendu);
        assert_eq!(
            description(UUID, Some("17/05/2024 10:20"), 16.0, 30.0),
            attendu
        );
        assert_eq!(description(UUID, Some(""), 16.0, 30.0), attendu);
    }

    #[test]
    fn le_bouton_est_grise_sans_vue_ou_pendant_un_export() {
        let libre = ExportDessus::default();
        assert_eq!(libre.raison_de_l_interdiction(true), None);
        assert!(
            libre
                .raison_de_l_interdiction(false)
                .unwrap()
                .contains("Aucune vue")
        );
        let en_cours = ExportDessus {
            tache: Some(Tache::lancer(&Context::default(), || {
                Ok((String::new(), PathBuf::new()))
            })),
            ..ExportDessus::default()
        };
        assert!(
            en_cours
                .raison_de_l_interdiction(true)
                .unwrap()
                .contains("en cours")
        );
    }

    #[test]
    fn une_demande_n_est_prise_qu_une_fois() {
        let mut export = ExportDessus::default();
        assert!(!export.prendre_la_demande());
        export.demander();
        assert!(export.prendre_la_demande());
        assert!(!export.prendre_la_demande());
    }

    /// Dossier d'essai neuf, sous le dossier temporaire du système.
    fn dossier_d_essai(nom: &str) -> PathBuf {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        fs::create_dir_all(&dossier).expect("dossier d'essai");
        dossier
    }

    #[test]
    fn l_ecriture_laisse_le_fichier_complet_et_aucun_temporaire() {
        let dossier = dossier_d_essai("ecriture");
        let chemin = dossier.join("vue.tif");
        ecrire_atomique(&chemin, b"II*\0essai").unwrap();
        assert_eq!(fs::read(&chemin).unwrap(), b"II*\0essai");
        assert_eq!(fs::read_dir(&dossier).unwrap().count(), 1);
        fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn une_ecriture_impossible_ne_laisse_rien_et_dit_pourquoi() {
        let dossier = dossier_d_essai("echec");
        let chemin = dossier.join("absent").join("vue.tif");
        let erreur = ecrire_atomique(&chemin, b"x").unwrap_err();
        assert!(erreur.contains("impossible"), "{erreur}");
        assert_eq!(fs::read_dir(&dossier).unwrap().count(), 0);
        fs::remove_dir_all(&dossier).unwrap();
    }
}
