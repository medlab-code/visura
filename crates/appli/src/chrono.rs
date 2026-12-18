// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Chronomètre facultatif (variable d'environnement `VISURA_CHRONO`) : images par seconde, temps de calcul par image et
//! durée de la carte sur les dernières secondes, et enregistrement d'une ligne par image dans un fichier CSV pour
//! l'analyser après coup. Logique pure ; l'horloge, le dossier et l'affichage sont dans `main.rs`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Durée des mesures gardées : valeur de départ, à ajuster à l'essai.
const FENETRE: Duration = Duration::from_secs(2);
/// Délai entre deux vidages du fichier sur le disque : valeur de départ, à ajuster à l'essai.
const DELAI_VIDAGE: Duration = Duration::from_secs(1);
/// Longueur au plus du chemin affiché à l'écran (le début est abrégé en « … »).
const LONGUEUR_CHEMIN_AFFICHE: usize = 48;
const EN_TETE_CSV: &str = "t_s;intervalle_ms;calcul_ms;carte_ms;cache_carte;photo;animation";

/// Une image mesurée.
struct Image {
    instant: Instant,
    /// Temps réel écoulé depuis l'image précédente, en millisecondes (absent pour la première).
    intervalle_ms: Option<f32>,
    /// Durée de calcul de l'image précédente en secondes (`cpu_usage` d'eframe), si connue.
    calcul_s: Option<f32>,
    /// Durée de l'affichage de la carte en secondes, si elle est affichée.
    carte_s: Option<f32>,
}

/// Ce que `main.rs` sait d'une image à la fin de son dessin.
pub struct FinImage {
    pub carte_s: Option<f32>,
    /// Vrai si la carte a réutilisé ses couches en cache, faux si elle les a reconstruites ; `None` sans carte.
    pub cache_carte: Option<bool>,
    /// Numéro d'ouverture de la photo affichée (0 sans photo).
    pub photo: u64,
    /// Vrai si la vue de la photo est en mouvement.
    pub animation: bool,
}

pub struct Chrono {
    debut: Instant,
    mesures: VecDeque<Image>,
    enregistrement: Option<Enregistrement>,
}

impl Default for Chrono {
    /// Chronomètre sans enregistrement.
    fn default() -> Self {
        Self {
            debut: Instant::now(),
            mesures: VecDeque::new(),
            enregistrement: None,
        }
    }
}

impl Chrono {
    /// Chronomètre qui enregistre dans un nouveau fichier de `dossier` ; sans enregistrement si le fichier n'est pas créable.
    pub fn enregistrant_dans(dossier: &Path) -> Self {
        Self {
            enregistrement: Enregistrement::creer(dossier),
            ..Self::default()
        }
    }

    /// Note une image dessinée à l'instant `maintenant`, avec la durée de calcul de l'image précédente.
    pub fn ajouter(&mut self, maintenant: Instant, calcul_s: Option<f32>) {
        let intervalle_ms = self.mesures.back().map(|precedente| {
            maintenant
                .saturating_duration_since(precedente.instant)
                .as_secs_f32()
                * 1000.0
        });
        self.mesures.push_back(Image {
            instant: maintenant,
            intervalle_ms,
            calcul_s,
            carte_s: None,
        });
        while self
            .mesures
            .front()
            .is_some_and(|image| maintenant.saturating_duration_since(image.instant) > FENETRE)
        {
            self.mesures.pop_front();
        }
    }

    /// Complète la dernière image notée et l'enregistre.
    pub fn terminer(&mut self, fin: &FinImage) {
        let Some(image) = self.mesures.back_mut() else {
            return;
        };
        image.carte_s = fin.carte_s;
        if let Some(enregistrement) = &mut self.enregistrement {
            let ligne = ligne_csv(
                image.instant.saturating_duration_since(self.debut),
                image,
                fin,
            );
            enregistrement.ecrire(&ligne, image.instant);
        }
    }

