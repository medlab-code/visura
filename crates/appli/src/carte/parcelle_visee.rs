// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Parcelle cadastrale regardée par la photo affichée : mise en évidence sur la carte, et son numéro dans la photo.
//! Les parcelles sont lues autour de la caméra en tâche de fond, et gardées pour les photos voisines.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::cadastre::{Camera, PORTEE_M, Scene, direction_de_l_etiquette};
use coeur::hauteur::Direction;
use coeur::repere::vers_local;
use coeur::sig::projection::cle_sol;
use eframe::egui::{Color32, Context, Painter, Pos2, Stroke, vec2};
use geo::geodesie::LonLat;
use interface::tache::Tache;
use services::ClientWeb;
use services::altimetrie::altitudes_sol;
use services::cadastre::{self, Parcelle};

use crate::carte::cadastre_carte::{Etiquette, ParcellesEnEvidence, texte_du_numero};
use crate::mesures::dessin_hauteur::Cadre;

/// Distance (m) à partir de laquelle la caméra est trop loin du point de lecture : les parcelles sont relues.
const ECART_MAX_M: f64 = 60.0;
/// Rayon de lecture (m) : ce que voit une caméra à [`ECART_MAX_M`] du point de lecture.
const RAYON_LECTURE_M: f64 = ECART_MAX_M + PORTEE_M;
/// Attente avant de redemander ce qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(10);
/// Dénivelés gardés au plus ; au-delà, la mémoire est vidée.
const DENIVELES_MAX: usize = 500;

/// Caméra et point visé, pour retrouver leur dénivelé.
type CleDenivele = [(i64, i64); 2];
/// Altitude du sol sous la caméra moins celle du point visé ; `None` : lue, mais inconnue.
type Denivele = Option<f64>;

fn cle_denivele(camera: LonLat, point: LonLat) -> CleDenivele {
    [camera, point].map(|p| cle_sol(p.lon, p.lat))
}

/// Parcelles lues autour d'un point.
struct Lecture {
    centre: LonLat,
    parcelles: Vec<Parcelle>,
}

/// Ce que regarde la photo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Regard {
    de_la_camera: Option<usize>,
    visee: Option<usize>,
}

/// Photo affichée, pour chercher la parcelle qu'elle regarde.
#[derive(Clone, Copy)]
pub struct PhotoRegardee {
    pub position: LonLat,
    /// Cap regardé (degrés) ; `None` si la fiche ne donne pas de cap.
    pub cap: Option<f64>,
}

pub struct ParcelleVisee {
    client: Arc<ClientWeb>,
    lecture: Option<Lecture>,
    tache_lecture: Option<Tache<Result<Lecture, String>>>,
    /// Scène de la caméra affichée, refaite quand elle ou la lecture change.
    scene: Option<(LonLat, Scene)>,
    regard: Regard,
    /// Milieu de la partie visible de la parcelle visée.
    milieu: Option<LonLat>,
    deniveles: HashMap<CleDenivele, Denivele>,
    tache_denivele: Option<Tache<Result<(CleDenivele, Denivele), String>>>,
    /// Faux quand l'altitude n'est pas demandée (lecture d'une séquence).
    altitude_demandee: bool,
    /// Vrai si la dernière lecture d'altitude a échoué.
    altitude_en_panne: bool,
    prochain_essai_lecture: Option<Instant>,
    prochain_essai_denivele: Option<Instant>,
    version: u64,
}

impl ParcelleVisee {
    pub fn new(client: Arc<ClientWeb>) -> Self {
        Self {
            client,
            lecture: None,
            tache_lecture: None,
            scene: None,
            regard: Regard::default(),
            milieu: None,
            deniveles: HashMap::new(),
            tache_denivele: None,
            altitude_demandee: false,
            altitude_en_panne: false,
            prochain_essai_lecture: None,
            prochain_essai_denivele: None,
            version: 0,
        }
    }

    /// Suit la photo affichée ; `None` : aucune photo, ou cadastre éteint. `avec_denivele` : lit aussi l'altitude du sol
    /// au point visé, dont l'étiquette dans la photo a besoin.
    pub fn suivre(
        &mut self,
        contexte: &Context,
        photo: Option<PhotoRegardee>,
        avec_denivele: bool,
    ) {
        self.relever(contexte);
        self.altitude_demandee = avec_denivele;
        let Some(photo) = photo else {
            self.scene = None;
            self.noter(Regard::default(), None);
            return;
        };
        self.lire_au_besoin(contexte, photo.position);
        self.regarder(photo);
        if avec_denivele {
            self.lire_le_denivele(contexte, photo.position);
        }
    }

