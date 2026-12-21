// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export de la vue du dessus en GeoTIFF (Lambert 93, pour un SIG).
//!
//! Déroulement : au clic, `main.rs` copie tout de suite la texture de la vue affichée dans un tampon (`CopieImage`) et
//! fige ses coins, sa photo et sa date ; une photo arrivée ensuite ne change donc rien au fichier. Le reste se passe
//! sur un fil de fond (`Tache`) : lecture du tampon, fenêtre « Enregistrer sous » (qui ne bloque pas l'interface),
//! encodage puis écriture dans un fichier temporaire, renommé une fois complet. Le résultat s'affiche dans l'onglet
//! « Vue du dessus ». Une seule exportation à la fois.

use std::fs;
use std::path::{Path, PathBuf};

use coeur::dessus::geotiff::{depremultiplier, geotiff};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::FileDialog;

use crate::rendu_dessus::CopieImage;
use crate::vue_dessus::VueAffichee;

/// Extension ajoutée à un nom saisi sans extension.
const EXTENSION: &str = "tif";

/// Fin d'une exportation : le nom du fichier écrit, `None` si l'utilisateur a annulé, ou l'erreur.
type Fin = Result<Option<String>, String>;

/// Ce que la vue affichée a de figé au clic : son image et de quoi décrire le fichier.
struct Figee {
    copie: CopieImage,
    coins: [LonLat; 4],
    description: String,
    nom_propose: String,
}

/// État de l'export : demande de l'onglet, exportation en cours, dernier message.
#[derive(Default)]
pub struct ExportDessus {
    demande: bool,
    tache: Option<Tache<Fin>>,
    message: Option<String>,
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

    /// Une erreur avant le lancement (copie de la texture impossible, vue disparue).
    pub fn echouer(&mut self, erreur: &str) {
        self.message = Some(format!("Export GeoTIFF impossible : {erreur}"));
    }

    /// Lance l'export de la vue figée : `copie` est celle de la texture de `vue`, `date` celle de sa photo. La fenêtre
    /// « Enregistrer sous » est rattachée à `fenetre`.
    pub fn lancer(
        &mut self,
        contexte: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
        copie: CopieImage,
        vue: &VueAffichee,
        date: Option<&str>,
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
            nom_propose: nom_propose(&vue.photo),
        };
        let dialogue = dialogue_enregistrer(&figee.nom_propose).set_parent(fenetre);
        self.message = None;
        self.tache = Some(Tache::lancer(contexte, move || exporter(dialogue, figee)));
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
            Ok(Some(nom)) => self.message = Some(format!("GeoTIFF enregistré : {nom}")),
            Ok(None) => {}
            Err(erreur) => self.echouer(&erreur),
        }
    }
}

/// Nom proposé : `vue-du-dessus-<UUID entier>.tif`.
fn nom_propose(photo: &str) -> String {
    format!("vue-du-dessus-{photo}.{EXTENSION}")
}

/// Dossier proposé : Téléchargements, à défaut le dossier personnel.
fn dossier_propose() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