    /// Images par seconde sur la fenêtre (intervalle entre la première et la dernière image).
    fn images_par_seconde(&self) -> Option<f32> {
        let premiere = self.mesures.front()?.instant;
        let derniere = self.mesures.back()?.instant;
        let duree = derniere.saturating_duration_since(premiere).as_secs_f32();
        (duree > 0.0).then(|| (self.mesures.len() - 1) as f32 / duree)
    }

    /// Moyenne et maximum du calcul par image, en millisecondes.
    fn calcul_ms(&self) -> Option<(f32, f32)> {
        let durees: Vec<f32> = self.mesures.iter().filter_map(|i| i.calcul_s).collect();
        if durees.is_empty() {
            return None;
        }
        let moyenne = durees.iter().sum::<f32>() / durees.len() as f32;
        let maximum = durees.iter().copied().fold(0.0, f32::max);
        Some((moyenne * 1000.0, maximum * 1000.0))
    }

    /// Moyenne de la durée d'affichage de la carte, en millisecondes.
    fn carte_ms(&self) -> Option<f32> {
        let durees: Vec<f32> = self.mesures.iter().filter_map(|i| i.carte_s).collect();
        (!durees.is_empty()).then(|| durees.iter().sum::<f32>() / durees.len() as f32 * 1000.0)
    }

    /// Texte affiché, par exemple « 58 i/s · 4,2 ms (max 11,0) · carte 0,6 ms », puis le chemin du fichier enregistré.
    pub fn texte(&self) -> String {
        let images = self
            .images_par_seconde()
            .map_or("– i/s".to_owned(), |i| format!("{i:.0} i/s"));
        let calcul = self
            .calcul_ms()
            .map_or("– ms".to_owned(), |(moyenne, maximum)| {
                format!("{moyenne:.1} ms (max {maximum:.1})")
            });
        let carte = self
            .carte_ms()
            .map_or("carte – ms".to_owned(), |ms| format!("carte {ms:.1} ms"));
        let mut texte = format!("{images} · {calcul} · {carte}").replace('.', ",");
        if let Some(enregistrement) = &self.enregistrement {
            texte.push('\n');
            texte.push_str(&chemin_abrege(
                &enregistrement.chemin.to_string_lossy(),
                LONGUEUR_CHEMIN_AFFICHE,
            ));
        }
        texte
    }
}

/// Fichier CSV d'une ligne par image, écrit par un tampon vidé environ chaque seconde (et à la fermeture, par le
/// `Drop` du tampon). Une erreur d'écriture arrête l'enregistrement sans gêner l'application.
struct Enregistrement {
    chemin: PathBuf,
    /// `None` après une erreur d'écriture.
    fichier: Option<BufWriter<File>>,
    dernier_vidage: Option<Instant>,
}

impl Enregistrement {
    fn creer(dossier: &Path) -> Option<Self> {
        let maintenant = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        let chemin = dossier.join(nom_fichier(maintenant));
        let mut fichier = BufWriter::new(File::create(&chemin).ok()?);
        writeln!(fichier, "{EN_TETE_CSV}").ok()?;
        Some(Self {
            chemin,
            fichier: Some(fichier),
            dernier_vidage: None,
        })
    }

    fn ecrire(&mut self, ligne: &str, maintenant: Instant) {
        let Some(fichier) = &mut self.fichier else {
            return;
        };
        let a_vider = self
            .dernier_vidage
            .is_none_or(|vidage| maintenant.saturating_duration_since(vidage) >= DELAI_VIDAGE);
        let resultat = writeln!(fichier, "{ligne}")
            .and_then(|()| if a_vider { fichier.flush() } else { Ok(()) });
        if resultat.is_err() {
            self.fichier = None;
        } else if a_vider {
            self.dernier_vidage = Some(maintenant);
        }
    }
}

