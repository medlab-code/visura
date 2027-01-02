// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Chronomètre facultatif (variable d'environnement `VISURA_CHRONO`) : images par seconde, temps de calcul par image et
//! durée de la carte sur les dernières secondes, et enregistrement d'une ligne par image dans un fichier CSV pour
//! l'analyser après coup ; à côté, un second fichier donne la durée de chaque téléchargement Panoramax. Logique pure ; l'horloge, le dossier et l'affichage sont dans `main.rs`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use services::Telechargement;

use crate::horloge::date_heure_utc;

/// Durée des mesures gardées : valeur de départ, à ajuster à l'essai.
const FENETRE: Duration = Duration::from_secs(2);
/// Délai entre deux vidages du fichier sur le disque : valeur de départ, à ajuster à l'essai.
const DELAI_VIDAGE: Duration = Duration::from_secs(1);
/// Longueur au plus du chemin affiché à l'écran (le début est abrégé en « … »).
const LONGUEUR_CHEMIN_AFFICHE: usize = 48;
const EN_TETE_CSV: &str = "t_s;intervalle_ms;calcul_ms;carte_ms;cache_carte;photo;animation;attente_sd_ms;attente_hd_ms;prechargee;dessus_premiere_ms;dessus_terrain_ms;dessus_hd_ms;dessus_rendu_ms;dessus_px";

const EN_TETE_TELECHARGEMENTS: &str = "t_s;attente_ms;duree_ms;octets;erreur;url";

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
    /// Vrai quand l'image SD de la photo affichée est montrée (ni en chargement, ni en erreur).
    pub sd_affichee: bool,
    /// Vrai tant que des tuiles HD visibles manquent à la photo affichée.
    pub hd_en_cours: bool,
}

/// Événements d'ouverture de photo à écrire sur une image ; champs vides sinon.
#[derive(Default, Debug, PartialEq)]
struct Evenements {
    attente_sd_ms: Option<f32>,
    attente_hd_ms: Option<f32>,
    /// 1 : déjà prête, 0 : en cours de chargement, 2 : à demander.
    prechargee: Option<u8>,
    dessus: MesuresDessus,
    rendu_gpu: Option<RenduGpu>,
}

/// Mesures de la vue du dessus, en millisecondes depuis son départ (voir [`SuiviDessus`]).
#[derive(Default, Debug, PartialEq)]
struct MesuresDessus {
    /// Premier rendu fait pour la photo.
    premiere_ms: Option<f32>,
    /// Terrain lu : succès, échec, ou trouvé dans le cache.
    terrain_ms: Option<f32>,
    /// Premier rendu fait alors que toutes les tuiles du sol demandées étaient présentes.
    hd_ms: Option<f32>,
}

/// Durée d'un rendu de la vue du dessus sur la carte graphique, et taille de sa cible en pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RenduGpu {
    ms: f32,
    px: [u32; 2],
}

/// Suivi d'une ouverture de photo : demande, puis première image avec la SD, puis avec toute la HD visible.
/// Une nouvelle demande abandonne la précédente ; chaque mesure n'est rendue qu'une fois.
#[derive(Default)]
struct Suivi {
    /// Instant de la demande, tant que la photo n'est pas ouverte.
    demande: Option<Instant>,
    ouverte: Option<Ouverture>,
}

struct Ouverture {
    generation: u64,
    depuis: Instant,
    sd_ecrite: bool,
    /// Vrai dès qu'on a vu des tuiles HD manquer après la SD : sans HD à attendre, rien n'est mesuré.
    hd_vue_en_cours: bool,
}

impl Suivi {
    fn demander(&mut self, maintenant: Instant) {
        self.demande = Some(maintenant);
        self.ouverte = None;
    }

    /// La photo demandée est ouverte sous le numéro `generation`.
    fn ouvrir(&mut self, generation: u64) {
        self.ouverte = self.demande.take().map(|depuis| Ouverture {
            generation,
            depuis,
            sd_ecrite: false,
            hd_vue_en_cours: false,
        });
    }

