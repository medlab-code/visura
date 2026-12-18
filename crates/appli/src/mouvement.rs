// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mouvement de la vue dans une photo : glisser, élan après le glisser, rotation au clavier, quarts de tour animés,
//! zoom progressif. Calcul pur, sans egui : le temps est en secondes et les angles en radians.
//!
//! Chaque effet qui dure est intégré exactement sur le pas de temps `dt` (exponentielles), pour que le résultat ne
//! dépende pas de la cadence d'images.

use std::f64::consts::{FRAC_PI_2, PI};

use coeur::vue::{CHAMP_MAX, CHAMP_MIN, Vue, normaliser_angle};

/// Un pas de temps plus long est ramené à cette durée (fenêtre cachée, première image après une pause).
const PAS_MAX: f64 = 0.05;
/// Sous cette vitesse du pointeur au lâcher, en points par seconde, la vue ne continue pas.
const VITESSE_MIN_ELAN: f64 = 50.0;
/// Vitesse angulaire maximale de l'élan : 400 °/s.
const VITESSE_MAX_ELAN: f64 = 400.0 * PI / 180.0;
/// Sous cette vitesse angulaire, l'élan et la rotation au clavier s'arrêtent : 0,2 °/s.
const VITESSE_ARRET: f64 = 0.2 * PI / 180.0;
/// Diviseur minimal du lacet : au-delà de 60° de tangage, la rotation horizontale n'accélère plus.
const COS_TANGAGE_MIN: f64 = 0.5;
/// Constante de temps de la montée et de la perte de vitesse au clavier.
const CONSTANTE_CLAVIER: f64 = 0.10;
/// Champ vertical pour lequel la vitesse au clavier est celle du dosage : 70°.
const CHAMP_REFERENCE_CLAVIER: f64 = 70.0 * PI / 180.0;
/// Constante de temps du zoom des boutons et des touches.
const CONSTANTE_ZOOM: f64 = 0.08;
/// Facteur de zoom d'un appui sur + ou −.
pub const FACTEUR_ZOOM_APPUI: f64 = 1.5;
/// Durée minimale d'une rotation animée.
const DUREE_MIN_ROTATION: f64 = 0.15;
/// En dessous de ce reste de zoom (logarithme du facteur), il est appliqué d'un coup.
const RESTE_ZOOM_MIN: f64 = 1e-4;
/// Écart de cap sous lequel il n'y a rien à animer : environ 0,000 06°.
const ECART_NUL: f64 = 1e-6;

/// Dosage de la navigation. Les valeurs par défaut ont été essayées et retenues par l'auteur (18/12/2026) ; les
/// essais en font varier certaines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dosage {
    /// Glisser : 1 garde sous la souris le point saisi au centre de l'écran.
    pub sensibilite: f64,
    /// Constante de temps de l'élan après le glisser, en secondes (0 : aucun élan).
    pub elan: f64,
    /// Vitesse de rotation au clavier, en degrés par seconde, pour un champ vertical de 70°.
    pub clavier: f64,
    /// Durée d'un quart de tour, en secondes.
    pub quart_de_tour: f64,
    /// Multiplicateur du zoom à la molette.
    pub zoom_molette: f64,
}

impl Default for Dosage {
    fn default() -> Self {
        Self {
            sensibilite: 1.0,
            elan: 0.30,
            clavier: 110.0,
            quart_de_tour: 0.40,
            zoom_molette: 1.0,
        }
    }
}

/// Rotation animée vers un cap, avec départ et arrivée adoucis.
#[derive(Clone, Copy, Debug)]
struct Rotation {
    lacet_depart: f64,
    tangage_depart: f64,
    /// Variation totale du lacet (non ramenée dans ]-π, π]) et du tangage.
    delta_lacet: f64,
    delta_tangage: f64,
    duree: f64,
    ecoule: f64,
}

impl Rotation {
    /// Part du chemin faite à l'instant `ecoule` : 3u² − 2u³.
    fn avancement(&self) -> f64 {
        let u = (self.ecoule / self.duree).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    }

    fn terminee(&self) -> bool {
        self.ecoule >= self.duree
    }