/// Ligne CSV d'une image : voir [`EN_TETE_CSV`]. Point décimal ; champ vide quand la valeur est inconnue.
fn ligne_csv(depuis_le_lancement: Duration, image: &Image, fin: &FinImage) -> String {
    let nombre = |valeur: Option<f32>| valeur.map_or(String::new(), |v| format!("{v:.3}"));
    let drapeau = |vrai: bool| u8::from(vrai).to_string();
    [
        format!("{:.3}", depuis_le_lancement.as_secs_f32()),
        nombre(image.intervalle_ms),
        nombre(image.calcul_s.map(|s| s * 1000.0)),
        nombre(fin.carte_s.map(|s| s * 1000.0)),
        fin.cache_carte.map_or(String::new(), drapeau),
        fin.photo.to_string(),
        drapeau(fin.animation),
    ]
    .join(";")
}

/// Nom du fichier, `chrono-AAAAMMJJ-HHMMSS.csv`, à l'heure UTC de `secondes_unix`.
fn nom_fichier(secondes_unix: u64) -> String {
    let jours = (secondes_unix / 86_400) as i64;
    let reste = secondes_unix % 86_400;
    // Jour du calendrier grégorien depuis le nombre de jours écoulés depuis 1970 (algorithme de H. Hinnant).
    let z = jours + 719_468;
    let ere = z.div_euclid(146_097);
    let jour_de_l_ere = z.rem_euclid(146_097);
    let annee_de_l_ere = (jour_de_l_ere - jour_de_l_ere / 1460 + jour_de_l_ere / 36_524
        - jour_de_l_ere / 146_096)
        / 365;
    let jour_de_l_annee =
        jour_de_l_ere - (365 * annee_de_l_ere + annee_de_l_ere / 4 - annee_de_l_ere / 100);
    let mois_decale = (5 * jour_de_l_annee + 2) / 153;
    let jour = jour_de_l_annee - (153 * mois_decale + 2) / 5 + 1;
    let mois = if mois_decale < 10 {
        mois_decale + 3
    } else {
        mois_decale - 9
    };
    let annee = annee_de_l_ere + ere * 400 + i64::from(mois <= 2);
    format!(
        "chrono-{annee:04}{mois:02}{jour:02}-{:02}{:02}{:02}.csv",
        reste / 3600,
        reste % 3600 / 60,
        reste % 60
    )
}

