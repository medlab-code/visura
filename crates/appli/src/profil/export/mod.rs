// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export PNG et PDF des profils en travers et en long.
//!
//! La composition des graphiques et des légendes est figée au clic, puis la fenêtre « Enregistrer sous »,
//! l'encodage et l'écriture atomique du fichier se font sur un fil de fond (`Tache`).

mod medias;
mod pdf;
mod png;
pub(crate) mod polices;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::Context;
use interface::tache::Tache;
use rfd::FileDialog;
use services::ClientWeb;
use services::panoramax::lien_photo;

pub use self::medias::{HAUTEUR_VIGNETTE_PX, LARGEUR_VIGNETTE_PX};
use self::medias::{encoder_rgb_jpeg, preparer_carte_pdf, preparer_photo_pdf};
use self::pdf::{DonneesPdf, SourceTerrainPdf, encoder_pdf};
use self::png::{DonneesPng, encoder_png, largeur_logique};
use self::polices::Polices;
use crate::enregistrer_sous::{dialogue_fichier, enregistrer_sous, nom_du_fichier};
use crate::horloge;
use crate::photo::fichier_image;
use crate::photo::rendu_photo::CopieVignette;
use crate::profil::fenetre::{PhotoDuProfil, titre_du_lieu};
use crate::profil::preferences::COUPES_VOISINES;
use crate::profil::scene::{Mesure, Sujet};
use crate::profil::{en_long, legende, scene};

type Fin = Result<Option<PathBuf>, String>;

/// État de l'export PNG/PDF dans la fenêtre du profil.
#[derive(Default)]
pub struct ExportProfil {
    tache: Option<Tache<Fin>>,
    /// Dernier message affiché à l'utilisateur : texte et indicateur d'erreur.
    message: Option<(String, bool)>,
    dossier: Option<PathBuf>,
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

    /// Dossier du dernier export réussi, tant qu'un autre export n'a pas commencé.
    pub fn dossier(&self) -> Option<&Path> {
        self.dossier.as_deref()
    }

    pub fn relever(&mut self) {
        let Some(tache) = &mut self.tache else {
            return;
        };
        let Some(fin) = tache.relever() else {
            if !tache.en_cours() {
                self.tache = None;
                self.dossier = None;
                self.message = Some(("Export du profil interrompu".to_owned(), true));
            }
            return;
        };
        self.tache = None;
        match fin {
            Ok(Some(chemin)) => {
                self.dossier = crate::enregistrer_sous::dossier_parent(&chemin);
                self.message = Some((format!("Enregistré : {}", nom_du_fichier(&chemin)), false));
            }
            Ok(None) => {
                self.dossier = None;
                self.message = None;
            }
            Err(erreur) => {
                self.dossier = None;
                self.message = Some((format!("Export impossible : {erreur}"), true));
            }
        }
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
        self.dossier = None;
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
        }));
    }

    pub fn lancer_pdf(
        &mut self,
        contexte: &Context,
        fenetre: Option<&eframe::Frame>,
        client: &Arc<ClientWeb>,
        demande: DemandePdf<'_>,
    ) {
        let DemandePdf {
            sujet,
            photo,
            lieu,
            copie_vignette,
        } = demande;
        if self.tache.is_some() {
            return;
        }
        self.dossier = None;
        let Ok(polices) = Polices::charger() else {
            self.message = Some(("Polices d'export introuvables".to_owned(), true));
            return;
        };
        let largeur = largeur_logique();
        let mesurer = |t: &str, p| polices.mesurer(t, p);
        // Composé au ratio de la boîte PDF haute gauche (66 % d'A4 paysage) pour éviter les grandes marges blanches.
        let taille_scene = (largeur, 440.0);
        let Some(scene_travers) = scene::composer_travers_sans_cle(sujet, taille_scene, &mesurer)
        else {
            self.message = Some(("Graphique indisponible pour l'export".to_owned(), true));
            return;
        };
        let cle_travers = scene::mots_de_la_cle(sujet)
            .into_iter()
            .filter(|m| m.montre)
            .collect();
        let graphique_long = composer_long_du_pdf(sujet, largeur, &mesurer);
        let source_terrain = if sujet.nuage.is_some_and(|n| n.points_sol > 0) {
            SourceTerrainPdf::NuageLidarHd
        } else if sujet.profil.source.nom().contains("LiDAR") {
            SourceTerrainPdf::MntLidarHd
        } else {
            SourceTerrainPdf::RgeAlti
        };
        let coupes_voisines: Vec<f64> = COUPES_VOISINES
            .iter()
            .zip(sujet.preferences.coupes_voisines)
            .filter_map(|(&d, active)| active.then_some(d))
            .collect();
        let commune_courante = lieu
            .and_then(|l| l.rsplit('–').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let mut donnees = DonneesPdf {
            lieu: lieu.map(ToOwned::to_owned),
            voie: photo.voie.map(ToOwned::to_owned),
            date_edition: date_du_jour(),
            date_photo: photo.date.and_then(formater_date_iso),
            photo_id: photo.id.to_owned(),
            lien_photo: lien_photo(photo.id),
            position: photo.position,
            cap_deg: photo.cap,
            hauteur_camera: sujet.hauteur_camera,
            zone_m: sujet.preferences.zone,
            coupes_voisines,
            source_terrain,
            cle_travers,
            scene_travers,
            taille_scene,
            graphique_long,
            largeur_long: largeur,
            resultats: legende::resultats(sujet),
            vignette_photo: None,
            carte_situation: None,
        };
        let dialogue = dialogue_enregistrer(
            &nom_propose(&titre_du_lieu(lieu), "pdf"),
            "Document PDF",
            &["pdf"],
            fichier_image::dossier().ok(),
            fenetre,
        );
        let client = Arc::clone(client);
        let url_image = photo.url_image.map(ToOwned::to_owned);
        let equirectangulaire = photo.equirectangulaire;
        self.message = None;
        self.tache = Some(Tache::lancer(contexte, move || {
            enregistrer_sous(dialogue, "pdf", || {
                donnees.vignette_photo = copie_vignette
                    .and_then(|copie| {
                        copie
                            .lire_rgb8()
                            .ok()
                            .and_then(|(w, h, rgb)| encoder_rgb_jpeg(w, h, &rgb))
                    })
                    .or_else(|| {
                        preparer_photo_pdf(&client, url_image.as_deref(), equirectangulaire)
                    });
                if let Some(position) = donnees.position {
                    donnees.carte_situation = Some(preparer_carte_pdf(
                        &client,
                        position,
                        donnees.cap_deg,
                        commune_courante.as_deref(),
                    ));
                }
                encoder_pdf(&donnees)
            })
        }));
    }
}

