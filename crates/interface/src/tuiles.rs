// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Source de tuiles de la Géoplateforme de l'IGN : téléchargement en parallèle (dernière demande d'abord),
//! nouvelles tentatives, cache disque d'un fichier par tuile.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{Context, Vec2};
use geo::geodesie::EmpriseWgs84;
use reqwest::StatusCode;
use services::cache::{AGE_MAXIMAL_CACHE, ESPACE_LIBRE_MINIMAL_OCTETS};
use services::fichier::ecrire_atomique_sans_synchroniser;
use walkers::sources::Attribution;
use walkers::{SourceData, Stats, TileData, TileId, TiledSource};

use crate::tache::sans_panique;

/// Fils dédiés au cache disque (ne bloquent jamais sur le réseau) et au réseau HTTP.
const FILS_CACHE: usize = 2;
const FILS_RESEAU: usize = 8;
/// Taille maximale de la file d'attente réseau (les tuiles hors champ sont purgées) : une carte en plein écran.
const MAX_FILE_RESEAU: usize = 256;
/// Côté d'une tuile, en pixels.
const COTE_TUILE: u32 = 256;
/// Agrandissement d'une tuile à l'écran au-delà duquel le niveau plus fin est demandé : plus grande, elle paraît floue.
const AGRANDISSEMENT_MAX: f64 = 1.2;
/// Tuiles visibles au plus ; `walkers` n'en garde que 256 prêtes à dessiner, et les referait sans fin au-delà.
const TUILES_VISIBLES_MAX: f64 = 220.0;
/// Tuiles gardées en mémoire au plus.
const TUILES_EN_MEMOIRE: usize = 2000;
/// Délai avant de redemander une tuile en échec.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(5);
/// Délai avant de redemander une tuile que le service n'a pas (hors de sa couverture, à l'étranger par exemple).
const DELAI_TUILE_ABSENTE: Duration = Duration::from_secs(600);
/// Pauses avant les deuxième et troisième essais d'un téléchargement.
const PAUSES: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(800)];
/// Intervalle minimal entre deux mesures de l'espace libre.
const INTERVALLE_ESPACE: Duration = Duration::from_secs(60);

/// Tuile PNG 1×1 RGBA transparente (utilisée pour les tuiles vides ou hors zoom de surimpression).
const PNG_TRANSPARENT: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x60, 0x60, 0x60,
    0x00, 0x00, 0x00, 0x05, 0x00, 0x01, 0xa5, 0xf6, 0x45, 0x40, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn tuile_transparente() -> Arc<SourceData> {
    static DONNEES: OnceLock<Arc<SourceData>> = OnceLock::new();
    DONNEES
        .get_or_init(|| Arc::new(SourceData::Encoded(PNG_TRANSPARENT.to_vec().into())))
        .clone()
}

/// Couche WMTS de la Géoplateforme (jeu de tuiles « PM », Web Mercator).
#[derive(Clone, Copy)]
pub struct Couche {
    pub nom: &'static str,
    pub mime: &'static str,
    pub extension: &'static str,
    pub zoom_min: u8,
    pub zoom_max: u8,
    /// `true` pour les couches PNG transparentes empilées sur un fond.
    pub surimpression: bool,
    /// Emprise géographique couverte ; hors emprise, une tuile transparente est renvoyée sans réseau.
    pub emprise: Option<EmpriseWgs84>,
}

/// Côté, en points, donné aux tuiles d'une carte entre deux zooms entiers : partagé par la carte, qui le règle à chaque
/// image, et ses sources.
#[derive(Clone)]
pub struct CoteTuiles(Arc<AtomicU32>);

impl Default for CoteTuiles {
    fn default() -> Self {
        Self(Arc::new(AtomicU32::new(COTE_TUILE)))
    }
}

impl CoteTuiles {
    /// Choisit le côté pour que les tuiles d'une carte de `taille` points restent nettes au zoom et à l'échelle de
    /// l'écran.
    pub fn regler(&self, zoom: f64, pixels_par_point: f32, taille: Vec2) {
        let cote = cote_des_tuiles(zoom, f64::from(pixels_par_point), taille);
        self.0.store(cote, Ordering::Relaxed);
    }

