// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export PNG et PDF du profil en travers (et en long en 2e page du PDF).
//!
//! La composition des graphiques et des légendes est figée au clic, puis la fenêtre « Enregistrer sous »,
//! l'encodage et l'écriture atomique du fichier se font sur un fil de fond (`Tache`).

mod pdf;
mod png;
pub(crate) mod polices;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::Context;
use interface::tache::Tache;
use rfd::FileDialog;
use services::panoramax;

use self::pdf::{DonneesPdf, encoder_pdf};
use self::png::{DonneesPng, encoder_png, hauteur_scene_cible, largeur_logique};
use self::polices::Polices;
use crate::profil::scene::Sujet;
use crate::profil::{en_long, legende, scene};

type Fin = Result<Option<String>, String>;

/// État de l'export PNG/PDF dans la fenêtre du profil.
#[derive(Default)]
pub struct ExportProfil {
    tache: Option<Tache<Fin>>,
    /// Dernier message affiché à l'utilisateur : texte et indicateur d'erreur.
    message: Option<(String, bool)>,
}

impl ExportProfil {
    pub fn en_cours(&self) -> bool {
        self.tache.is_some()
    }

    /// Dernier message (`(texte, erreur)`), tant qu'un autre export n'a pas commencé.
    pub fn message(&self) -> Option<(&str, bool)> {
        self.message
            .as_ref()
            .map(|(texte, erreur)| (texte.as_str(), *erreur))
    }

    pub fn relever(&mut self) {
        let Some(tache) = &mut self.tache else {
            return;
        };
        let Some(fin) = tache.relever() else {
            if !tache.en_cours() {
                self.tache = None;
                self.message = Some(("Export du profil interrompu".to_owned(), true));
            }
            return;
        };
        self.tache = None;
        self.message = match fin {
            Ok(Some(nom)) => Some((format!("Enregistré : {nom}"), false)),
            Ok(None) => None,
            Err(erreur) => Some((format!("Export impossible : {erreur}"), true)),
        };
    }

    pub fn lancer_png(
        &mut self,
        contexte: &Context,
        fenetre: Option<&eframe::Frame>,
        sujet: &Sujet,
        titre: String,
        photo_id: &str,
        sombre: bool,
    ) {
        if self.tache.is_some() {
            return;
        }
        let Ok(polices) = Polices::charger() else {
            self.message = Some(("Polices d'export introuvables".to_owned(), true));
            return;
        };
        let hauteur = hauteur_scene_cible(sujet.profil.en_long.is_some());
        let Some(scene_travers) = scene::composer(sujet, (largeur_logique(), hauteur), &|t, p| {
            polices.mesurer(t, p)
        }) else {
            self.message = Some(("Graphique indisponible pour l'export".to_owned(), true));
            return;
        };
        let lecture = if scene_travers.formes_du_long.is_empty() {
            legende::lecture_travers(sujet, scene_travers.canopee)
        } else {
            legende::lecture(sujet, scene_travers.canopee)
        };
        let donnees = DonneesPng {
            titre,
            lecture,
            resultats: legende::resultats(sujet),
            scene: scene_travers,
            hauteur_scene: hauteur,
            sombre,
        };
        let dialogue = dialogue_enregistrer(
            &nom_propose(photo_id, "png"),
            "Image PNG",
            &["png"],
            fenetre,
        );
        self.message = None;
        self.tache = Some(Tache::lancer(contexte, move || {
            exporter(dialogue, "png", || encoder_png(&donnees))
        }));
    }

    pub fn lancer_pdf(
        &mut self,
        contexte: &Context,
        fenetre: Option<&eframe::Frame>,
        sujet: &Sujet,
        lieu: Option<&str>,
        photo_id: &str,
        avec_long: bool,
    ) {
        if self.tache.is_some() {
            return;
        }
        let Ok(polices) = Polices::charger() else {
            self.message = Some(("Polices d'export introuvables".to_owned(), true));
            return;
        };
        let largeur = largeur_logique();
        let taille_scene = (largeur, 360.0);
        let Some(scene_travers) =
            scene::composer_travers(sujet, taille_scene, &|t, p| polices.mesurer(t, p))
        else {
            self.message = Some(("Graphique indisponible pour l'export".to_owned(), true));
            return;
        };
        let graphique_long = if avec_long {
            en_long::composer(sujet, largeur, 260.0, &|t, p| polices.mesurer(t, p))
        } else {
            None
        };
        let lecture_long = graphique_long
            .as_ref()
            .and_then(|_| legende::lecture_du_long(sujet));
        let donnees = DonneesPdf {
            lieu: lieu.map(ToOwned::to_owned),
            date_edition: date_du_jour(),
            photo_id: photo_id.to_owned(),
            lien_photo: lien_photo(photo_id),
            lecture_travers: legende::lecture_travers(sujet, scene_travers.canopee),
            resultats: legende::resultats(sujet),
            scene_travers,
            taille_scene,
            graphique_long,
            largeur_long: largeur,
            lecture_long,
        };
        let dialogue = dialogue_enregistrer(
            &nom_propose(photo_id, "pdf"),
            "Document PDF",
            &["pdf"],
            fenetre,
        );
        self.message = None;
        self.tache = Some(Tache::lancer(contexte, move || {
            exporter(dialogue, "pdf", || encoder_pdf(&donnees))
        }));
    }
}