    /// Ce qu'il reste à tourner (lacet, tangage).
    fn reste(&self) -> (f64, f64) {
        let restant = 1.0 - self.avancement();
        (self.delta_lacet * restant, self.delta_tangage * restant)
    }
}

/// État du mouvement, gardé par l'application d'une photo à l'autre.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mouvement {
    /// Élan : vitesse en lacet (avant division par le cosinus du tangage) et en tangage, en rad/s.
    elan: (f64, f64),
    /// Vitesse actuelle de la rotation au clavier, en rad/s (positive vers la droite).
    vitesse_clavier: f64,
    /// Une touche de rotation est tenue.
    clavier_tenu: bool,
    rotation: Option<Rotation>,
    /// Logarithme du facteur de zoom qu'il reste à appliquer (positif : on se rapproche).
    reste_zoom: f64,
}

/// Radians par point de l'écran, à l'échelle du centre : 2·tan(champ/2) / hauteur de la zone.
fn radians_par_point(champ_vertical: f64, hauteur_zone: f64) -> f64 {
    2.0 * (champ_vertical / 2.0).tan() / hauteur_zone
}

/// Facteur du lacet : on divise par cos(tangage), avec un diviseur d'au moins 0,5.
fn facteur_lacet(tangage: f64) -> f64 {
    1.0 / tangage.cos().max(COS_TANGAGE_MIN)
}

fn pas(dt: f64) -> f64 {
    dt.clamp(0.0, PAS_MAX)
}

impl Mouvement {
    /// Arrête tout : la vue vient d'être orientée d'office.
    pub fn arreter(&mut self) {
        *self = Self::default();
    }

    /// Une autre photo s'ouvre : l'élan s'arrête, mais la rotation animée et le zoom vont à leur terme.
    /// `ecart_lacet` : lacet de la nouvelle vue moins celui de l'ancienne, pour la même direction regardée.
    pub fn changer_de_photo(&mut self, ecart_lacet: f64) {
        self.elan = (0.0, 0.0);
        if let Some(rotation) = &mut self.rotation {
            rotation.lacet_depart += ecart_lacet;
        }
    }

    /// Une rotation animée (quart de tour, demi-tour, nord) est en cours.
    pub fn rotation_animee(&self) -> bool {
        self.rotation.is_some()
    }

    /// Un appui sur la photo arrête l'élan.
    pub fn appuyer(&mut self) {
        self.elan = (0.0, 0.0);
    }

    /// Vrai tant que la vue bouge sans geste : l'application doit alors redemander une image.
    pub fn en_cours(&self) -> bool {
        self.elan != (0.0, 0.0)
            || self.vitesse_clavier != 0.0
            || self.clavier_tenu
            || self.rotation.is_some()
            || self.reste_zoom != 0.0
    }

    /// Vue tournée par un glisser de `delta` points (x vers la droite, y vers le bas). La photo suit le pointeur :
    /// tirer vers la droite fait tourner la vue vers la gauche. Interrompt l'élan et la rotation animée.
    pub fn glisser(
        &mut self,
        vue: Vue,
        delta: (f64, f64),
        hauteur_zone: f64,
        dosage: &Dosage,
    ) -> Vue {
        self.elan = (0.0, 0.0);
        self.rotation = None;
        let par_point = radians_par_point(vue.champ_vertical, hauteur_zone) * dosage.sensibilite;
        vue.tourner(
            -delta.0 * par_point * facteur_lacet(vue.tangage),
            delta.1 * par_point,
        )
    }

    /// Au lâcher, la vue continue à la vitesse du pointeur (`vitesse`, en points par seconde), sauf sous le seuil,
    /// sans élan dans le dosage, ou pendant une mesure : la précision passe avant.
    pub fn lacher(
        &mut self,
        vue: Vue,
        vitesse: (f64, f64),
        hauteur_zone: f64,
        dosage: &Dosage,
        mesure_active: bool,
    ) {
        self.elan = (0.0, 0.0);
        if mesure_active || dosage.elan <= 0.0 || vitesse.0.hypot(vitesse.1) < VITESSE_MIN_ELAN {
            return;
        }
        let par_point = radians_par_point(vue.champ_vertical, hauteur_zone) * dosage.sensibilite;
        let (lacet, tangage) = (-vitesse.0 * par_point, vitesse.1 * par_point);
        let reel = (lacet * facteur_lacet(vue.tangage)).hypot(tangage);
        let reduction = (VITESSE_MAX_ELAN / reel).min(1.0);
        self.elan = (lacet * reduction, tangage * reduction);
    }