/// Profil en long du PDF.
fn composer_long_du_pdf(
    sujet: &Sujet,
    largeur: f32,
    mesurer: Mesure<'_>,
) -> Option<en_long::Graphique> {
    // Composé au ratio de la boîte PDF basse gauche (~4,9:1).
    let place = en_long::hauteur_minimale(sujet, largeur, mesurer)?.max(155.0);
    en_long::composer(sujet, largeur, place, mesurer)
}

/// Données nécessaires au lancement d'un export PDF du profil.
pub struct DemandePdf<'a> {
    pub sujet: &'a Sujet<'a>,
    pub photo: &'a PhotoDuProfil<'a>,
    pub lieu: Option<&'a str>,
    pub copie_vignette: Option<CopieVignette>,
}

/// Transforme une date ISO `AAAA-MM-JJ…` en `JJ/MM/AAAA`.
fn formater_date_iso(iso: &str) -> Option<String> {
    let base = iso.get(..10)?;
    let mut parties = base.split('-');
    let annee = parties.next()?;
    let mois = parties.next()?;
    let jour = parties.next()?;
    if annee.len() == 4 && mois.len() == 2 && jour.len() == 2 {
        Some(format!("{jour}/{mois}/{annee}"))
    } else {
        None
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
    let mut dialogue = match fenetre {
        Some(f) => dialogue_fichier(f),
        None => FileDialog::new(),
    }
    .set_title("Enregistrer le profil")
    .set_file_name(nom)
    .add_filter(libelle_filtre, extensions);
    if let Some(dossier) = dossier {
        dialogue = dialogue.set_directory(dossier);
    }
    dialogue
}

/// Date du jour en `JJ/MM/AAAA`.
fn date_du_jour() -> String {
    let [annee, mois, jour, ..] = horloge::maintenant();
    format!("{jour:02}/{mois:02}/{annee:04}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profil::essais::{Cas, largeur_approchee};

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
    fn le_profil_en_long_du_pdf_reste_quand_les_noms_de_reperes_s_etagent() {
        let cas = Cas::en_remblai();
        let mut sujet = cas.sujet();
        let mut profil = sujet.profil.clone();
        let mut long = profil.en_long.clone().expect("profil en long");
        long.reperes = vec![
            coeur::profil::Repere {
                distance: 0.0,
                genre: coeur::profil::GenreRepere::Carrefour,
                voie: None,
                voies: vec!["Chemin rural du Moulin".to_owned()],
            };
            5
        ];
        profil.en_long = Some(long);
        sujet.profil = &profil;
        assert!(en_long::composer(&sujet, 760.0, 155.0, &largeur_approchee).is_none());
        assert!(composer_long_du_pdf(&sujet, 760.0, &largeur_approchee).is_some());
    }

    #[test]
    fn le_lien_photo_pointe_vers_l_uuid_entier() {
        assert_eq!(
            lien_photo(UUID),
            format!("https://api.panoramax.xyz/#focus=pic&pic={UUID}")
        );
    }
}