    /// Mesures à écrire pour l'image `maintenant`, où la photo de numéro `generation` est affichée.
    fn observer(&mut self, maintenant: Instant, generation: u64, fin: &FinImage) -> Evenements {
        let mut evenements = Evenements::default();
        let Some(ouverture) = self.ouverte.as_mut().filter(|o| o.generation == generation) else {
            return evenements;
        };
        let attente_ms = || {
            maintenant
                .saturating_duration_since(ouverture.depuis)
                .as_secs_f32()
                * 1000.0
        };
        if !ouverture.sd_ecrite && fin.sd_affichee {
            ouverture.sd_ecrite = true;
            evenements.attente_sd_ms = Some(attente_ms());
        }
        if ouverture.sd_ecrite && fin.hd_en_cours {
            ouverture.hd_vue_en_cours = true;
        } else if ouverture.hd_vue_en_cours && !fin.hd_en_cours {
            evenements.attente_hd_ms = Some(attente_ms());
            self.ouverte = None;
        }
        evenements
    }
}

/// Suivi de la vue du dessus depuis son départ (allumage, ou nouvelle photo vue allumée). Un nouveau départ abandonne le
/// précédent ; chaque mesure n'est rendue qu'une fois.
#[derive(Default)]
struct SuiviDessus {
    depart: Option<Instant>,
    terrain_ecrit: bool,
    premiere_ecrite: bool,
    hd_ecrite: bool,
}

impl SuiviDessus {
    fn partir(&mut self, maintenant: Instant) {
        *self = Self {
            depart: Some(maintenant),
            ..Self::default()
        };
    }

    fn arreter(&mut self) {
        *self = Self::default();
    }

    fn depuis_le_depart_ms(&self, maintenant: Instant) -> Option<f32> {
        let depart = self.depart?;
        Some(maintenant.saturating_duration_since(depart).as_secs_f32() * 1000.0)
    }

    /// Le terrain est lu (ou a échoué) à l'instant `maintenant`.
    fn terrain_lu(&mut self, maintenant: Instant) -> Option<f32> {
        if self.terrain_ecrit {
            return None;
        }
        let ms = self.depuis_le_depart_ms(maintenant)?;
        self.terrain_ecrit = true;
        Some(ms)
    }

    /// Un rendu est fait à l'instant `maintenant` ; `sol_complet` : toutes les tuiles du sol demandées sont présentes.
    fn rendu_fait(&mut self, maintenant: Instant, sol_complet: bool) -> MesuresDessus {
        let mut mesures = MesuresDessus::default();
        let Some(ms) = self.depuis_le_depart_ms(maintenant) else {
            return mesures;
        };
        if !self.premiere_ecrite {
            self.premiere_ecrite = true;
            mesures.premiere_ms = Some(ms);
        }
        if sol_complet && !self.hd_ecrite {
            self.hd_ecrite = true;
            mesures.hd_ms = Some(ms);
        }
        mesures
    }
}

pub struct Chrono {
    debut: Instant,
    mesures: VecDeque<Image>,
    enregistrement: Option<Enregistrement>,
    suivi: Suivi,
    /// Précharge (voir `demander_ouverture`) de la demande faite pendant l'image en cours, à écrire sur sa ligne.
    prechargee: Option<u8>,
    suivi_dessus: SuiviDessus,
    /// Mesures de la vue du dessus faites pendant l'image en cours, à écrire sur sa ligne.
    mesures_dessus: MesuresDessus,
    /// Rendus terminés sur la carte graphique, pas encore écrits : le rappel de la carte arrive après l'image du rendu.
    rendus_gpu: Arc<Mutex<VecDeque<RenduGpu>>>,
}