    /// Quart de tour (±90°) ou demi-tour (180°) animé : `angle` s'ajoute à l'arrivée prévue si une rotation est en
    /// cours, pas à la position du moment. Le tangage prévu est gardé.
    pub fn tourner_de(&mut self, vue: Vue, angle: f64, dosage: &Dosage) {
        let (reste_lacet, reste_tangage) = self.rotation.map_or((0.0, 0.0), |r| r.reste());
        self.demarrer_rotation(vue, reste_lacet + angle, reste_tangage, dosage);
    }

    /// Rotation animée vers le nord (par le plus court chemin) et le tangage 0. `cap_photo` : cap du centre de la
    /// photo, en radians.
    pub fn regarder_au_nord(&mut self, vue: Vue, cap_photo: f64, dosage: &Dosage) {
        let delta_lacet = normaliser_angle(-cap_photo - vue.lacet);
        self.demarrer_rotation(vue, delta_lacet, -vue.tangage, dosage);
    }

    /// Durée : celle d'un quart de tour pour 90°, proportionnelle à la racine carrée de l'angle.
    fn demarrer_rotation(
        &mut self,
        vue: Vue,
        delta_lacet: f64,
        delta_tangage: f64,
        dosage: &Dosage,
    ) {
        self.elan = (0.0, 0.0);
        self.vitesse_clavier = 0.0;
        let angle = delta_lacet.abs().max(delta_tangage.abs());
        if angle < ECART_NUL {
            self.rotation = None;
            return;
        }
        self.rotation = Some(Rotation {
            lacet_depart: vue.lacet,
            tangage_depart: vue.tangage,
            delta_lacet,
            delta_tangage,
            duree: (dosage.quart_de_tour * (angle / FRAC_PI_2).sqrt()).max(DUREE_MIN_ROTATION),
            ecoule: 0.0,
        });
    }

    /// Zoom d'un appui sur + ou − : les appuis s'ajoutent et le facteur est appliqué progressivement.
    pub fn zoomer_de(&mut self, facteur: f64) {
        self.reste_zoom += facteur.ln();
    }

    /// Avance d'un pas de temps `dt`. `rotation_clavier` vaut −1 (gauche), 0 ou +1 (droite) selon les touches
    /// tenues. `rotation_possible` est faux pour une photo non panoramique : ni rotation animée, ni clavier, ni élan.
    pub fn avancer(
        &mut self,
        vue: Vue,
        dt: f64,
        dosage: &Dosage,
        rotation_clavier: f64,
        rotation_possible: bool,
    ) -> Vue {
        let dt = pas(dt);
        if !rotation_possible {
            self.elan = (0.0, 0.0);
            self.vitesse_clavier = 0.0;
            self.rotation = None;
        }
        self.clavier_tenu = rotation_clavier != 0.0 && rotation_possible;
        if self.clavier_tenu {
            self.rotation = None;
            self.elan = (0.0, 0.0);
        }
        let vue = self.avancer_clavier(vue, dt, dosage, rotation_clavier);
        let vue = self.avancer_rotation(vue, dt);
        let vue = self.avancer_elan(vue, dt, dosage);
        self.avancer_zoom(vue, dt)
    }

    /// Vitesse visée au clavier, plus lente quand on a zoomé.
    fn vitesse_visee(vue: Vue, dosage: &Dosage, sens: f64) -> f64 {
        sens * dosage.clavier.to_radians() * vue.champ_vertical / CHAMP_REFERENCE_CLAVIER
    }