/// Fenêtre « Enregistrer sous », filtrée sur les GeoTIFF.
fn dialogue_enregistrer(nom_propose: &str) -> FileDialog {
    let dialogue = FileDialog::new()
        .set_title("Exporter la vue du dessus en GeoTIFF")
        .set_file_name(nom_propose)
        .add_filter("GeoTIFF", &["tif", "tiff"]);
    match dossier_propose() {
        Some(dossier) => dialogue.set_directory(dossier),
        None => dialogue,
    }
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

/// Chemin choisi, avec `.tif` ajouté si le nom n'a pas d'extension. Erreur si ce nom complété existe déjà : la fenêtre n'a
/// demandé de confirmer le remplacement que pour le nom saisi.
fn avec_extension(choisi: PathBuf) -> Result<PathBuf, String> {
    if choisi.extension().is_some() {
        return Ok(choisi);
    }
    let complet = choisi.with_extension(EXTENSION);
    if complet.exists() {
        return Err(format!("{} existe déjà", nom_du_fichier(&complet)));
    }
    Ok(complet)
}

/// Sur le fil de fond : lit l'image, demande où l'enregistrer, puis écrit. `Ok(None)` : annulé, rien n'est écrit.
fn exporter(dialogue: FileDialog, figee: Figee) -> Fin {
    let (largeur, hauteur) = figee.copie.taille();
    let mut octets = figee.copie.lire()?;
    // `rfd` ne distingue pas l'annulation d'un portail absent ou en échec : les deux rendent `None`.
    let Some(chemin) = dialogue.save_file() else {
        return Ok(None);
    };
    let chemin = avec_extension(chemin)?;
    depremultiplier(&mut octets);
    let image = geotiff(largeur, hauteur, &octets, figee.coins, &figee.description)?;
    ecrire_sans_troncature(&chemin, &image)?;
    Ok(Some(nom_du_fichier(&chemin)))
}

fn nom_du_fichier(chemin: &Path) -> String {
    chemin.file_name().map_or_else(
        || chemin.display().to_string(),
        |nom| nom.to_string_lossy().into_owned(),
    )
}

/// Écrit dans un fichier temporaire du même dossier puis le renomme : en cas d'échec, pas de fichier tronqué.
fn ecrire_sans_troncature(chemin: &Path, octets: &[u8]) -> Result<(), String> {
    let temporaire = chemin.with_file_name(format!(".{}.tmp", nom_du_fichier(chemin)));
    let ecrit = fs::write(&temporaire, octets).and_then(|()| fs::rename(&temporaire, chemin));
    ecrit.map_err(|e| {
        // Le fichier temporaire n'existe peut-être pas : l'échec du retrait ne dit rien de plus.
        let _ = fs::remove_file(&temporaire);
        format!("écriture de {} impossible : {e}", chemin.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "0a1b2c3d-1111-2222-3333-444455556666";

    #[test]
    fn le_nom_propose_porte_l_uuid_entier_et_l_extension() {
        assert_eq!(nom_propose(UUID), format!("vue-du-dessus-{UUID}.tif"));
    }

    #[test]
    fn un_nom_sans_extension_recoit_tif_les_autres_restent() {
        for (choisi, attendu) in [
            ("/a/b/vue", "/a/b/vue.tif"),
            ("/a/b/vue.tiff", "/a/b/vue.tiff"),
            ("/a/b/vue.TIF", "/a/b/vue.TIF"),
            ("/a/b/v2.0", "/a/b/v2.0"),
        ] {
            assert_eq!(avec_extension(choisi.into()), Ok(attendu.into()));
        }
    }

    #[test]
    fn un_fichier_existant_n_est_pas_remplace_sans_confirmation() {
        let dossier = dossier_d_essai("existant");
        let existant = dossier.join("vue.tif");
        fs::write(&existant, b"ancien").unwrap();
        // Nom saisi sans extension : la fenêtre n'a rien demandé pour « vue.tif »
        let erreur = avec_extension(dossier.join("vue")).unwrap_err();
        assert_eq!(erreur, "vue.tif existe déjà");
        // Nom complet : le remplacement a été confirmé dans la fenêtre
        assert_eq!(avec_extension(existant.clone()), Ok(existant));
        fs::remove_dir_all(&dossier).unwrap();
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
            tache: Some(Tache::lancer(&Context::default(), || Ok(None))),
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
        ecrire_sans_troncature(&chemin, b"II*\0essai").unwrap();
        assert_eq!(fs::read(&chemin).unwrap(), b"II*\0essai");
        assert_eq!(fs::read_dir(&dossier).unwrap().count(), 1);
        fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn une_ecriture_impossible_ne_laisse_rien_et_dit_pourquoi() {
        let dossier = dossier_d_essai("echec");
        let chemin = dossier.join("absent").join("vue.tif");
        let erreur = ecrire_sans_troncature(&chemin, b"x").unwrap_err();
        assert!(erreur.contains("impossible"), "{erreur}");
        assert_eq!(fs::read_dir(&dossier).unwrap().count(), 0);
        fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn le_nom_du_fichier_est_celui_de_son_dernier_element() {
        assert_eq!(nom_du_fichier(Path::new("/a/b/vue.tif")), "vue.tif");
    }
}