fn nom_propose(photo_id: &str, extension: &str) -> String {
    format!("profil-{photo_id}.{extension}")
}

fn lien_photo(photo_id: &str) -> String {
    let base = panoramax::URL_API.trim_end_matches("/api");
    format!("{base}/#focus=pic&pic={photo_id}")
}

fn dialogue_enregistrer(
    nom: &str,
    libelle_filtre: &str,
    extensions: &[&str],
    fenetre: Option<&eframe::Frame>,
) -> FileDialog {
    let dialogue = FileDialog::new()
        .set_title("Enregistrer le profil")
        .set_file_name(nom)
        .add_filter(libelle_filtre, extensions);
    match fenetre {
        Some(f) => dialogue.set_parent(f),
        None => dialogue,
    }
}

fn exporter(
    dialogue: FileDialog,
    extension: &str,
    encoder: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Fin {
    let Some(chemin) = dialogue.save_file() else {
        return Ok(None);
    };
    let chemin = avec_extension(chemin, extension)?;
    let octets = encoder()?;
    ecrire_sans_troncature(&chemin, &octets)?;
    Ok(Some(nom_du_fichier(&chemin)))
}

fn avec_extension(chemin: PathBuf, extension: &str) -> Result<PathBuf, String> {
    if chemin.extension().is_some() {
        return Ok(chemin);
    }
    let complet = chemin.with_extension(extension);
    if complet.exists() {
        return Err(format!("{} existe déjà", nom_du_fichier(&complet)));
    }
    Ok(complet)
}

fn nom_du_fichier(chemin: &Path) -> String {
    chemin.file_name().map_or_else(
        || chemin.display().to_string(),
        |nom| nom.to_string_lossy().into_owned(),
    )
}

fn ecrire_sans_troncature(chemin: &Path, octets: &[u8]) -> Result<(), String> {
    let temporaire = chemin.with_file_name(format!(".{}.tmp", nom_du_fichier(chemin)));
    let ecrit = fs::write(&temporaire, octets).and_then(|()| fs::rename(&temporaire, chemin));
    ecrit.map_err(|e| {
        let _ = fs::remove_file(&temporaire);
        format!("écriture de {} impossible : {e}", chemin.display())
    })
}

/// Date du jour en `JJ/MM/AAAA` (UTC), sans dépendance externe.
fn date_du_jour() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let jours = secs.div_euclid(86_400) + 719_468;
    let era = if jours >= 0 { jours } else { jours - 146_096 } / 146_097;
    let doe = (jours - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let annee = y + i64::from(m <= 2);
    format!("{d:02}/{m:02}/{annee:04}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "7af95369-e007-4f15-b189-a908a82a78c7";

    #[test]
    fn le_nom_propose_porte_l_uuid_entier() {
        assert_eq!(nom_propose(UUID, "png"), format!("profil-{UUID}.png"));
        assert_eq!(nom_propose(UUID, "pdf"), format!("profil-{UUID}.pdf"));
    }

    #[test]
    fn le_lien_photo_pointe_vers_l_uuid_entier() {
        assert_eq!(
            lien_photo(UUID),
            format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")
        );
    }

    #[test]
    fn l_extension_est_ajoutee_sans_ecraser_un_fichier_existant() {
        let dossier =
            std::env::temp_dir().join(format!("visura-profil-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        fs::create_dir_all(&dossier).unwrap();
        let existant = dossier.join("profil.pdf");
        fs::write(&existant, b"ancien").unwrap();
        let err = avec_extension(dossier.join("profil"), "pdf").unwrap_err();
        assert_eq!(err, "profil.pdf existe déjà");
        assert_eq!(avec_extension(existant.clone(), "pdf"), Ok(existant));
        fs::remove_dir_all(&dossier).unwrap();
    }
}