    fn avancer_clavier(&mut self, vue: Vue, dt: f64, dosage: &Dosage, sens: f64) -> Vue {
        if !self.clavier_tenu && self.vitesse_clavier == 0.0 {
            return vue;
        }
        let visee = if self.clavier_tenu {
            Self::vitesse_visee(vue, dosage, sens)
        } else {
            0.0
        };
        let ecart = visee - self.vitesse_clavier;
        let reduction = (-dt / CONSTANTE_CLAVIER).exp();
        // Intégrale exacte de la vitesse sur le pas.
        let deplacement = visee * dt - ecart * CONSTANTE_CLAVIER * (1.0 - reduction);
        self.vitesse_clavier = visee - ecart * reduction;
        if !self.clavier_tenu && self.vitesse_clavier.abs() < VITESSE_ARRET {
            self.vitesse_clavier = 0.0;
        }
        vue.tourner(deplacement, 0.0)
    }

    fn avancer_rotation(&mut self, vue: Vue, dt: f64) -> Vue {
        let Some(mut rotation) = self.rotation else {
            return vue;
        };
        rotation.ecoule += dt;
        let avancement = rotation.avancement();
        self.rotation = (!rotation.terminee()).then_some(rotation);
        Vue {
            lacet: normaliser_angle(rotation.lacet_depart + rotation.delta_lacet * avancement),
            tangage: (rotation.tangage_depart + rotation.delta_tangage * avancement)
                .clamp(-FRAC_PI_2, FRAC_PI_2),
            champ_vertical: vue.champ_vertical,
        }
    }

    fn avancer_elan(&mut self, vue: Vue, dt: f64, dosage: &Dosage) -> Vue {
        if self.elan == (0.0, 0.0) {
            return vue;
        }
        if dosage.elan <= 0.0 {
            self.elan = (0.0, 0.0);
            return vue;
        }
        let tau = dosage.elan;
        let reduction = (-dt / tau).exp();
        // Déplacement exact : v·τ·(1 − e^(−dt/τ)).
        let duree_utile = tau * (1.0 - reduction);
        let nouvelle = vue.tourner(
            self.elan.0 * facteur_lacet(vue.tangage) * duree_utile,
            self.elan.1 * duree_utile,
        );
        self.elan = (self.elan.0 * reduction, self.elan.1 * reduction);
        if nouvelle.tangage.abs() >= FRAC_PI_2 {
            self.elan.1 = 0.0;
        }
        let vitesse = (self.elan.0 * facteur_lacet(nouvelle.tangage)).hypot(self.elan.1);
        if vitesse < VITESSE_ARRET {
            self.elan = (0.0, 0.0);
        }
        nouvelle
    }