    /// Côté réglé en dernier.
    pub fn cote(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

/// `walkers` prend les tuiles du zoom arrondi, sans tenir compte de l'échelle de l'écran ; des tuiles dites deux ou
/// quatre fois plus petites lui font prendre un ou deux niveaux plus fins. Sur un très grand écran, un niveau plus
/// grossier évite de dépasser [`TUILES_VISIBLES_MAX`].
fn cote_des_tuiles(zoom: f64, pixels_par_point: f64, taille: Vec2) -> u32 {
    let niveau_net = (zoom + (pixels_par_point / AGRANDISSEMENT_MAX).log2()).ceil();
    let niveaux_en_plus = (niveau_net - zoom.round()).clamp(0.0, 2.0);
    let mut cote = COTE_TUILE >> niveaux_en_plus as u32;
    while cote < 2 * COTE_TUILE && tuiles_visibles(zoom, cote, taille) > TUILES_VISIBLES_MAX {
        cote *= 2;
    }
    cote
}

/// Nombre de tuiles qui couvrent au plus une carte de `taille` points.
fn tuiles_visibles(zoom: f64, cote: u32, taille: Vec2) -> f64 {
    let cote_a_l_ecran = f64::from(cote) * 2.0_f64.powf(zoom - zoom.round());
    let sur = |longueur: f32| (f64::from(longueur) / cote_a_l_ecran).ceil() + 1.0;
    sur(taille.x) * sur(taille.y)
}

pub fn emprise_tuile(tuile: TileId) -> EmpriseWgs84 {
    let n = 2.0_f64.powi(i32::from(tuile.zoom));
    let lon_min = f64::from(tuile.x) / n * 360.0 - 180.0;
    let lon_max = f64::from(tuile.x + 1) / n * 360.0 - 180.0;
    let lat_max = (std::f64::consts::PI * (1.0 - 2.0 * f64::from(tuile.y) / n))
        .sinh()
        .atan()
        .to_degrees();
    let lat_min = (std::f64::consts::PI * (1.0 - 2.0 * f64::from(tuile.y + 1) / n))
        .sinh()
        .atan()
        .to_degrees();
    EmpriseWgs84 {
        lon_min,
        lat_min,
        lon_max,
        lat_max,
    }
}

fn reponse_hors_couverture(couche: Couche, tuile: TileId) -> Option<TileData> {
    if let Some(zone) = couche.emprise
        && !emprise_tuile(tuile).intersecte(zone)
    {
        return Some(TileData::Ready(tuile_transparente()));
    }
    if tuile.zoom > couche.zoom_max {
        Some(TileData::Missing)
    } else if tuile.zoom < couche.zoom_min {
        Some(if couche.surimpression {
            TileData::Ready(tuile_transparente())
        } else {
            TileData::Missing
        })
    } else {
        None
    }
}

enum ErreurTelechargement {
    /// Le service n'a pas cette tuile.
    Absente,
    /// Demande refusée : la refaire donnerait la même réponse.
    Refusee,
    /// Trop de demandes : attendre avant de recommencer.
    Saturee,
    Temporaire,
}

impl ErreurTelechargement {
    fn de_la_reponse(statut: StatusCode) -> Self {
        match statut {
            StatusCode::NOT_FOUND => Self::Absente,
            StatusCode::TOO_MANY_REQUESTS => Self::Saturee,
            _ if statut.is_client_error() => Self::Refusee,
            _ => Self::Temporaire,
        }
    }

    /// Délai avant de redemander la tuile.
    fn delai(&self) -> Duration {
        match self {
            Self::Absente | Self::Refusee => DELAI_TUILE_ABSENTE,
            Self::Saturee | Self::Temporaire => DELAI_NOUVEL_ESSAI,
        }
    }
}

impl Couche {
    fn url(&self, tuile: TileId) -> String {
        format!(
            "https://data.geopf.fr/wmts?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0\
             &LAYER={}&STYLE=normal&TILEMATRIXSET=PM&FORMAT={}\
             &TILEMATRIX={}&TILEROW={}&TILECOL={}",
            self.nom, self.mime, tuile.zoom, tuile.y, tuile.x
        )
    }
}

fn image_valide(octets: &[u8], extension: &str) -> bool {
    match extension {
        "png" => {
            octets.len() >= 24
                && &octets[..8] == b"\x89PNG\r\n\x1a\n"
                && &octets[octets.len() - 4..] == b"\xaeB`\x82"
        }
        "jpg" | "jpeg" => {
            octets.len() >= 4
                && &octets[..2] == b"\xff\xd8"
                && &octets[octets.len() - 2..] == b"\xff\xd9"
        }
        _ => !octets.is_empty(),
    }
}

/// Fichier de cache d'une tuile : `<racine>/<couche>/<z>/<x>/<y>.<extension>`.
fn chemin_cache(racine: &Path, couche: &Couche, tuile: TileId) -> PathBuf {
    racine
        .join(couche.nom)
        .join(tuile.zoom.to_string())
        .join(tuile.x.to_string())
        .join(format!("{}.{}", tuile.y, couche.extension))
}

/// Ce qu'on sait d'une tuile demandée.
enum Entree {
    EnCours,
    Prete(Arc<SourceData>),
    /// En échec ; à redemander à partir de cet instant.
    Echec(Instant),
}

/// État partagé entre l'interface, les fils disque et les fils réseau.
#[derive(Default)]
struct Etat {
    tuiles: HashMap<TileId, Entree>,
    /// Tuiles prêtes, de la plus ancienne à la plus récente (pour en retirer en mémoire).
    arrivees: VecDeque<TileId>,
    /// Demandes à vérifier d'abord sur le cache disque.
    pile_cache: Vec<TileId>,
    /// Demandes réseau en attente : la plus récente est à la fin et passe en premier.
    pile_reseau: Vec<TileId>,
    /// Pause commune après une réponse HTTP 429 pour éviter de saturer le serveur.
    pause_jusqu_a: Option<Instant>,
    arret: bool,
}

fn remonter_dans_pile(pile: &mut Vec<TileId>, tuile: TileId) -> bool {
    if let Some(pos) = pile.iter().position(|&t| t == tuile) {
        pile.remove(pos);
        pile.push(tuile);
        true
    } else {
        false
    }
}

impl Etat {
    /// Réponse à `data()` ; une tuile inconnue, ou en échec depuis assez longtemps, est mise en file.
    /// Si elle est déjà en attente, elle remonte en tête pour passer avant les tuiles hors champ.
    fn consulter(&mut self, tuile: TileId, maintenant: Instant, avec_cache: bool) -> TileData {
        match self.tuiles.get(&tuile) {
            Some(Entree::Prete(donnees)) => return TileData::Ready(donnees.clone()),
            Some(Entree::EnCours) => {
                if !remonter_dans_pile(&mut self.pile_cache, tuile) {
                    remonter_dans_pile(&mut self.pile_reseau, tuile);
                }
                return TileData::Loading;
            }
            Some(Entree::Echec(reprise)) if maintenant < *reprise => {
                return TileData::Missing;
            }
            _ => {}
        }
        self.tuiles.insert(tuile, Entree::EnCours);
        if avec_cache {
            self.pile_cache.push(tuile);
        } else {
            self.enfiler_reseau(tuile);
        }
        TileData::Loading
    }

    fn enfiler_reseau(&mut self, tuile: TileId) {
        if !remonter_dans_pile(&mut self.pile_reseau, tuile) {
            self.pile_reseau.push(tuile);
            while self.pile_reseau.len() > MAX_FILE_RESEAU {
                let ancienne = self.pile_reseau.remove(0);
                if matches!(self.tuiles.get(&ancienne), Some(Entree::EnCours)) {
                    self.tuiles.remove(&ancienne);
                }
            }
        }
    }

    /// Prochaine demande disque à traiter : la plus récente.
    fn prendre_cache(&mut self) -> Option<TileId> {
        self.pile_cache.pop()
    }

    /// Prochaine demande réseau à traiter : la plus récente.
    fn prendre_reseau(&mut self) -> Option<TileId> {
        self.pile_reseau.pop()
    }

    fn ranger(&mut self, tuile: TileId, donnees: Arc<SourceData>) {
        let deja_prete = matches!(
            self.tuiles.insert(tuile, Entree::Prete(donnees)),
            Some(Entree::Prete(_))
        );
        if !deja_prete {
            self.arrivees.push_back(tuile);
        }
        while self.arrivees.len() > TUILES_EN_MEMOIRE {
            if let Some(ancienne) = self.arrivees.pop_front() {
                self.tuiles.remove(&ancienne);
            }
        }
    }

    fn echouer(&mut self, tuile: TileId, reprise: Instant) {
        self.tuiles.insert(tuile, Entree::Echec(reprise));
    }

    fn en_cours(&self) -> usize {
        self.tuiles
            .values()
            .filter(|entree| matches!(entree, Entree::EnCours))
            .count()
    }
}

fn verrouiller<T>(verrou: &Mutex<T>) -> MutexGuard<'_, T> {
    verrou.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Marge au-dessus des 3 Go à partir de laquelle l'espace libre est revérifié plus souvent.
const MARGE_SURVEILLANCE_ESPACE: u64 = 256 * 1024 * 1024;
const INTERVALLE_ESPACE_CRITIQUE: Duration = Duration::from_secs(2);

/// Ce que partagent l'interface, les fils disque et les fils réseau.
struct Partage {
    etat: Mutex<Etat>,
    reveil_cache: Condvar,
    reveil_reseau: Condvar,
    couche: Couche,
    cache: Option<PathBuf>,
    client: reqwest::blocking::Client,
    contexte: Context,
    /// Dernière mesure de l'espace libre : quand, et octets disponibles.
    espace: Mutex<Option<(Instant, u64)>>,
}

impl Partage {
    /// Lance `traiter` ; s'il panique, la tuile est en échec, redemandée plus tard, et le fil continue.
    fn proteger(&self, tuile: TileId, traiter: impl FnOnce()) {
        if sans_panique(traiter).is_some() {
            return;
        }
        let mut etat = verrouiller(&self.etat);
        if matches!(etat.tuiles.get(&tuile), Some(Entree::EnCours)) {
            etat.echouer(tuile, Instant::now() + DELAI_NOUVEL_ESSAI);
        }
        drop(etat);
        self.contexte.request_repaint();
        self.contexte.request_repaint_after(DELAI_NOUVEL_ESSAI);
    }

    fn boucle_cache(&self) {
        loop {
            let tuile = {
                let mut etat = verrouiller(&self.etat);
                loop {
                    if etat.arret {
                        return;
                    }
                    if let Some(tuile) = etat.prendre_cache() {
                        break tuile;
                    }
                    etat = self
                        .reveil_cache
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            self.proteger(tuile, || self.traiter_cache(tuile));
        }
    }

    fn boucle_reseau(&self) {
        loop {
            let (tuile, attente) = {
                let mut etat = verrouiller(&self.etat);
                loop {
                    if etat.arret {
                        return;
                    }
                    if let Some(tuile) = etat.prendre_reseau() {
                        let attente = etat
                            .pause_jusqu_a
                            .and_then(|fin| fin.checked_duration_since(Instant::now()));
                        break (tuile, attente);
                    }
                    etat = self
                        .reveil_reseau
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            if let Some(duree) = attente {
                std::thread::sleep(duree);
            }
            self.proteger(tuile, || self.traiter_reseau(tuile));
        }
    }

    /// Lit le cache disque : si valide et frais, range en mémoire ; sinon passe au fil réseau.
    fn traiter_cache(&self, tuile: TileId) {
        if let Some((octets, age)) = self.lire_cache(tuile) {
            self.ranger(tuile, octets);
            if age < AGE_MAXIMAL_CACHE {
                return;
            }
        }
        verrouiller(&self.etat).enfiler_reseau(tuile);
        self.reveil_reseau.notify_one();
    }

    fn traiter_reseau(&self, tuile: TileId) {
        let deja_prete = matches!(
            verrouiller(&self.etat).tuiles.get(&tuile),
            Some(Entree::Prete(_))
        );
        match self.telecharger(tuile) {
            Ok(octets) => {
                let copie_cache = self.cache.is_some().then(|| octets.clone());
                self.ranger(tuile, octets);
                if let Some(copie) = copie_cache {
                    self.ecrire_cache(tuile, &copie);
                }
            }
            Err(ErreurTelechargement::Absente) if self.couche.surimpression && !deja_prete => {
                self.ranger_donnees(tuile, tuile_transparente());
            }
            Err(erreur) if !deja_prete => {
                let delai = erreur.delai();
                let reprise = Instant::now() + delai;
                let mut etat = verrouiller(&self.etat);
                if matches!(erreur, ErreurTelechargement::Saturee) {
                    let fin = Instant::now() + Duration::from_secs(2);
                    etat.pause_jusqu_a = Some(etat.pause_jusqu_a.map_or(fin, |p| p.max(fin)));
                }
                etat.echouer(tuile, reprise);
                drop(etat);
                self.contexte.request_repaint();
                self.contexte.request_repaint_after(delai);
            }
            Err(_) => {}
        }
    }

    fn ranger(&self, tuile: TileId, octets: Vec<u8>) {
        self.ranger_donnees(tuile, Arc::new(SourceData::Encoded(octets.into())));
    }

    fn ranger_donnees(&self, tuile: TileId, donnees: Arc<SourceData>) {
        verrouiller(&self.etat).ranger(tuile, donnees);
        self.contexte.request_repaint();
    }

    fn lire_cache(&self, tuile: TileId) -> Option<(Vec<u8>, Duration)> {
        let chemin = chemin_cache(self.cache.as_ref()?, &self.couche, tuile);
        let octets = std::fs::read(&chemin).ok()?;
        if !image_valide(&octets, self.couche.extension) {
            let _ = std::fs::remove_file(&chemin);
            return None;
        }
        let age = std::fs::metadata(&chemin)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|date| SystemTime::now().duration_since(date).ok())
            .unwrap_or(AGE_MAXIMAL_CACHE);
        Some((octets, age))
    }

    /// Jusqu'à trois essais ; une réponse en erreur ou qui n'est pas une image compte comme un échec.
    fn telecharger(&self, tuile: TileId) -> Result<Vec<u8>, ErreurTelechargement> {
        let mut derniere = ErreurTelechargement::Temporaire;
        for essai in 0..=PAUSES.len() {
            if let Some(pause) = essai.checked_sub(1).map(|i| PAUSES[i]) {
                std::thread::sleep(pause);
            }
            match self.telecharger_une_fois(tuile) {
                Ok(octets) => return Ok(octets),
                Err(err @ ErreurTelechargement::Temporaire) => derniere = err,
                Err(err) => return Err(err),
            }
        }
        Err(derniere)
    }

    fn telecharger_une_fois(&self, tuile: TileId) -> Result<Vec<u8>, ErreurTelechargement> {
        let reponse = self
            .client
            .get(self.couche.url(tuile))
            .send()
            .map_err(|_| ErreurTelechargement::Temporaire)?;
        let statut = reponse.status();
        if !statut.is_success() {
            return Err(ErreurTelechargement::de_la_reponse(statut));
        }
        let est_image = reponse
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|valeur| valeur.to_str().ok())
            .is_some_and(|type_| type_.starts_with("image/"));
        if !est_image {
            return Err(ErreurTelechargement::Temporaire);
        }
        let octets =
            services::reponse::octets(reponse).map_err(|_| ErreurTelechargement::Temporaire)?;
        if !image_valide(&octets, self.couche.extension) {
            return Err(ErreurTelechargement::Temporaire);
        }
        Ok(octets)
    }

    /// Écrit dans le cache disque s'il reste assez de place.
    fn ecrire_cache(&self, tuile: TileId, octets: &[u8]) {
        let Some(racine) = &self.cache else { return };
        if octets.is_empty() || !self.espace_suffisant(racine, octets.len()) {
            return;
        }
        let chemin = chemin_cache(racine, &self.couche, tuile);
        if chemin
            .parent()
            .is_some_and(|dossier| std::fs::create_dir_all(dossier).is_ok())
        {
            let _ = ecrire_atomique_sans_synchroniser(&chemin, octets);
        }
    }

    /// Au moins 3 Go libres, mesuré au plus une fois par minute (toutes les 2 s à l'approche du seuil).
    fn espace_suffisant(&self, racine: &Path, a_ecrire: usize) -> bool {
        let necessaire = ESPACE_LIBRE_MINIMAL_OCTETS.saturating_add(a_ecrire as u64);
        let mut derniere = verrouiller(&self.espace);
        if let Some((quand, libre)) = *derniere {
            let intervalle = if libre < ESPACE_LIBRE_MINIMAL_OCTETS + MARGE_SURVEILLANCE_ESPACE {
                INTERVALLE_ESPACE_CRITIQUE
            } else {
                INTERVALLE_ESPACE
            };
            if quand.elapsed() < intervalle {
                return libre >= necessaire;
            }
        }
        let libre = fs4::available_space(racine).unwrap_or(0);
        *derniere = Some((Instant::now(), libre));
        libre >= necessaire
    }
}

/// Source de tuiles pour walkers (remplace `HttpTiles`).
pub struct SourceIgn {
    partage: Arc<Partage>,
    cote: CoteTuiles,
}

impl SourceIgn {
    pub fn new(
        couche: Couche,
        cache: Option<PathBuf>,
        agent: &'static str,
        contexte: Context,
    ) -> Self {
        let client = reqwest::blocking::Client::builder()
            .user_agent(agent)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .https_only(true)
            .pool_max_idle_per_host(12)
            .build()
            .expect("le client HTTP se construit");
        let avec_cache = cache.is_some();
        let partage = Arc::new(Partage {
            etat: Mutex::new(Etat::default()),
            reveil_cache: Condvar::new(),
            reveil_reseau: Condvar::new(),
            couche,
            cache,
            client,
            contexte,
            espace: Mutex::new(None),
        });
        if avec_cache {
            for _ in 0..FILS_CACHE {
                let partage = partage.clone();
                std::thread::spawn(move || partage.boucle_cache());
            }
        }
        for _ in 0..FILS_RESEAU {
            let partage = partage.clone();
            std::thread::spawn(move || partage.boucle_reseau());
        }
        Self {
            partage,
            cote: CoteTuiles::default(),
        }
    }

    /// Suit le côté de tuile réglé par la carte.
    pub fn avec_cote(mut self, cote: CoteTuiles) -> Self {
        self.cote = cote;
        self
    }
}

impl Drop for SourceIgn {
    fn drop(&mut self) {
        verrouiller(&self.partage.etat).arret = true;
        self.partage.reveil_cache.notify_all();
        self.partage.reveil_reseau.notify_all();
    }
}

impl TiledSource for SourceIgn {
    fn data(&mut self, tuile: TileId) -> TileData {
        if let Some(reponse) = reponse_hors_couverture(self.partage.couche, tuile) {
            return reponse;
        }
        let avec_cache = self.partage.cache.is_some();
        let reponse = verrouiller(&self.partage.etat).consulter(tuile, Instant::now(), avec_cache);
        if matches!(reponse, TileData::Loading) {
            if avec_cache {
                self.partage.reveil_cache.notify_one();
            } else {
                self.partage.reveil_reseau.notify_one();
            }
        }
        reponse
    }

    fn tile_size(&self) -> u32 {
        self.cote.cote()
    }

    fn max_zoom(&self) -> u8 {
        self.partage.couche.zoom_max
    }

    fn attribution(&self) -> Attribution {
        Attribution {
            text: "© IGN",
            url: "https://www.ign.fr/",
            logo_light: None,
            logo_dark: None,
        }
    }

    fn stats(&self) -> Stats {
        Stats {
            in_progress: verrouiller(&self.partage.etat).en_cours(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuile(x: u32) -> TileId {
        TileId { x, y: 7, zoom: 12 }
    }

    const COUCHE: Couche = Couche {
        nom: "COUCHE",
        mime: "image/png",
        extension: "png",
        zoom_min: 0,
        zoom_max: 19,
        surimpression: false,
        emprise: None,
    };

    #[test]
    fn une_panique_met_la_tuile_en_echec_et_le_fil_continue() {
        let source = SourceIgn::new(COUCHE, None, "essai", Context::default());
        let partage = &source.partage;
        verrouiller(&partage.etat)
            .tuiles
            .insert(tuile(1), Entree::EnCours);
        partage.proteger(tuile(1), || panic!("essai"));
        // Atteint seulement si la panique n'a pas remonté jusqu'à la boucle du fil
        let etat = verrouiller(&partage.etat);
        assert!(matches!(etat.tuiles.get(&tuile(1)), Some(Entree::Echec(_))));
    }

    #[test]
    fn chemin_du_fichier_de_cache() {
        let chemin = chemin_cache(
            Path::new("/c"),
            &COUCHE,
            TileId {
                x: 3,
                y: 4,
                zoom: 5,
            },
        );
        assert_eq!(chemin, Path::new("/c/COUCHE/5/3/4.png"));
    }

    #[test]
    fn la_demande_la_plus_recente_passe_en_premier() {
        let mut etat = Etat::default();
        let maintenant = Instant::now();
        for x in 1..=3 {
            etat.consulter(tuile(x), maintenant, false);
        }
        // Une tuile déjà demandée remonte en tête de pile.
        etat.consulter(tuile(1), maintenant, false);
        assert_eq!(etat.pile_reseau, vec![tuile(2), tuile(3), tuile(1)]);
        assert_eq!(etat.prendre_reseau(), Some(tuile(1)));
        assert_eq!(etat.prendre_reseau(), Some(tuile(3)));
        assert_eq!(etat.prendre_reseau(), Some(tuile(2)));
        assert_eq!(etat.prendre_reseau(), None);
    }

    #[test]
    fn une_tuile_en_echec_est_redemandee_apres_le_delai() {
        let mut etat = Etat::default();
        let debut = Instant::now();
        let delai = Duration::from_secs(5);
        etat.consulter(tuile(1), debut, false);
        etat.prendre_reseau();
        etat.echouer(tuile(1), debut + delai);
        let avant = etat.consulter(tuile(1), debut + Duration::from_secs(4), false);
        assert!(matches!(avant, TileData::Missing));
        assert_eq!(etat.prendre_reseau(), None);
        let apres = etat.consulter(tuile(1), debut + Duration::from_secs(5), false);
        assert!(matches!(apres, TileData::Loading));
        assert_eq!(etat.prendre_reseau(), Some(tuile(1)));
    }

    #[test]
    fn une_tuile_que_le_service_n_a_pas_n_est_pas_redemandee_sans_cesse() {
        let delai = |code| {
            let statut = StatusCode::from_u16(code).expect("code HTTP");
            ErreurTelechargement::de_la_reponse(statut).delai()
        };
        assert_eq!(delai(404), DELAI_TUILE_ABSENTE);
        assert_eq!(delai(400), DELAI_TUILE_ABSENTE);
        assert_eq!(delai(429), DELAI_NOUVEL_ESSAI);
        assert_eq!(delai(503), DELAI_NOUVEL_ESSAI);
    }

    #[test]
    fn validation_images_png_et_jpeg() {
        assert!(image_valide(PNG_TRANSPARENT, "png"));
        assert!(!image_valide(&PNG_TRANSPARENT[..20], "png"));
        assert!(image_valide(&[0xff, 0xd8, 0x00, 0x10, 0xff, 0xd9], "jpg"));
        assert!(!image_valide(&[0xff, 0xd8, 0x00, 0x10], "jpg"));
    }

    #[test]
    fn file_reseau_bornee_et_repriorisee() {
        let mut etat = Etat::default();
        let maintenant = Instant::now();
        for x in 0..(MAX_FILE_RESEAU as u32 + 5) {
            etat.consulter(tuile(x), maintenant, false);
        }
        assert_eq!(etat.pile_reseau.len(), MAX_FILE_RESEAU);
        assert!(!etat.tuiles.contains_key(&tuile(0)));
        assert!(!etat.tuiles.contains_key(&tuile(4)));
        let cible = tuile(10);
        etat.consulter(cible, maintenant, false);
        assert_eq!(etat.pile_reseau.last().copied(), Some(cible));
    }

    #[test]
    fn la_memoire_est_limitee() {
        let mut etat = Etat::default();
        for x in 0..(TUILES_EN_MEMOIRE as u32 + 10) {
            etat.ranger(tuile(x), Arc::new(SourceData::Encoded(Vec::new().into())));
        }
        assert_eq!(etat.tuiles.len(), TUILES_EN_MEMOIRE);
        assert!(!etat.tuiles.contains_key(&tuile(0)));
    }

    #[test]
    fn png_transparent_valide() {
        assert_eq!(PNG_TRANSPARENT.len(), 70);
        assert_eq!(&PNG_TRANSPARENT[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&PNG_TRANSPARENT[PNG_TRANSPARENT.len() - 4..], b"\xaeB`\x82");
    }

    #[test]
    fn les_tuiles_restent_nettes_a_tout_zoom_et_a_toute_echelle() {
        let taille = Vec2::new(900.0, 700.0);
        for pixels_par_point in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for centieme in 1000..1200 {
                let zoom = f64::from(centieme) / 100.0;
                let cote = cote_des_tuiles(zoom, pixels_par_point, taille);
                // Niveau pris par walkers, et taille à l'écran d'un pixel de ses tuiles
                let niveau = zoom.round() + f64::from(COTE_TUILE / cote).log2();
                let agrandissement = 2.0_f64.powf(zoom - niveau) * pixels_par_point;
                let cas = format!("zoom {zoom}, échelle {pixels_par_point} : × {agrandissement}");
                assert!(agrandissement <= AGRANDISSEMENT_MAX + 1e-9, "{cas}");
                assert!(agrandissement > AGRANDISSEMENT_MAX / 2.0 - 1e-9, "{cas}");
            }
        }
    }

    #[test]
    fn un_tres_grand_ecran_ne_demande_pas_plus_de_tuiles_que_walkers_n_en_garde() {
        // Écran 4K, à 150 puis à 100 %
        for (pixels_par_point, taille) in [
            (1.5, Vec2::new(2560.0, 1440.0)),
            (1.0, Vec2::new(3840.0, 2160.0)),
        ] {
            for centieme in 1000..1200 {
                let zoom = f64::from(centieme) / 100.0;
                let cote = cote_des_tuiles(zoom, pixels_par_point, taille);
                assert!(tuiles_visibles(zoom, cote, taille) <= TUILES_VISIBLES_MAX);
            }
        }
    }

    #[test]
    fn hors_plage_de_zoom() {
        let surimpression = Couche {
            nom: "SUR",
            mime: "image/png",
            extension: "png",
            zoom_min: 6,
            zoom_max: 18,
            surimpression: true,
            emprise: None,
        };
        let t = |zoom| TileId { x: 0, y: 0, zoom };
        assert!(matches!(
            reponse_hors_couverture(surimpression, t(5)),
            Some(TileData::Ready(_))
        ));
        assert!(reponse_hors_couverture(surimpression, t(6)).is_none());
        assert!(reponse_hors_couverture(surimpression, t(18)).is_none());
        assert!(matches!(
            reponse_hors_couverture(surimpression, t(19)),
            Some(TileData::Missing)
        ));

        let fond = Couche {
            surimpression: false,
            ..surimpression
        };
        assert!(matches!(
            reponse_hors_couverture(fond, t(5)),
            Some(TileData::Missing)
        ));
    }

    #[test]
    fn hors_emprise_renvoie_tuile_transparente() {
        let couche = Couche {
            nom: "ORTHO",
            mime: "image/jpeg",
            extension: "jpg",
            zoom_min: 0,
            zoom_max: 19,
            surimpression: false,
            emprise: Some(geo::territoire::EMPRISE_COTE_DOR_50KM),
        };
        // Zoom 12 : Dijon (x=2105, y=1433) est dans l'emprise ; Paris (x=2074, y=1409) est dehors.
        assert!(
            reponse_hors_couverture(
                couche,
                TileId {
                    x: 2105,
                    y: 1433,
                    zoom: 12
                }
            )
            .is_none()
        );
        assert!(matches!(
            reponse_hors_couverture(
                couche,
                TileId {
                    x: 2074,
                    y: 1409,
                    zoom: 12
                }
            ),
            Some(TileData::Ready(_))
        ));
    }
}