impl Default for Chrono {
    /// Chronomètre sans enregistrement.
    fn default() -> Self {
        Self {
            debut: Instant::now(),
            mesures: VecDeque::new(),
            enregistrement: None,
            suivi: Suivi::default(),
            prechargee: None,
            suivi_dessus: SuiviDessus::default(),
            mesures_dessus: MesuresDessus::default(),
            rendus_gpu: Arc::default(),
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

    /// Ce qui écrit une ligne par téléchargement Panoramax, avec la même origine des temps, dans un fichier voisin de
    /// celui des images (`….telechargements.csv`) ; `None` sans enregistrement. Sans tampon : si l'application se ferme
    /// pendant un blocage, les dernières lignes sont déjà écrites.
    pub fn journal_des_telechargements(
        &self,
    ) -> Option<impl Fn(&Telechargement<'_>) + Send + Sync + 'static> {
        let images = &self.enregistrement.as_ref()?.chemin;
        let mut fichier = File::create(images.with_extension("telechargements.csv")).ok()?;
        writeln!(fichier, "{EN_TETE_TELECHARGEMENTS}").ok()?;
        let (debut, fichier) = (self.debut, Mutex::new(fichier));
        Some(move |telechargement: &Telechargement<'_>| {
            let ligne = ligne_de_telechargement(debut, telechargement);
            let mut fichier = fichier.lock().unwrap_or_else(PoisonError::into_inner);
            // Une mesure perdue ne doit pas gêner l'application.
            let _ = fichier.write_all(ligne.as_bytes());
        })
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

    /// Note, pendant l'image en cours, la demande d'ouverture d'une photo. `prechargee` : 0 en cours de
    /// chargement, 1 déjà prête, 2 à demander.
    pub fn demander_ouverture(&mut self, prechargee: u8) {
        if let Some(image) = self.mesures.back() {
            self.suivi.demander(image.instant);
            self.prechargee = Some(prechargee);
        }
    }

    /// La photo demandée est ouverte sous le numéro `generation`.
    pub fn photo_ouverte(&mut self, generation: u64) {
        self.suivi.ouvrir(generation);
    }

    /// Départ des mesures de la vue du dessus : elle vient d'être allumée, ou une nouvelle photo s'ouvre vue allumée.
    pub fn dessus_depart(&mut self) {
        if let Some(image) = self.mesures.back() {
            self.suivi_dessus.partir(image.instant);
        }
    }

    /// La vue du dessus est éteinte : plus rien n'est mesuré.
    pub fn dessus_arret(&mut self) {
        self.suivi_dessus.arreter();
    }

    /// Le terrain de la photo est lu (succès, échec, ou trouvé dans le cache) ; à signaler à chaque image tant qu'il l'est.
    pub fn dessus_terrain(&mut self) {
        let Some(image) = self.mesures.back() else {
            return;
        };
        if let Some(ms) = self.suivi_dessus.terrain_lu(image.instant) {
            self.mesures_dessus.terrain_ms = Some(ms);
        }
    }

    /// Un rendu de la vue du dessus vient d'être soumis à la carte graphique, sur une cible de `px` pixels (largeur,
    /// hauteur) ; `sol_complet` : toutes les tuiles du sol demandées sont présentes. Retourne le rappel à donner à
    /// `queue.on_submitted_work_done` : il note la durée depuis cet appel, écrite sur la première ligne suivant son arrivée.
    pub fn dessus_rendu(
        &mut self,
        px: [u32; 2],
        sol_complet: bool,
    ) -> impl FnOnce() + Send + 'static {
        if let Some(image) = self.mesures.back() {
            let mesures = self.suivi_dessus.rendu_fait(image.instant, sol_complet);
            self.mesures_dessus.premiere_ms = mesures.premiere_ms;
            self.mesures_dessus.hd_ms = mesures.hd_ms;
        }
        let (soumis, rendus) = (Instant::now(), Arc::clone(&self.rendus_gpu));
        move || {
            let ms = soumis.elapsed().as_secs_f32() * 1000.0;
            rendus
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(RenduGpu { ms, px });
        }
    }

    /// Complète la dernière image notée et l'enregistre.
    pub fn terminer(&mut self, fin: &FinImage) {
        let Some(image) = self.mesures.back_mut() else {
            return;
        };
        image.carte_s = fin.carte_s;
        let mut evenements = self.suivi.observer(image.instant, fin.photo, fin);
        evenements.prechargee = self.prechargee.take();
        evenements.dessus = std::mem::take(&mut self.mesures_dessus);
        evenements.rendu_gpu = {
            let mut file = self
                .rendus_gpu
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut dernier = None;
            while let Some(r) = file.pop_front() {
                dernier = Some(r);
            }
            dernier
        };
        if let Some(enregistrement) = &mut self.enregistrement {
            let ligne = ligne_csv(
                image.instant.saturating_duration_since(self.debut),
                image,
                fin,
                &evenements,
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
fn ligne_csv(
    depuis_le_lancement: Duration,
    image: &Image,
    fin: &FinImage,
    evenements: &Evenements,
) -> String {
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
        nombre(evenements.attente_sd_ms),
        nombre(evenements.attente_hd_ms),
        evenements
            .prechargee
            .map_or(String::new(), |p| p.to_string()),
        nombre(evenements.dessus.premiere_ms),
        nombre(evenements.dessus.terrain_ms),
        nombre(evenements.dessus.hd_ms),
        nombre(evenements.rendu_gpu.map(|r| r.ms)),
        evenements
            .rendu_gpu
            .map_or(String::new(), |r| format!("{}x{}", r.px[0], r.px[1])),
    ]
    .join(";")
}

/// Ligne de [`EN_TETE_TELECHARGEMENTS`], fin de ligne comprise ; `debut` : début du chronomètre.
fn ligne_de_telechargement(debut: Instant, telechargement: &Telechargement<'_>) -> String {
    let (octets, erreur) = match telechargement.resultat {
        Ok(octets) => (octets, String::new()),
        Err(erreur) => (0, erreur.replace([';', '\n'], ",")),
    };
    format!(
        "{:.3};{:.0};{:.0};{octets};{erreur};{}\n",
        telechargement
            .debut
            .saturating_duration_since(debut)
            .as_secs_f32(),
        telechargement.attente.as_secs_f32() * 1000.0,
        telechargement.duree.as_secs_f32() * 1000.0,
        telechargement.url,
    )
}

/// Nom du fichier, `chrono-AAAAMMJJ-HHMMSS.csv`, à l'heure UTC de `secondes_unix`.
fn nom_fichier(secondes_unix: u64) -> String {
    let [annee, mois, jour, heure, minute, seconde] = date_heure_utc(secondes_unix);
    format!("chrono-{annee:04}{mois:02}{jour:02}-{heure:02}{minute:02}{seconde:02}.csv")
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
            sd_affichee: false,
            hd_en_cours: false,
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
        let evenements = Evenements {
            attente_sd_ms: Some(120.0),
            attente_hd_ms: None,
            prechargee: Some(2),
            ..Evenements::default()
        };
        let ligne = ligne_csv(
            Duration::from_millis(1500),
            image,
            &fin(Some(0.0006)),
            &evenements,
        );
        assert_eq!(ligne, "1.500;20.000;;0.600;1;7;1;120.000;;2;;;;;");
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
            sd_affichee: false,
            hd_en_cours: false,
        };
        assert_eq!(
            ligne_csv(Duration::ZERO, image, &sans_carte, &Evenements::default()),
            "0.000;;2.000;;;0;0;;;;;;;;"
        );
    }

    fn etat(sd_affichee: bool, hd_en_cours: bool) -> FinImage {
        FinImage {
            sd_affichee,
            hd_en_cours,
            ..fin(None)
        }
    }

    fn apres(debut: Instant, ms: u64) -> Instant {
        debut + Duration::from_millis(ms)
    }

    #[test]
    fn le_suivi_mesure_la_sd_puis_la_hd_une_seule_fois() {
        let debut = Instant::now();
        let mut suivi = Suivi::default();
        suivi.demander(debut);
        suivi.ouvrir(3);
        let attente = suivi.observer(apres(debut, 10), 3, &etat(false, false));
        assert_eq!(attente, Evenements::default());
        let sd = suivi.observer(apres(debut, 100), 3, &etat(true, true));
        assert_eq!(sd.attente_sd_ms, Some(100.0));
        assert_eq!(sd.attente_hd_ms, None);
        assert_eq!(
            suivi.observer(apres(debut, 150), 3, &etat(true, true)),
            Evenements::default()
        );
        let hd = suivi.observer(apres(debut, 400), 3, &etat(true, false));
        assert_eq!(hd.attente_sd_ms, None);
        assert_eq!(hd.attente_hd_ms, Some(400.0));
        assert_eq!(
            suivi.observer(apres(debut, 500), 3, &etat(true, false)),
            Evenements::default()
        );
    }

    #[test]
    fn sans_hd_a_attendre_seule_la_sd_est_mesuree() {
        let debut = Instant::now();
        let mut suivi = Suivi::default();
        suivi.demander(debut);
        suivi.ouvrir(1);
        let sd = suivi.observer(apres(debut, 50), 1, &etat(true, false));
        assert_eq!(sd.attente_sd_ms, Some(50.0));
        assert_eq!(
            suivi.observer(apres(debut, 80), 1, &etat(true, false)),
            Evenements::default()
        );
    }

    #[test]
    fn une_demande_remplacee_est_abandonnee() {
        let debut = Instant::now();
        let mut suivi = Suivi::default();
        suivi.demander(debut);
        suivi.demander(apres(debut, 30));
        suivi.ouvrir(2);
        let sd = suivi.observer(apres(debut, 100), 2, &etat(true, false));
        assert_eq!(sd.attente_sd_ms, Some(70.0));
        // Une demande en cours retire le suivi de la photo précédente.
        suivi.demander(apres(debut, 200));
        assert_eq!(
            suivi.observer(apres(debut, 210), 2, &etat(true, true)),
            Evenements::default()
        );
    }

    #[test]
    fn une_autre_photo_affichee_n_est_pas_mesuree() {
        let debut = Instant::now();
        let mut suivi = Suivi::default();
        suivi.demander(debut);
        suivi.ouvrir(5);
        assert_eq!(
            suivi.observer(apres(debut, 10), 4, &etat(true, true)),
            Evenements::default()
        );
    }

    #[test]
    fn le_chrono_ecrit_la_precharge_sur_l_image_de_la_demande() {
        let debut = Instant::now();
        let mut chrono = Chrono::default();
        chrono.ajouter(debut, None);
        chrono.demander_ouverture(1);
        chrono.photo_ouverte(7);
        chrono.terminer(&etat(true, false));
        assert_eq!(chrono.prechargee, None);
        assert_eq!(
            chrono.suivi.ouverte.as_ref().map(|o| o.sd_ecrite),
            Some(true)
        );
    }

    #[test]
    fn la_ligne_csv_donne_les_mesures_de_la_vue_du_dessus() {
        let mut chrono = Chrono::default();
        chrono.ajouter(Instant::now(), None);
        let image = chrono.mesures.back().expect("image");
        let evenements = Evenements {
            dessus: MesuresDessus {
                premiere_ms: Some(30.0),
                terrain_ms: Some(10.0),
                hd_ms: Some(900.0),
            },
            rendu_gpu: Some(RenduGpu {
                ms: 2.5,
                px: [1092, 2048],
            }),
            ..Evenements::default()
        };
        let ligne = ligne_csv(Duration::ZERO, image, &fin(None), &evenements);
        assert!(
            ligne.ends_with(";;30.000;10.000;900.000;2.500;1092x2048"),
            "{ligne}"
        );
    }

    #[test]
    fn le_suivi_du_dessus_mesure_chaque_etape_une_seule_fois() {
        let debut = Instant::now();
        let mut suivi = SuiviDessus::default();
        // Sans départ, rien n'est mesuré.
        assert_eq!(suivi.terrain_lu(apres(debut, 5)), None);
        assert_eq!(
            suivi.rendu_fait(apres(debut, 5), true),
            MesuresDessus::default()
        );
        suivi.partir(debut);
        let premier = suivi.rendu_fait(apres(debut, 40), false);
        assert_eq!(premier.premiere_ms, Some(40.0));
        assert_eq!(premier.hd_ms, None);
        assert_eq!(suivi.terrain_lu(apres(debut, 60)), Some(60.0));
        assert_eq!(suivi.terrain_lu(apres(debut, 70)), None);
        let complet = suivi.rendu_fait(apres(debut, 500), true);
        assert_eq!(
            complet,
            MesuresDessus {
                premiere_ms: None,
                terrain_ms: None,
                hd_ms: Some(500.0)
            }
        );
        assert_eq!(
            suivi.rendu_fait(apres(debut, 600), true),
            MesuresDessus::default()
        );
    }

    #[test]
    fn un_nouveau_depart_du_dessus_abandonne_le_precedent() {
        let debut = Instant::now();
        let mut suivi = SuiviDessus::default();
        suivi.partir(debut);
        suivi.rendu_fait(apres(debut, 10), false);
        suivi.partir(apres(debut, 100));
        assert_eq!(suivi.terrain_lu(apres(debut, 130)), Some(30.0));
        assert_eq!(
            suivi.rendu_fait(apres(debut, 150), true),
            MesuresDessus {
                premiere_ms: Some(50.0),
                terrain_ms: None,
                hd_ms: Some(50.0)
            }
        );
        suivi.arreter();
        assert_eq!(
            suivi.rendu_fait(apres(debut, 200), true),
            MesuresDessus::default()
        );
    }

    #[test]
    fn le_chrono_ecrit_le_rendu_de_la_carte_sur_la_ligne_suivant_son_arrivee() {
        let debut = Instant::now();
        let mut chrono = Chrono::default();
        chrono.ajouter(debut, None);
        chrono.dessus_depart();
        chrono.dessus_terrain();
        let fini = chrono.dessus_rendu([1092, 2048], false);
        assert_eq!(chrono.mesures_dessus.premiere_ms, Some(0.0));
        assert_eq!(chrono.mesures_dessus.terrain_ms, Some(0.0));
        chrono.terminer(&fin(None));
        assert_eq!(chrono.mesures_dessus, MesuresDessus::default());
        assert!(chrono.rendus_gpu.lock().expect("verrou").is_empty());
        fini();
        let rendu = chrono.rendus_gpu.lock().expect("verrou").front().copied();
        assert_eq!(rendu.map(|r| r.px), Some([1092, 2048]));
    }

    #[test]
    fn chaque_telechargement_donne_une_ligne_ecrite_aussitot() {
        let dossier =
            std::env::temp_dir().join(format!("visura-test-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).expect("dossier");
        let chrono = Chrono::enregistrant_dans(&dossier);
        let journal = chrono.journal_des_telechargements().expect("journal");
        let mut telechargement = Telechargement {
            url: "https://exemple.fr/a.jpg",
            debut: chrono.debut + Duration::from_millis(1500),
            attente: Duration::from_millis(20),
            duree: Duration::from_millis(2700),
            resultat: Ok(1234),
        };
        journal(&telechargement);
        telechargement.resultat = Err("refus ; réessayez");
        journal(&telechargement);
        let chemin = chrono
            .enregistrement
            .as_ref()
            .expect("fichier")
            .chemin
            .clone();
        let texte = std::fs::read_to_string(chemin.with_extension("telechargements.csv"));
        assert_eq!(
            texte.expect("journal").lines().collect::<Vec<_>>(),
            [
                EN_TETE_TELECHARGEMENTS,
                "1.500;20;2700;1234;;https://exemple.fr/a.jpg",
                "1.500;20;2700;0;refus , réessayez;https://exemple.fr/a.jpg",
            ]
        );
        std::fs::remove_dir_all(&dossier).ok();
        assert!(Chrono::default().journal_des_telechargements().is_none());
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
