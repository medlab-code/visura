// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export PNG et PDF du profil en travers (et en long en 2e page du PDF).
//!
//! La composition des graphiques et des légendes est figée au clic, puis la fenêtre « Enregistrer sous »,
//! l'encodage et l'écriture atomique du fichier se font sur un fil de fond (`Tache`).

mod pdf;
mod png;
pub(crate) mod polices;

use std::path::PathBuf;

use eframe::egui::Context;
use interface::tache::Tache;
use rfd::FileDialog;
use services::panoramax::lien_photo;

use self::pdf::{DonneesPdf, encoder_pdf};
use self::png::{DonneesPng, encoder_png, largeur_logique};
use self::polices::Polices;
use crate::enregistrer_sous::{enregistrer_sous, nom_du_fichier};
use crate::horloge;
use crate::photo::fichier_image;
use crate::profil::fenetre::titre_du_lieu;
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
        lieu: Option<&str>,
        sombre: bool,
    ) {
        if self.tache.is_some() {
            return;
        }
        let Ok(polices) = Polices::charger() else {
            self.message = Some(("Polices d'export introuvables".to_owned(), true));
            return;
        };
        let mesurer = |t: &str, p| polices.mesurer(t, p);
        let hauteur = scene::hauteur_a_exporter(sujet, largeur_logique(), &mesurer, true);
        let Some(scene_travers) = scene::composer(sujet, (largeur_logique(), hauteur), &mesurer)
        else {
            self.message = Some(("Graphique indisponible pour l'export".to_owned(), true));
            return;
        };
        let lecture = if scene_travers.formes_du_long.is_empty() {
            legende::lecture_travers(sujet, scene_travers.canopee)
        } else {
            legende::lecture(sujet, scene_travers.canopee)
        };
        let titre = titre_du_lieu(lieu);
        let nom = nom_propose(&titre, "png");
        let donnees = DonneesPng {
            titre,
            lecture,
            resultats: legende::resultats(sujet),
            scene: scene_travers,
            hauteur_scene: hauteur,
            sombre,
        };
        let dialogue = dialogue_enregistrer(
            &nom,
            "Image PNG",
            &["png"],
            fichier_image::dossier().ok(),
            fenetre,
        );
        self.message = None;
        self.tache = Some(Tache::lancer(contexte, move || {
            enregistrer_sous(dialogue, "png", || encoder_png(&donnees))
                .map(|chemin| chemin.map(|chemin| nom_du_fichier(&chemin)))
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
        let mesurer = |t: &str, p| polices.mesurer(t, p);
        let hauteur = scene::hauteur_a_exporter(sujet, largeur, &mesurer, false);
        let taille_scene = (largeur, hauteur);
        let Some(scene_travers) = scene::composer_travers(sujet, taille_scene, &mesurer) else {
            self.message = Some(("Graphique indisponible pour l'export".to_owned(), true));
            return;
        };
        let graphique_long = if avec_long {
            en_long::composer(sujet, largeur, 260.0, &mesurer)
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
            &nom_propose(&titre_du_lieu(lieu), "pdf"),
            "Document PDF",
            &["pdf"],
            fichier_image::dossier().ok(),
            fenetre,
        );
        self.message = None;
        self.tache = Some(Tache::lancer(contexte, move || {
            enregistrer_sous(dialogue, "pdf", || encoder_pdf(&donnees))
                .map(|chemin| chemin.map(|chemin| nom_du_fichier(&chemin)))
        }));
    }
}

/// Nom de fichier tiré du titre de la fenêtre : les mots joints par « _ », sans les séparateurs isolés (« · », « – »),
/// sans le « + » du PR, et les caractères interdits par Windows en « - ».
fn nom_propose(titre: &str, extension: &str) -> String {
    let permis = titre
        .replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "-")
        .replace('+', "");
    let mots: Vec<&str> = permis
        .split_whitespace()
        .filter(|mot| !matches!(*mot, "·" | "–" | "—" | "-"))
        .collect();
    format!("{}.{extension}", mots.join("_"))
}

/// Fenêtre « Enregistrer sous », ouverte sur `dossier` ; sans lui, le système propose le dernier utilisé.
fn dialogue_enregistrer(
    nom: &str,
    libelle_filtre: &str,
    extensions: &[&str],
    dossier: Option<PathBuf>,
    fenetre: Option<&eframe::Frame>,
) -> FileDialog {
    let mut dialogue = FileDialog::new()
        .set_title("Enregistrer le profil")
        .set_file_name(nom)
        .add_filter(libelle_filtre, extensions);
    if let Some(dossier) = dossier {
        dialogue = dialogue.set_directory(dossier);
    }
    match fenetre {
        Some(f) => dialogue.set_parent(f),
        None => dialogue,
    }
}

/// Date du jour en `JJ/MM/AAAA`.
fn date_du_jour() -> String {
    let [annee, mois, jour, ..] = horloge::maintenant();
    format!("{jour:02}/{mois:02}/{annee:04}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "7af95369-e007-4f15-b189-a908a82a78c7";

    #[test]
    fn le_nom_propose_est_le_titre_de_la_fenetre_sans_espaces_ni_separateurs() {
        let titre = titre_du_lieu(Some("Pouilly-en-Auxois – D981 – PR\u{a0}28 +1619"));
        assert_eq!(
            nom_propose(&titre, "png"),
            "Profil_en_travers_Pouilly-en-Auxois_D981_PR_28_1619.png"
        );
        assert_eq!(
            nom_propose(&titre_du_lieu(None), "pdf"),
            "Profil_en_travers.pdf"
        );
        assert_eq!(nom_propose("D1/D2 : pont", "pdf"), "D1-D2_pont.pdf");
    }

    #[test]
    fn la_fenetre_d_enregistrement_s_ouvre_sur_le_dossier_donne() {
        let dossier = PathBuf::from("/images/Visura");
        let dialogue = dialogue_enregistrer("a.png", "Image PNG", &["png"], Some(dossier), None);
        // `rfd` ne donne pas accès au dossier : on le lit dans sa forme de mise au point.
        assert!(format!("{dialogue:?}").contains(r#"starting_directory: Some("/images/Visura")"#));
    }

    #[test]
    fn le_lien_photo_pointe_vers_l_uuid_entier() {
        assert_eq!(
            lien_photo(UUID),
            format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")
        );
    }
}