    fn relever(&mut self, contexte: &Context) {
        if let Some(resultat) = self.tache_lecture.as_mut().and_then(Tache::relever_l_issue) {
            self.tache_lecture = None;
            match resultat {
                Ok(lecture) => {
                    self.lecture = Some(lecture);
                    self.scene = None;
                    self.version += 1;
                }
                Err(_) => self.reessayer_lecture_plus_tard(contexte),
            }
        }
        if let Some(resultat) = self
            .tache_denivele
            .as_mut()
            .and_then(Tache::relever_l_issue)
        {
            self.tache_denivele = None;
            self.noter_le_denivele(contexte, resultat);
        }
    }

    fn noter_le_denivele(
        &mut self,
        contexte: &Context,
        resultat: Result<(CleDenivele, Denivele), String>,
    ) {
        self.altitude_en_panne = resultat.is_err();
        match resultat {
            Ok((cle, denivele)) => {
                if self.deniveles.len() >= DENIVELES_MAX {
                    self.deniveles.clear();
                }
                self.deniveles.insert(cle, denivele);
            }
            Err(_) => self.reessayer_denivele_plus_tard(contexte),
        }
    }

    /// Dénivelé avec lequel dessiner l'étiquette dans la photo (0 : terrain plat) ; `None` tant que l'altitude est
    /// attendue.
    fn denivele_a_dessiner(&self, cle: CleDenivele) -> Option<f64> {
        match self.deniveles.get(&cle) {
            Some(lu) => Some(lu.unwrap_or(0.0)),
            None => (!self.altitude_demandee || self.altitude_en_panne).then_some(0.0),
        }
    }

    fn reessayer_lecture_plus_tard(&mut self, contexte: &Context) {
        self.prochain_essai_lecture = Some(Instant::now() + DELAI_NOUVEL_ESSAI);
        contexte.request_repaint_after(DELAI_NOUVEL_ESSAI);
    }

    fn reessayer_denivele_plus_tard(&mut self, contexte: &Context) {
        self.prochain_essai_denivele = Some(Instant::now() + DELAI_NOUVEL_ESSAI);
        contexte.request_repaint_after(DELAI_NOUVEL_ESSAI);
    }

    fn doit_attendre(instant: Option<Instant>) -> bool {
        instant.is_some_and(|limite| Instant::now() < limite)
    }

    /// Lecture qui couvre toute la portée de la visée depuis `camera`.
    fn lecture_utile(&self, camera: LonLat) -> Option<&Lecture> {
        self.lecture.as_ref().filter(|lecture| {
            let ecart = vers_local(camera, lecture.centre);
            ecart.est.hypot(ecart.nord) <= ECART_MAX_M
        })
    }

    fn lire_au_besoin(&mut self, contexte: &Context, camera: LonLat) {
        if self.lecture_utile(camera).is_some()
            || self.tache_lecture.is_some()
            || Self::doit_attendre(self.prochain_essai_lecture)
        {
            return;
        }
        let client = Arc::clone(&self.client);
        self.tache_lecture = Some(Tache::lancer(contexte, move || {
            Ok(Lecture {
                centre: camera,
                parcelles: cadastre::autour(&client, camera, RAYON_LECTURE_M)?,
            })
        }));
    }

    /// Cherche la parcelle regardée ; le milieu de sa partie visible n'est calculé que si elle ou la caméra change.
    fn regarder(&mut self, photo: PhotoRegardee) {
        let camera = photo.position;
        if self.lecture_utile(camera).is_none() {
            self.scene = None;
            self.noter(Regard::default(), None);
            return;
        }
        let meme_scene = self.scene.as_ref().is_some_and(|(c, _)| *c == camera);
        if !meme_scene && let Some(lecture) = &self.lecture {
            let anneaux = lecture.parcelles.iter().map(|p| p.anneaux.as_slice());
            self.scene = Some((camera, Scene::nouvelle(camera, anneaux)));
        }
        let Some((_, scene)) = &self.scene else {
            return;
        };
        let regard = Regard {
            de_la_camera: scene.parcelle_de_la_camera(),
            visee: photo.cap.and_then(|cap| scene.parcelle_visee(cap)),
        };
        if meme_scene && regard == self.regard {
            return;
        }
        let milieu = photo.cap.and_then(|cap| scene.milieu_de_la_visee(cap));
        self.noter(regard, milieu);
    }

    fn noter(&mut self, regard: Regard, milieu: Option<LonLat>) {
        self.milieu = milieu;
        if self.regard != regard {
            self.regard = regard;
            self.version += 1;
        }
    }