    fn avancer_zoom(&mut self, vue: Vue, dt: f64) -> Vue {
        if self.reste_zoom == 0.0 {
            return vue;
        }
        let part = if self.reste_zoom.abs() < RESTE_ZOOM_MIN {
            self.reste_zoom
        } else {
            self.reste_zoom * (1.0 - (-dt / CONSTANTE_ZOOM).exp())
        };
        self.reste_zoom -= part;
        let zoomee = vue.zoomer(part.exp());
        let en_butee = zoomee.champ_vertical <= CHAMP_MIN || zoomee.champ_vertical >= CHAMP_MAX;
        if en_butee || self.reste_zoom.abs() < RESTE_ZOOM_MIN {
            self.reste_zoom = 0.0;
        }
        zoomee
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAUTEUR: f64 = 300.0;

    fn vue(lacet: f64, tangage: f64, champ: f64) -> Vue {
        Vue {
            lacet: lacet.to_radians(),
            tangage: tangage.to_radians(),
            champ_vertical: champ.to_radians(),
        }
    }

    fn degres(angle: f64) -> f64 {
        angle.to_degrees()
    }

    /// Fait avancer le mouvement pendant `duree` secondes à `cadence` images par seconde.
    fn laisser_passer(mouvement: &mut Mouvement, mut v: Vue, duree: f64, cadence: f64) -> Vue {
        let dosage = Dosage::default();
        for _ in 0..(duree * cadence).round() as usize {
            v = mouvement.avancer(v, 1.0 / cadence, &dosage, 0.0, true);
        }
        v
    }

    #[test]
    fn le_point_saisi_au_centre_reste_sous_le_pointeur() {
        let depart = vue(20.0, 0.0, 60.0);
        let (largeur, rapport) = (600.0, 2.0);
        let mut mouvement = Mouvement::default();
        let avant = depart.direction(0.0, 0.0, rapport);
        let apres = mouvement.glisser(depart, (6.0, 0.0), HAUTEUR, &Dosage::default());
        // Le point central s'est déplacé à l'écran de 6 points vers la droite.
        let (x, y) = apres.position(avant.0, avant.1, rapport).expect("devant");
        let deplacement = x * largeur / 2.0;
        assert!((deplacement - 6.0).abs() < 0.06, "{deplacement}");
        assert!(y.abs() < 1e-9);
        // Vers le bas : le point central descend de 6 points.
        let apres = mouvement.glisser(depart, (0.0, 6.0), HAUTEUR, &Dosage::default());
        let (_, y) = apres.position(avant.0, avant.1, rapport).expect("devant");
        assert!((-y * HAUTEUR / 2.0 - 6.0).abs() < 0.06, "{y}");
    }

    #[test]
    fn l_echelle_du_glisser_ne_depend_que_du_deplacement() {
        // Le delta est le seul paramètre : deux glissers identiques donnent la même rotation, où que l'on saisisse.
        let depart = vue(0.0, 0.0, 60.0);
        let dosage = Dosage::default();
        let a = Mouvement::default().glisser(depart, (10.0, 0.0), HAUTEUR, &dosage);
        let b = Mouvement::default().glisser(depart, (10.0, 0.0), HAUTEUR, &dosage);
        assert_eq!(a, b);
        // Un glisser vers la droite tourne la vue vers la gauche.
        assert!(a.lacet < 0.0);
        // Le double de sensibilité double la rotation.
        let double = Dosage {
            sensibilite: 2.0,
            ..dosage
        };
        let c = Mouvement::default().glisser(depart, (10.0, 0.0), HAUTEUR, &double);
        assert!((c.lacet / a.lacet - 2.0).abs() < 1e-12);
    }

    #[test]
    fn le_lacet_est_divise_par_le_cosinus_du_tangage() {
        let dosage = Dosage::default();
        let plat = Mouvement::default().glisser(vue(0.0, 0.0, 60.0), (10.0, 0.0), HAUTEUR, &dosage);
        let penche =
            Mouvement::default().glisser(vue(0.0, 60.0, 60.0), (10.0, 0.0), HAUTEUR, &dosage);
        assert!((penche.lacet / plat.lacet - 2.0).abs() < 1e-9);
        // Diviseur plafonné à 0,5 : à 80°, pas plus que le double.
        let tres_penche =
            Mouvement::default().glisser(vue(0.0, 80.0, 60.0), (10.0, 0.0), HAUTEUR, &dosage);
        assert!((tres_penche.lacet / plat.lacet - 2.0).abs() < 1e-9);
    }

    /// Angle total parcouru par l'élan après un lâcher à `vitesse` points/s, à une cadence donnée.
    fn distance_elan(cadence: f64) -> f64 {
        let mut mouvement = Mouvement::default();
        let depart = vue(0.0, 0.0, 60.0);
        mouvement.lacher(depart, (-300.0, 0.0), HAUTEUR, &Dosage::default(), false);
        let fin = laisser_passer(&mut mouvement, depart, 3.0, cadence);
        assert!(!mouvement.en_cours(), "l'élan doit s'éteindre");
        fin.lacet
    }

    #[test]
    fn l_elan_parcourt_vitesse_fois_constante_a_toute_cadence() {
        let par_point = radians_par_point(60.0_f64.to_radians(), HAUTEUR);
        let attendu = 300.0 * par_point * 0.30;
        for cadence in [30.0, 60.0, 144.0] {
            let parcouru = distance_elan(cadence);
            assert!(
                (parcouru / attendu - 1.0).abs() < 0.01,
                "{cadence} i/s : {parcouru} au lieu de {attendu}"
            );
        }
    }

    #[test]
    fn pas_d_elan_sous_le_seuil_ni_pendant_une_mesure_ni_sans_dosage() {
        let depart = vue(0.0, 0.0, 60.0);
        let dosage = Dosage::default();
        let mut mouvement = Mouvement::default();
        mouvement.lacher(depart, (30.0, 0.0), HAUTEUR, &dosage, false);
        assert!(!mouvement.en_cours(), "sous 50 points/s");
        mouvement.lacher(depart, (500.0, 0.0), HAUTEUR, &dosage, true);
        assert!(!mouvement.en_cours(), "mesure active");
        let sans = Dosage {
            elan: 0.0,
            ..dosage
        };
        mouvement.lacher(depart, (500.0, 0.0), HAUTEUR, &sans, false);
        assert!(!mouvement.en_cours(), "élan nul");
    }

    #[test]
    fn un_appui_arrete_l_elan() {
        let depart = vue(0.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.lacher(depart, (400.0, 0.0), HAUTEUR, &Dosage::default(), false);
        assert!(mouvement.en_cours());
        mouvement.appuyer();
        assert!(!mouvement.en_cours());
        let apres = mouvement.avancer(depart, 0.016, &Dosage::default(), 0.0, true);
        assert_eq!(apres, depart);
    }

    #[test]
    fn la_vitesse_de_l_elan_est_plafonnee() {
        let mut mouvement = Mouvement::default();
        mouvement.lacher(
            vue(0.0, 0.0, 60.0),
            (-1e6, 0.0),
            HAUTEUR,
            &Dosage::default(),
            false,
        );
        assert!((degres(mouvement.elan.0) - 400.0).abs() < 1e-6);
    }

    #[test]
    fn l_elan_vertical_s_arrete_en_butee() {
        let mut mouvement = Mouvement::default();
        let depart = vue(0.0, 80.0, 60.0);
        // Pointeur qui descend : la vue regarde plus haut.
        mouvement.lacher(depart, (0.0, 800.0), HAUTEUR, &Dosage::default(), false);
        let fin = laisser_passer(&mut mouvement, depart, 2.0, 60.0);
        assert!((fin.tangage - FRAC_PI_2).abs() < 1e-12);
        assert_eq!(mouvement.elan.1, 0.0);
    }

    #[test]
    fn une_touche_breve_tourne_de_quelques_degres_une_longue_en_continu() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 70.0);
        // Un appui d'une image à 60 images/s.
        let mut mouvement = Mouvement::default();
        let mut v = mouvement.avancer(depart, 1.0 / 60.0, &dosage, 1.0, true);
        assert!(mouvement.en_cours());
        for _ in 0..120 {
            v = mouvement.avancer(v, 1.0 / 60.0, &dosage, 0.0, true);
        }
        assert!(!mouvement.en_cours());
        let bref = degres(v.lacet);
        assert!(bref > 0.5 && bref < 5.0, "{bref}");
        // Une seconde tenue vers la gauche : proche de 110°, moins la montée en vitesse.
        let mut mouvement = Mouvement::default();
        let mut v = depart;
        for _ in 0..60 {
            v = mouvement.avancer(v, 1.0 / 60.0, &dosage, -1.0, true);
        }
        let long = -degres(v.lacet);
        assert!(long > 90.0 && long < 110.0, "{long}");
    }