/// `chemin` raccourci à `longueur` caractères au plus, en gardant la fin et en le faisant précéder de « … ».
fn chemin_abrege(chemin: &str, longueur: usize) -> String {
    let nombre = chemin.chars().count();
    if nombre <= longueur {
        return chemin.to_owned();
    }
    let fin: String = chemin.chars().skip(nombre - (longueur - 1)).collect();
    format!("…{fin}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sans_mesure_le_texte_est_vide_de_valeurs() {
        assert_eq!(Chrono::default().texte(), "– i/s · – ms · carte – ms");
    }

    #[test]
    fn le_texte_donne_images_par_seconde_moyenne_et_maximum() {
        let debut = Instant::now();
        let mut chrono = Chrono::default();
        // 61 images espacées de 1/60 s : 60 i/s ; calculs de 2 ms et 10 ms en alternance (31 de 2 ms, 30 de 10 ms : moyenne 5,9, max 10).
        for i in 0..=60u32 {
            let calcul = if i % 2 == 0 { 0.002 } else { 0.010 };
            chrono.ajouter(
                debut + Duration::from_secs_f32(i as f32 / 60.0),
                Some(calcul),
            );
        }
        assert_eq!(chrono.texte(), "60 i/s · 5,9 ms (max 10,0) · carte – ms");
    }

    #[test]
    fn les_mesures_de_plus_de_deux_secondes_sont_oubliees() {
        let debut = Instant::now();
        let mut chrono = Chrono::default();
        chrono.ajouter(debut, Some(0.5));
        chrono.ajouter(debut + Duration::from_secs(3), Some(0.001));
        chrono.ajouter(debut + Duration::from_secs(4), Some(0.003));
        assert_eq!(chrono.mesures.len(), 2);
        assert_eq!(chrono.texte(), "1 i/s · 2,0 ms (max 3,0) · carte – ms");
    }

    fn fin(carte_s: Option<f32>) -> FinImage {
        FinImage {
            carte_s,
            cache_carte: Some(true),
            photo: 7,
            animation: true,
        }
    }

    #[test]
    fn la_moyenne_de_la_carte_est_affichee() {
        let debut = Instant::now();
        let mut chrono = Chrono::default();
        for (i, carte) in [0.001, 0.003].into_iter().enumerate() {
            chrono.ajouter(debut + Duration::from_millis(16 * i as u64), Some(0.002));
            chrono.terminer(&fin(Some(carte)));
        }
        assert!(
            chrono.texte().ends_with("carte 2,0 ms"),
            "{}",
            chrono.texte()
        );
    }

    #[test]
    fn la_ligne_csv_suit_l_en_tete() {
        let debut = Instant::now();
        let mut chrono = Chrono::default();
        chrono.ajouter(debut, Some(0.004));
        chrono.ajouter(debut + Duration::from_millis(20), None);
        let image = chrono.mesures.back().expect("image");
        let ligne = ligne_csv(Duration::from_millis(1500), image, &fin(Some(0.0006)));
        assert_eq!(ligne, "1.500;20.000;;0.600;1;7;1");
        assert_eq!(ligne.split(';').count(), EN_TETE_CSV.split(';').count());
    }

    #[test]
    fn la_premiere_ligne_et_l_absence_de_carte_laissent_des_champs_vides() {
        let mut chrono = Chrono::default();
        chrono.ajouter(Instant::now(), Some(0.002));
        let image = chrono.mesures.back().expect("image");
        let sans_carte = FinImage {
            carte_s: None,
            cache_carte: None,
            photo: 0,
            animation: false,
        };
        assert_eq!(
            ligne_csv(Duration::ZERO, image, &sans_carte),
            "0.000;;2.000;;;0;0"
        );
    }

    #[test]
    fn le_nom_du_fichier_donne_la_date_et_l_heure_utc() {
        assert_eq!(nom_fichier(0), "chrono-19700101-000000.csv");
        // 2026-12-18 13:45:09 UTC.
        assert_eq!(nom_fichier(1_797_601_509), "chrono-20261218-134509.csv");
        // Jour bissextile.
        assert_eq!(nom_fichier(1_709_210_096), "chrono-20240229-123456.csv");
    }

    #[test]
    fn un_chemin_long_est_abrege_par_le_debut() {
        assert_eq!(chemin_abrege("/a/b.csv", 20), "/a/b.csv");
        assert_eq!(chemin_abrege("/aaaa/bbbb/c.csv", 8), "…b/c.csv");
    }

    #[test]
    fn l_enregistrement_ecrit_l_en_tete_et_les_lignes() {
        let dossier = std::env::temp_dir().join(format!("visura-chrono-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).expect("dossier");
        let debut = Instant::now();
        {
            let mut chrono = Chrono::enregistrant_dans(&dossier);
            chrono.ajouter(debut, None);
            chrono.terminer(&fin(Some(0.001)));
            chrono.ajouter(debut + Duration::from_millis(16), Some(0.002));
            chrono.terminer(&fin(Some(0.001)));
        }
        let fichier = std::fs::read_dir(&dossier)
            .expect("lecture")
            .next()
            .expect("un fichier")
            .expect("entrée")
            .path();
        let contenu = std::fs::read_to_string(&fichier).expect("lecture");
        let lignes: Vec<&str> = contenu.lines().collect();
        assert_eq!(lignes.len(), 3);
        assert_eq!(lignes[0], EN_TETE_CSV);
        std::fs::remove_dir_all(&dossier).ok();
    }
}