    fn lire_le_denivele(&mut self, contexte: &Context, camera: LonLat) {
        let Some(point) = self.milieu else {
            return;
        };
        let cle = cle_denivele(camera, point);
        if self.deniveles.contains_key(&cle)
            || self.tache_denivele.is_some()
            || Self::doit_attendre(self.prochain_essai_denivele)
        {
            return;
        }
        let client = Arc::clone(&self.client);
        self.tache_denivele = Some(Tache::lancer(contexte, move || {
            altitudes_sol(&client, &[vec![camera, point]]).map(|groupes| {
                let altitudes = groupes.first().map(|groupe| groupe.altitudes_m.as_slice());
                let denivele = match altitudes {
                    Some(&[Some(sous_la_camera), Some(au_point)]) => {
                        Some(sous_la_camera - au_point)
                    }
                    _ => None,
                };
                (cle, denivele)
            })
        }));
    }

    fn parcelle(&self, indice: Option<usize>) -> Option<&Parcelle> {
        self.lecture.as_ref()?.parcelles.get(indice?)
    }

    /// Parcelles à mettre en évidence sur la carte.
    pub fn en_evidence(&self) -> ParcellesEnEvidence<'_> {
        let anneaux = |indice| self.parcelle(indice).map(|p| p.anneaux.as_slice());
        ParcellesEnEvidence {
            de_la_camera: anneaux(self.regard.de_la_camera),
            visee: anneaux(self.regard.visee),
            version: self.version,
        }
    }

    /// Dessine dans la photo la section et le numéro de la parcelle visée, au-dessus du sol, une fois l'altitude connue
    /// pour que l'étiquette ne saute pas. Si elle est inconnue, illisible ou non demandée, le terrain est supposé plat.
    pub fn dessiner_dans_la_photo(&self, peintre: &Painter, cadre: &Cadre, camera: &Camera) {
        let suivie = self
            .scene
            .as_ref()
            .is_some_and(|(position, _)| *position == camera.position);
        let (true, Some(point), Some(parcelle)) =
            (suivie, self.milieu, self.parcelle(self.regard.visee))
        else {
            return;
        };
        let cle = cle_denivele(camera.position, point);
        let Some(denivele) = self.denivele_a_dessiner(cle) else {
            return;
        };
        let (cap, elevation) = direction_de_l_etiquette(camera, point, denivele);
        if let Some(centre) = cadre.vers_ecran(Direction { cap, elevation }) {
            let texte = texte_du_numero(&parcelle.section, &parcelle.numero);
            let etiquette = Etiquette::nouvelle(peintre.ctx(), &texte, centre);
            peintre.extend(etiquette.formes(peintre.pixels_per_point()));
        }
    }
}

/// Croix discrète au centre de la vue, sur la ligne de visée.
pub fn dessiner_croix(peintre: &Painter, centre: Pos2) {
    const DEMI_COTE: f32 = 28.0;
    let bras = [vec2(DEMI_COTE, 0.0), vec2(0.0, DEMI_COTE)];
    let ombre = Stroke::new(4.0, Color32::from_black_alpha(20));
    let blanc = Stroke::new(2.0, Color32::from_white_alpha(51));
    for trait_ in [ombre, blanc] {
        for bras in bras {
            peintre.line_segment([centre - bras, centre + bras], trait_);
        }
    }
}

#[cfg(test)]
mod tests {
    use coeur::repere::{PointLocal, vers_geographique};

    use super::*;

    const CAMERA: LonLat = LonLat {
        lon: 5.04,
        lat: 47.32,
    };