    #[test]
    fn la_rotation_au_clavier_est_plus_lente_quand_on_a_zoome() {
        let dosage = Dosage::default();
        let tourner = |champ: f64| {
            let mut mouvement = Mouvement::default();
            let mut v = vue(0.0, 0.0, champ);
            for _ in 0..30 {
                v = mouvement.avancer(v, 1.0 / 60.0, &dosage, 1.0, true);
            }
            v.lacet
        };
        assert!(tourner(20.0) < tourner(70.0) / 2.0);
    }

    /// Laisse finir la rotation animée.
    fn finir(mouvement: &mut Mouvement, mut v: Vue) -> Vue {
        for _ in 0..200 {
            v = mouvement.avancer(v, 1.0 / 60.0, &Dosage::default(), 0.0, true);
        }
        assert!(!mouvement.en_cours());
        v
    }

    #[test]
    fn deux_quarts_de_tour_font_exactement_un_demi_tour() {
        let dosage = Dosage::default();
        let depart = vue(30.0, 15.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.tourner_de(depart, FRAC_PI_2, &Dosage::default());
        // Le deuxième appui arrive pendant l'animation : il s'ajoute à l'arrivée prévue.
        let milieu = mouvement.avancer(depart, 0.05, &dosage, 0.0, true);
        assert!(milieu.lacet > depart.lacet && milieu.lacet < depart.lacet + FRAC_PI_2);
        mouvement.tourner_de(milieu, FRAC_PI_2, &dosage);
        let fin = finir(&mut mouvement, milieu);
        assert!((normaliser_angle(fin.lacet - depart.lacet - PI)).abs() < 1e-9);
        assert_eq!(fin.tangage, depart.tangage, "le tangage est gardé");
    }

    #[test]
    fn quatre_quarts_de_tour_ramenent_au_cap_de_depart() {
        let dosage = Dosage::default();
        let depart = vue(170.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        let mut v = depart;
        for _ in 0..4 {
            mouvement.tourner_de(v, FRAC_PI_2, &dosage);
            v = mouvement.avancer(v, 0.03, &dosage, 0.0, true);
        }
        let fin = finir(&mut mouvement, v);
        assert!(normaliser_angle(fin.lacet - depart.lacet).abs() < 1e-6);
    }

    #[test]
    fn une_photo_ouverte_pendant_un_quart_de_tour_le_laisse_finir() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.tourner_de(depart, FRAC_PI_2, &dosage);
        let milieu = mouvement.avancer(depart, 0.05, &dosage, 0.0, true);
        // La nouvelle photo a un autre cap : la même direction y a un lacet plus grand de 30°.
        let ecart = 30.0_f64.to_radians();
        let reprise = milieu.tourner(ecart, 0.0);
        mouvement.changer_de_photo(ecart);
        let fin = finir(&mut mouvement, reprise);
        assert!(normaliser_angle(fin.lacet - ecart - FRAC_PI_2).abs() < 1e-9);
    }

    #[test]
    fn la_duree_d_un_quart_de_tour_suit_le_dosage() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.tourner_de(depart, FRAC_PI_2, &Dosage::default());
        let mut v = depart;
        let mut images = 0;
        while mouvement.en_cours() {
            v = mouvement.avancer(v, 0.01, &dosage, 0.0, true);
            images += 1;
        }
        assert!((images as f64 * 0.01 - 0.40).abs() < 0.02, "{images}");
        // Un demi-tour dure √2 fois plus longtemps.
        mouvement.tourner_de(v, PI, &dosage);
        let mut images = 0;
        while mouvement.en_cours() {
            v = mouvement.avancer(v, 0.01, &dosage, 0.0, true);
            images += 1;
        }
        assert!(
            (images as f64 * 0.01 - 0.40 * 2.0_f64.sqrt()).abs() < 0.02,
            "{images}"
        );
    }

    #[test]
    fn le_nord_prend_le_plus_court_chemin_et_remet_le_tangage_a_zero() {
        let cap_photo = 175.0_f64.to_radians();
        // Cap regardé : 175° + 20° = 195° ; le nord (360°) est à 165° vers la droite.
        let depart = vue(20.0, 30.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.regarder_au_nord(depart, cap_photo, &Dosage::default());
        let milieu = mouvement.avancer(depart, 0.1, &Dosage::default(), 0.0, true);
        // Le lacet augmente.
        assert!(milieu.lacet > depart.lacet);
        let fin = finir(&mut mouvement, milieu);
        assert!(normaliser_angle(fin.lacet + cap_photo).abs() < 1e-9);
        assert!(fin.tangage.abs() < 1e-12);
        // Cap regardé 175° - 75° = 100° : le nord est à 100° vers la gauche.
        let depart = vue(-75.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.regarder_au_nord(depart, cap_photo, &Dosage::default());
        let milieu = mouvement.avancer(depart, 0.1, &Dosage::default(), 0.0, true);
        assert!(milieu.lacet < depart.lacet);
        let fin = finir(&mut mouvement, milieu);
        assert!(normaliser_angle(fin.lacet + cap_photo).abs() < 1e-9);
    }

    #[test]
    fn le_nord_deja_regarde_ne_lance_rien() {
        let mut mouvement = Mouvement::default();
        mouvement.regarder_au_nord(
            vue(-30.0, 0.0, 60.0),
            30.0_f64.to_radians(),
            &Dosage::default(),
        );
        assert!(!mouvement.en_cours());
    }

    #[test]
    fn un_demi_tour_retourne_la_vue() {
        let depart = vue(-120.0, 10.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.tourner_de(depart, PI, &Dosage::default());
        let fin = finir(&mut mouvement, depart);
        assert!(normaliser_angle(fin.lacet - depart.lacet - PI).abs() < 1e-9);
    }

    #[test]
    fn un_glisser_interrompt_la_rotation_animee() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.tourner_de(depart, FRAC_PI_2, &Dosage::default());
        let milieu = mouvement.avancer(depart, 0.05, &dosage, 0.0, true);
        let apres = mouvement.glisser(milieu, (0.0, 0.0), HAUTEUR, &dosage);
        assert!(!mouvement.en_cours());
        assert_eq!(apres.lacet, milieu.lacet, "arrêt sur place");
        assert_eq!(finir(&mut mouvement, apres).lacet, milieu.lacet);
    }

    #[test]
    fn une_touche_de_rotation_interrompt_la_rotation_animee() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.tourner_de(depart, FRAC_PI_2, &Dosage::default());
        let milieu = mouvement.avancer(depart, 0.05, &dosage, 0.0, true);
        mouvement.avancer(milieu, 0.016, &dosage, -1.0, true);
        assert!(mouvement.rotation.is_none());
    }

    #[test]
    fn le_zoom_des_appuis_s_ajoute_et_reste_borne() {
        let mut mouvement = Mouvement::default();
        let depart = vue(0.0, 0.0, 80.0);
        mouvement.zoomer_de(FACTEUR_ZOOM_APPUI);
        mouvement.zoomer_de(FACTEUR_ZOOM_APPUI);
        let fin = laisser_passer(&mut mouvement, depart, 2.0, 60.0);
        assert!(!mouvement.en_cours());
        assert!((fin.champ_vertical * 2.25 / depart.champ_vertical - 1.0).abs() < 1e-3);
        // Beaucoup d'appuis : on s'arrête au champ minimal, puis le reste est oublié.
        for _ in 0..20 {
            mouvement.zoomer_de(FACTEUR_ZOOM_APPUI);
        }
        let fin = laisser_passer(&mut mouvement, fin, 3.0, 60.0);
        assert_eq!(fin.champ_vertical, CHAMP_MIN);
        assert!(!mouvement.en_cours());
        let mut mouvement = Mouvement::default();
        mouvement.zoomer_de(1.0 / FACTEUR_ZOOM_APPUI.powi(30));
        let arriere = laisser_passer(&mut mouvement, fin, 3.0, 60.0);
        assert_eq!(arriere.champ_vertical, CHAMP_MAX);
    }

    #[test]
    fn le_mouvement_en_cours_redevient_faux() {
        let mut mouvement = Mouvement::default();
        assert!(!mouvement.en_cours());
        mouvement.zoomer_de(1.5);
        assert!(mouvement.en_cours());
        laisser_passer(&mut mouvement, vue(0.0, 0.0, 60.0), 2.0, 60.0);
        assert!(!mouvement.en_cours());
    }

    #[test]
    fn une_photo_non_panoramique_ignore_rotation_clavier_et_elan() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 60.0);
        let mut mouvement = Mouvement::default();
        mouvement.lacher(depart, (400.0, 0.0), HAUTEUR, &dosage, false);
        mouvement.tourner_de(depart, FRAC_PI_2, &dosage);
        let apres = mouvement.avancer(depart, 0.016, &dosage, 1.0, false);
        assert_eq!(apres, depart);
        assert!(!mouvement.en_cours());
        // Le zoom reste possible.
        mouvement.zoomer_de(1.5);
        let apres = mouvement.avancer(depart, 0.016, &dosage, 0.0, false);
        assert!(apres.champ_vertical < depart.champ_vertical);
    }

    #[test]
    fn un_pas_trop_long_est_ramene_a_cinquante_millisecondes() {
        let dosage = Dosage::default();
        let depart = vue(0.0, 0.0, 70.0);
        let a = Mouvement::default().avancer(depart, 5.0, &dosage, 1.0, true);
        let b = Mouvement::default().avancer(depart, 0.05, &dosage, 1.0, true);
        assert_eq!(a, b);
    }
}