    fn a(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, CAMERA)
    }

    fn parcelle(numero: &str, est: f64) -> Parcelle {
        let sommets = [(0.0, -20.0), (10.0, -20.0), (10.0, 20.0), (0.0, 20.0)];
        Parcelle {
            section: "AB".to_owned(),
            numero: numero.to_owned(),
            anneaux: vec![sommets.iter().map(|&(x, y)| a(est + x, y)).collect()],
        }
    }

    /// Une parcelle de chaque côté de la rue où se tient la caméra.
    fn visee() -> ParcelleVisee {
        let application = services::Application {
            dossier_cache: "visura-essais",
            agent: "visura-essais",
        };
        let mut visee = ParcelleVisee::new(Arc::new(ClientWeb::new(application, None)));
        visee.lecture = Some(Lecture {
            centre: CAMERA,
            parcelles: vec![parcelle("0001", 5.0), parcelle("0002", -15.0)],
        });
        visee
    }

    fn photo(position: LonLat, cap: Option<f64>) -> PhotoRegardee {
        PhotoRegardee { position, cap }
    }

    fn numero(visee: &ParcelleVisee) -> Option<&str> {
        let parcelle = visee.parcelle(visee.regard.visee);
        parcelle.map(|p| p.numero.as_str())
    }

    #[test]
    fn la_parcelle_suit_le_cap_et_la_version_ne_change_qu_avec_elle() {
        let (mut visee, contexte) = (visee(), Context::default());
        visee.suivre(&contexte, Some(photo(CAMERA, Some(90.0))), false);
        assert_eq!(numero(&visee), Some("0001"));
        let (version, milieu) = (visee.version, visee.milieu);
        visee.suivre(&contexte, Some(photo(CAMERA, Some(100.0))), false);
        assert_eq!((visee.version, visee.milieu), (version, milieu));
        visee.suivre(&contexte, Some(photo(CAMERA, Some(270.0))), false);
        assert_eq!(numero(&visee), Some("0002"));
        assert!(visee.version > version);
        assert!(visee.en_evidence().visee.is_some());
    }

    #[test]
    fn le_milieu_suit_la_camera_dans_la_meme_parcelle() {
        let (mut visee, contexte) = (visee(), Context::default());
        visee.suivre(&contexte, Some(photo(CAMERA, Some(90.0))), false);
        let milieu = visee.milieu;
        visee.suivre(&contexte, Some(photo(a(0.0, 55.0), Some(170.0))), false);
        assert_eq!(numero(&visee), Some("0001"));
        assert_ne!(visee.milieu, milieu);
    }

    #[test]
    fn l_etiquette_attend_l_altitude_sauf_si_elle_ne_viendra_pas() {
        let (mut visee, contexte) = (visee(), Context::default());
        let cle = cle_denivele(CAMERA, a(10.0, 0.0));
        visee.altitude_demandee = true;
        assert_eq!(visee.denivele_a_dessiner(cle), None, "pas encore lue");
        visee.noter_le_denivele(&contexte, Err("panne".to_owned()));
        assert_eq!(visee.denivele_a_dessiner(cle), Some(0.0), "en panne");
        visee.noter_le_denivele(&contexte, Ok((cle, Some(2.5))));
        assert_eq!(visee.denivele_a_dessiner(cle), Some(2.5), "lue");
        assert!(!visee.altitude_en_panne);
        visee.noter_le_denivele(&contexte, Ok((cle, None)));
        assert_eq!(visee.denivele_a_dessiner(cle), Some(0.0), "inconnue");
        let autre = cle_denivele(CAMERA, a(20.0, 0.0));
        assert_eq!(visee.denivele_a_dessiner(autre), None);
        visee.altitude_demandee = false;
        assert_eq!(visee.denivele_a_dessiner(autre), Some(0.0), "non demandée");
    }

    #[test]
    fn les_delais_d_echec_lecture_et_denivele_sont_independants() {
        let (mut visee, contexte) = (visee(), Context::default());
        visee.noter_le_denivele(&contexte, Err("panne alti".to_owned()));
        assert!(ParcelleVisee::doit_attendre(visee.prochain_essai_denivele));
        assert!(!ParcelleVisee::doit_attendre(visee.prochain_essai_lecture));
        visee.prochain_essai_denivele = None;
        visee.reessayer_lecture_plus_tard(&contexte);
        assert!(ParcelleVisee::doit_attendre(visee.prochain_essai_lecture));
        assert!(!ParcelleVisee::doit_attendre(visee.prochain_essai_denivele));
    }

    #[test]
    fn une_panique_de_tache_active_le_delai_de_nouvel_essai() {
        let (mut visee, contexte) = (visee(), Context::default());
        visee.tache_lecture = Some(Tache::lancer(&contexte, || panic!("essai")));
        visee.tache_denivele = Some(Tache::lancer(&contexte, || panic!("essai")));
        let limite = Instant::now() + Duration::from_secs(5);
        while (visee.tache_lecture.is_some() || visee.tache_denivele.is_some())
            && Instant::now() < limite
        {
            visee.relever(&contexte);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(visee.tache_lecture.is_none() && visee.tache_denivele.is_none());
        assert!(visee.altitude_en_panne);
        assert!(ParcelleVisee::doit_attendre(visee.prochain_essai_lecture));
        assert!(ParcelleVisee::doit_attendre(visee.prochain_essai_denivele));
    }

    #[test]
    fn rien_sans_photo_sans_cap_ou_loin_de_la_lecture() {
        let (mut visee, contexte) = (visee(), Context::default());
        // Pas de vraie lecture pendant l'essai
        visee.prochain_essai_lecture = Some(Instant::now() + DELAI_NOUVEL_ESSAI);
        visee.prochain_essai_denivele = Some(Instant::now() + DELAI_NOUVEL_ESSAI);
        for photo in [
            None,
            Some(photo(CAMERA, None)),
            Some(photo(a(0.0, 70.0), Some(170.0))),
        ] {
            visee.suivre(&contexte, Some(self::photo(CAMERA, Some(90.0))), false);
            assert!(numero(&visee).is_some());
            visee.suivre(&contexte, photo, true);
            assert_eq!(numero(&visee), None);
            assert!(visee.en_evidence().visee.is_none());
            assert!(visee.tache_lecture.is_none() && visee.tache_denivele.is_none());
        }
    }
}
