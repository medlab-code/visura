// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! État applicatif de la couche SIG : import/export non bloquant (GeoJSON, Shapefile, CSV), altimétrie sol LiDAR HD,
//! dessin sur la carte, projection et recalage interactif dans la photo Panoramax.

pub mod confirmation_sig;
pub mod couche_de_dossier;
pub mod fiche_sig;
pub mod objets_du_releve;
pub mod panneau_sig;
pub mod sig_gestes;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::f64::consts::FRAC_PI_2;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coeur::calage::Calage;
use coeur::sig::csv::{ecrire_csv, lire_csv};
use coeur::sig::geojson::{ecrire_geojson, lire_geojson, premier_sommet_entite};
use coeur::sig::projection::{
    MAX_POINTS_SOL_PAR_PHOTO, MarquePhoto, PhotoDeProjection, TypeMarque, altitudes_lues, cle_sol,
    directions_objet, parties_geometrie, points_proches_sans_z, premiere_direction_sans_recalage,
    projeter_dans_photo,
};
use coeur::sig::shapefile::{lire_shapefile, lire_shapefile_zip};
use coeur::sig::style::{
    FiltreAttribut, OperateurFiltre, ReglageEtiquette, StyleCalcule, StyleCouche, StyleObjet,
    calculer_style, eclaircir,
};
use coeur::sig::{CoucheSig, Crs, Geometrie, ObjetSig, PointGeo, Recalage, Valeur, est_uuid};
use coeur::vue::normaliser_angle;
use eframe::egui::{
    Align2, Color32, Context, CursorIcon, FontId, Key, Modifiers, Painter, Pos2, Rect, Response,
    Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use geo::geodesie::{EmpriseWgs84, LonLat};
use interface::tache::Tache;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::altimetrie::altitudes_sol;
use services::fichier::ecrire_atomique;
use services::panoramax::Photo;
use walkers::Projector;

use crate::carte::projeter;
use crate::carte::remplissage::{maillage_des_trapezes_dans, maillage_du_polygone};
use crate::carte::tuiles_vectorielles::{Cadrage, PointMercator, en_mercator};
use crate::enregistrer_sous::{dialogue_fichier, enregistrer_sous};
use crate::historique::Historique;
use crate::mesures::dessin_hauteur::{Cadre, projeter_sur_segment};
use crate::mesures::mesure_hauteur::hauteur_camera;
use crate::mesures::preparation::Preparations;
use crate::sig::objets_du_releve::{ChampsDuReleve, ValeursEcrites};
use crate::sig::sig_gestes::GesteSig;

const RAYON_CLIC_MARQUE_PX: f32 = 12.0;
/// Tolérances du clic sur la carte. Celle des traits est courte : ils longent souvent les lignes de photos.
const RAYON_CLIC_POINT_CARTE_PX: f32 = 10.0;
const RAYON_CLIC_TRAIT_CARTE_PX: f32 = 5.0;
/// Un objet juste hors de la carte se dessine encore : son point ou son trait peut y dépasser.
const MARGE_DESSIN_PX: f32 = 12.0;
const PAS_FLECHE_DEG: f64 = 0.1;
const PAS_FLECHE_RAPIDE_DEG: f64 = 0.5;
const ZOOM_ETIQUETTES_CARTE: f64 = 16.0;

/// Identité de la prochaine couche chargée.
static PROCHAINE_COUCHE: AtomicU64 = AtomicU64::new(1);

/// Texte en cours de frappe dans le champ d'un attribut : la valeur n'est interprétée qu'une fois la saisie finie.
struct SaisieAttribut {
    index_objet: usize,
    colonne: String,
    texte: String,
}

/// Couche SIG chargée en mémoire avec son style, son filtre et son cache d'altitudes sol.
pub struct CoucheChargee {
    pub couche: CoucheSig,
    pub nom: String,
    pub chemin_geojson: Option<PathBuf>,
    pub modifiee: bool,
    pub visible: bool,
    pub style: StyleCouche,
    pub filtre: FiltreAttribut,
    pub cache_style: StyleCalcule,
    /// Emprise de chaque objet, pour écarter vite ceux qui sont hors de vue.
    emprises: Vec<Option<EmpriseWgs84>>,
    /// Objets visibles, avec la recherche qui les a donnés ; `None` : à refaire.
    visibles: Option<(String, Arc<[usize]>)>,
    pub objet_selectionne: Option<usize>,
    pub ajout_sur_carte: bool,
    pub recherche: String,
    pub champs_fiche: Vec<(String, bool)>,
    pub altitudes_sol: HashMap<(i64, i64), Option<f64>>,
    pub altitudes_demandees: HashSet<(i64, i64)>,
    /// L'utilisateur, ou le relevé qui l'a créée, a dit que les objets relevés y vont.
    recoit_le_releve: bool,
    /// Distingue cette couche de toute autre chargée avant ou après elle, dont les objets ont les mêmes numéros.
    identite: u64,
    valeurs_ecrites: ValeursEcrites,
    donnees_a_sauver: bool,
    saisie: Option<SaisieAttribut>,
    /// Gestes sur les objets : ajout, suppression, attribut, recalage.
    historique: Historique<GesteSig>,
    /// Nombre de modifications : dit si la couche a changé pendant un enregistrement.
    revision: u64,
    /// Cache des trapèzes de polygones en Mercator local, invalidé quand `revision` change.
    maillages: RefCell<CacheMaillages>,
}

type CacheMaillages = (u64, HashMap<(usize, usize), Option<MaillagePolygone>>);

/// Facteur d'échelle entre Mercator normalisé `[0, 1]` et les coordonnées `f32` locales d'un polygone.
const ECHELLE_MERCATOR_LOCALE: f64 = 1.0e6;

/// Trapèzes d'un polygone précalculés une fois en coordonnées Mercator locales.
struct MaillagePolygone {
    origine: PointMercator,
    trapezes: Vec<[[f32; 2]; 4]>,
}

impl MaillagePolygone {
    fn calculer(anneaux: &[Vec<PointGeo>]) -> Option<Self> {
        let mut mercator: Vec<Vec<PointMercator>> = Vec::new();
        let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
        let mut max_y = f64::NEG_INFINITY;
        for anneau in anneaux.iter().filter(|a| a.len() >= 3) {
            let mut pts = Vec::with_capacity(anneau.len());
            for p in anneau {
                if !p.lon.is_finite() || !p.lat.is_finite() || p.lat.abs() > 85.0 {
                    return None;
                }
                let m = en_mercator(p.lon_lat());
                min_x = min_x.min(m.x);
                min_y = min_y.min(m.y);
                max_y = max_y.max(m.y);
                pts.push(m);
            }
            mercator.push(pts);
        }
        if mercator.is_empty() || !min_x.is_finite() || !min_y.is_finite() {
            return None;
        }
        let origine = PointMercator { x: min_x, y: min_y };
        let locaux: Vec<Vec<[f32; 2]>> = mercator
            .into_iter()
            .map(|anneau| {
                anneau
                    .into_iter()
                    .map(|m| {
                        [
                            ((m.x - origine.x) * ECHELLE_MERCATOR_LOCALE) as f32,
                            ((m.y - origine.y) * ECHELLE_MERCATOR_LOCALE) as f32,
                        ]
                    })
                    .collect()
            })
            .collect();
        let hauteur = ((max_y - min_y) * ECHELLE_MERCATOR_LOCALE) as f32;
        let trapezes = coeur::sig::remplissage::trapezes(&locaux, 0.0, hauteur);
        Some(Self { origine, trapezes })
    }
}

impl CoucheChargee {
    fn nouvelle(couche: CoucheSig, nom: String, chemin_geojson: Option<PathBuf>) -> Self {
        let mut style = StyleCouche::default();
        if let Some(col_id) = couche
            .colonnes
            .iter()
            .find(|c| c.eq_ignore_ascii_case("id"))
        {
            style.etiquette_carte = col_id.clone();
        }
        let filtre = FiltreAttribut::default();
        let cache_style = calculer_style(&couche, &style, &filtre);
        let emprises = couche.emprises();
        Self {
            couche,
            nom,
            chemin_geojson,
            modifiee: false,
            visible: true,
            style,
            filtre,
            cache_style,
            objet_selectionne: None,
            ajout_sur_carte: false,
            recherche: String::new(),
            champs_fiche: Vec::new(),
            emprises,
            visibles: None,
            altitudes_sol: HashMap::new(),
            altitudes_demandees: HashSet::new(),
            recoit_le_releve: false,
            identite: PROCHAINE_COUCHE.fetch_add(1, Ordering::Relaxed),
            valeurs_ecrites: ValeursEcrites::default(),
            donnees_a_sauver: true,
            saisie: None,
            historique: Historique::default(),
            revision: 0,
            maillages: RefCell::new((0, HashMap::new())),
        }
    }

    /// Marque la couche comme modifiée (active « Enregistrer » et planifie la sauvegarde de session).
    pub fn marquer_modifiee(&mut self) {
        self.modifiee = true;
        self.donnees_a_sauver = true;
        self.revision += 1;
    }

    /// Couche et état où elle est : dit si elle a été remplacée ou modifiée entre deux instants.
    fn etat(&self) -> (u64, u64) {
        (self.identite, self.revision)
    }

    /// Texte à montrer dans le champ d'un attribut : la frappe en cours, sinon la valeur complète.
    pub fn texte_attribut(&self, index_objet: usize, colonne: &str) -> String {
        if let Some(s) = &self.saisie
            && s.index_objet == index_objet
            && s.colonne == colonne
        {
            return s.texte.clone();
        }
        self.couche
            .objets
            .get(index_objet)
            .and_then(|o| o.attributs.get(colonne))
            .map(Valeur::texte_saisie)
            .unwrap_or_default()
    }

    /// Retient la frappe en cours dans le champ d'un attribut, sans l'interpréter.
    pub fn saisir_attribut(&mut self, index_objet: usize, colonne: &str, texte: String) {
        self.saisie = Some(SaisieAttribut {
            index_objet,
            colonne: colonne.to_owned(),
            texte,
        });
    }

    /// Écrit la frappe en cours dans la couche ; le champ garde son texte tel quel.
    pub fn appliquer_saisie(&mut self) {
        let Some(s) = &self.saisie else { return };
        let valeur = Valeur::depuis_texte_saisi(&s.texte);
        let (index_objet, colonne) = (s.index_objet, s.colonne.clone());
        self.poser_attribut(index_objet, &colonne, valeur);
    }

    /// La couche telle qu'elle serait si la frappe en cours se terminait là ; `None` si elle n'y change rien.
    fn couche_avec_la_saisie(&self) -> Option<CoucheSig> {
        let saisie = self.saisie.as_ref()?;
        let valeur = Valeur::depuis_texte_saisi(&saisie.texte);
        let actuels = &self.couche.objets.get(saisie.index_objet)?.attributs;
        if *actuels.get(&saisie.colonne).unwrap_or(&Valeur::Nulle) == valeur {
            return None;
        }
        let mut couche = self.couche.clone();
        couche.objets[saisie.index_objet]
            .attributs
            .insert(saisie.colonne.clone(), valeur);
        couche.assurer_colonne(&saisie.colonne);
        Some(couche)
    }

    /// Fin de la frappe : la valeur est écrite et le champ montre la valeur retenue.
    pub fn terminer_saisie(&mut self) {
        self.appliquer_saisie();
        self.saisie = None;
    }

    /// Termine la frappe d'un objet qui n'est plus sélectionné.
    pub fn terminer_saisie_ailleurs(&mut self) {
        if let Some(s) = &self.saisie
            && self.objet_selectionne != Some(s.index_objet)
        {
            self.terminer_saisie();
        }
    }

    /// Donne sa valeur à un attribut ; sans effet si elle ne change pas.
    pub fn poser_attribut(&mut self, index_objet: usize, colonne: &str, valeur: Valeur) {
        let Some(objet) = self.couche.objets.get(index_objet) else {
            return;
        };
        if *objet.attributs.get(colonne).unwrap_or(&Valeur::Nulle) == valeur {
            return;
        }
        self.retenir_objet(index_objet);
        self.couche.objets[index_objet]
            .attributs
            .insert(colonne.to_owned(), valeur);
        self.couche.assurer_colonne(colonne);
        self.marquer_modifiee();
        self.recalculer();
    }

    /// Retient l'objet avant de le modifier ; rend le numéro du geste.
    fn retenir_objet(&mut self, index: usize) -> Option<u64> {
        let geste = GesteSig::rendre(&self.couche, index)?;
        Some(self.historique.retenir(geste))
    }

    /// Fait un geste de l'historique et rend son inverse.
    fn echanger(&mut self, geste: GesteSig) -> GesteSig {
        let (inverse, selection) = geste.appliquer(&mut self.couche);
        self.objet_selectionne = selection;
        self.marquer_modifiee();
        self.recalculer();
        inverse
    }

    /// Refait ce qui se déduit des objets, du style et du filtre : à appeler après tout changement de l'un d'eux.
    pub fn recalculer(&mut self) {
        self.cache_style = calculer_style(&self.couche, &self.style, &self.filtre);
        self.emprises = self.couche.emprises();
        self.visibles = None;
        if let Some(sel) = self.objet_selectionne
            && sel >= self.couche.objets.len()
        {
            self.objet_selectionne = None;
        }
    }

    /// Indices des objets visibles (filtrés par légende, attribut et champ de recherche), cherchés seulement si la
    /// recherche ou la couche a changé.
    pub fn indices_visibles(&mut self) -> Arc<[usize]> {
        if let Some((recherche, indices)) = &self.visibles
            && *recherche == self.recherche
        {
            return Arc::clone(indices);
        }
        let indices: Arc<[usize]> = self.chercher_les_visibles().into();
        self.visibles = Some((self.recherche.clone(), Arc::clone(&indices)));
        indices
    }

    fn chercher_les_visibles(&self) -> Vec<usize> {
        let q = self.recherche.trim().to_lowercase();
        let correspond = |objet: &ObjetSig| {
            q.is_empty()
                || objet.id.to_string().contains(&q)
                || objet
                    .attributs
                    .values()
                    .any(|v| v.formater().to_lowercase().contains(&q))
        };
        self.objets_affiches()
            .filter(|(_, objet, _)| correspond(objet))
            .map(|(index, ..)| index)
            .collect()
    }

    /// Objets que la légende et le filtre laissent voir, avec leur indice et leur style.
    fn objets_affiches(&self) -> impl Iterator<Item = (usize, &ObjetSig, &StyleObjet)> {
        let styles = &self.cache_style.objets;
        let objets = self.couche.objets.iter().zip(styles).enumerate();
        objets
            .filter(|(_, (_, style))| style.visible)
            .map(|(index, (objet, style))| (index, objet, style))
    }

    /// Vrai si l'emprise de l'objet touche `zone` à l'écran.
    fn touche(&self, index: usize, projector: &Projector, zone: Rect) -> bool {
        let Some(e) = self.emprises.get(index).copied().flatten() else {
            return false;
        };
        let coin = |lon, lat| projeter(projector, LonLat { lon, lat });
        Rect::from_two_pos(coin(e.lon_min, e.lat_min), coin(e.lon_max, e.lat_max)).intersects(zone)
    }

    /// Titre court d'un objet pour la liste de parcours : son étiquette de carte, sinon sa première colonne, sinon son
    /// type.
    pub fn titre_objet(&self, index: usize) -> String {
        let Some(objet) = self.couche.objets.get(index) else {
            return String::new();
        };
        let numero = index + 1;
        let style = self.cache_style.objets.get(index);
        if let Some(style) = style.filter(|s| !s.etiquette_carte.is_empty()) {
            return format!("#{numero} — {}", style.etiquette_carte);
        }
        let premiere_colonne = self.couche.colonnes.first();
        let texte = premiere_colonne
            .and_then(|colonne| objet.attributs.get(colonne))
            .map(Valeur::formater)
            .filter(|texte| !texte.is_empty());
        match texte {
            Some(texte) => format!("#{numero} — {texte}"),
            None => format!("#{numero} ({})", objet.geometrie.nom_type()),
        }
    }
}

/// Objet en cours de recalage manuel dans la photo affichée.
#[derive(Clone, Debug)]
struct RecalageEnCours {
    index_objet: usize,
    id_photo: String,
    decalage_initial: Option<Recalage>,
    /// Geste de l'historique qui couvre tout ce recalage, une fois l'objet déplacé.
    geste: Option<u64>,
    /// Le sol sous la caméra et sous l'objet est lu : avant, un recalage serait faux dès l'arrivée des altitudes.
    sol_lu: bool,
}

/// Action qui perd du travail, à confirmer avant de l'exécuter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionSensible {
    Retirer,
    Importer,
    ImporterChemins(Vec<PathBuf>),
    Supprimer(usize),
}

enum ResultatFichier {
    Import {
        couche: CoucheSig,
        nom: String,
        chemin_geojson: Option<PathBuf>,
    },
    Enregistre {
        chemin: Option<PathBuf>,
        nom: Option<String>,
        message: String,
        revision: u64,
    },
    Exporte(String),
}

type TacheAltitudes = Tache<Result<Vec<(LonLat, Option<f64>)>, String>>;

/// Gestionnaire SIG de l'application.
#[derive(Default)]
pub struct SessionSig {
    couche: Option<CoucheChargee>,
    tache_fichier: Option<Tache<Result<Option<ResultatFichier>, String>>>,
    /// État, au lancement d'un import, de la couche qu'il doit remplacer.
    couche_a_remplacer: Option<(u64, u64)>,
    tache_altitudes: Option<TacheAltitudes>,
    /// Écriture de la couche de la séance ; rend vrai si elle a réussi.
    sauvegarde: Option<JoinHandle<bool>>,
    cles_altitudes_en_vol: Vec<(i64, i64)>,
    prochain_essai_altitudes: Option<Instant>,
    message: Option<String>,
    emprise_a_cadrer: Option<EmpriseWgs84>,
    recalage_photo: Option<RecalageEnCours>,
    demande_fiche_objet: Option<usize>,
    a_confirmer: Option<ActionSensible>,
    /// Réglages d'une couche de la séance précédente restée illisible : gardés avec son fichier.
    reglages_non_restaures: Option<String>,
    pub champs_du_releve: ChampsDuReleve,
    gestes_bloques: bool,
}

impl SessionSig {
    /// Séance où une couche est déjà chargée, pour les essais.
    #[cfg(test)]
    pub fn avec_couche(couche: CoucheSig) -> Self {
        Self {
            couche: Some(CoucheChargee::nouvelle(couche, "essai".to_owned(), None)),
            ..Self::default()
        }
    }

    pub fn couche(&self) -> Option<&CoucheChargee> {
        self.couche.as_ref()
    }

    pub fn couche_mut(&mut self) -> Option<&mut CoucheChargee> {
        self.couche.as_mut()
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn en_cours_fichier(&self) -> bool {
        self.tache_fichier.is_some()
    }

    pub fn ajout_sur_carte_actif(&self) -> bool {
        self.couche
            .as_ref()
            .is_some_and(|c| c.visible && c.ajout_sur_carte)
    }

    pub fn nombre_objets(&self) -> usize {
        self.couche.as_ref().map_or(0, |c| c.couche.objets.len())
    }

    pub fn prendre_emprise_a_cadrer(&mut self) -> Option<EmpriseWgs84> {
        self.emprise_a_cadrer.take()
    }

    pub fn prendre_demande_fiche_objet(&mut self) -> Option<usize> {
        self.demande_fiche_objet.take()
    }

    /// Action en attente de confirmation.
    pub fn a_confirmer(&self) -> Option<&ActionSensible> {
        self.a_confirmer.as_ref()
    }

    /// Action dont la confirmation vient d'être donnée ou refusée.
    pub fn prendre_a_confirmer(&mut self) -> Option<ActionSensible> {
        self.a_confirmer.take()
    }

    /// Rend l'action si elle peut s'exécuter tout de suite ; sinon la garde en attente de confirmation. Une
    /// suppression se confirme toujours ; le retrait ou le remplacement, si la couche a des modifications à enregistrer.
    pub fn autoriser(&mut self, action: ActionSensible) -> Option<ActionSensible> {
        let modifiee = self.couche.as_ref().is_some_and(|c| c.modifiee);
        if modifiee || matches!(action, ActionSensible::Supprimer(_)) {
            self.a_confirmer = Some(action);
            return None;
        }
        Some(action)
    }

    /// Affiche `message` dans l'onglet « SIG ».
    pub fn signaler(&mut self, message: &str) {
        self.message = Some(message.to_owned());
    }

    /// Écrit la frappe en cours dans la couche, avant un export ou une fiche.
    pub fn appliquer_saisie(&mut self) {
        if let Some(c) = &mut self.couche {
            c.appliquer_saisie();
        }
    }

    /// Objet sélectionné à supprimer, si la touche Suppr vient d'être pressée et que la couche est affichée.
    pub fn suppression_au_clavier(&self, contexte: &Context) -> Option<usize> {
        let couche = self.couche.as_ref().filter(|c| c.visible)?;
        let index = couche.objet_selectionne?;
        contexte
            .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete))
            .then_some(index)
    }

    /// Supprime un objet. Les indices des suivants changent : recalage et frappe en cours sont abandonnés.
    pub fn supprimer_objet(&mut self, index: usize) {
        self.recalage_photo = None;
        if let Some(c) = &mut self.couche {
            c.saisie = None;
            if let Some(geste) = GesteSig::remettre(&c.couche, index) {
                c.historique.retenir(geste);
                c.couche.supprimer_objet(index);
                c.objet_selectionne = None;
                c.marquer_modifiee();
                c.recalculer();
            }
        }
    }

    /// Numéro du dernier geste, pour l'ordre avec les mesures (voir [`crate::historique`]).
    pub fn dernier_geste(&self) -> Option<u64> {
        self.couche.as_ref()?.historique.dernier_fait()
    }

    /// Numéro du geste que `refaire` rendrait.
    pub fn geste_a_refaire(&self) -> Option<u64> {
        self.couche.as_ref()?.historique.prochain_a_refaire()
    }

    /// Annuler et refaire sont refusés tant que des fiches PDF, qui désignent les objets par leur rang, sont en préparation.
    pub fn bloquer_les_gestes(&mut self, bloques: bool) {
        self.gestes_bloques = bloques;
    }

    pub fn gestes_bloques(&self) -> bool {
        self.gestes_bloques
    }

    /// Annule le dernier geste sur les objets ; une frappe en cours est d'abord écrite, et c'est elle qui est annulée.
    pub fn annuler(&mut self) {
        if let Some(c) = self.couche_sans_geste_en_cours() {
            let mut historique = std::mem::take(&mut c.historique);
            historique.annuler(|geste| c.echanger(geste));
            c.historique = historique;
        }
    }

    /// Refait le dernier geste annulé.
    pub fn refaire(&mut self) {
        if let Some(c) = self.couche_sans_geste_en_cours() {
            let mut historique = std::mem::take(&mut c.historique);
            historique.refaire(|geste| c.echanger(geste));
            c.historique = historique;
        }
    }

    /// La couche, une fois finis le recalage et la frappe en cours : les indices d'objets peuvent changer ensuite.
    fn couche_sans_geste_en_cours(&mut self) -> Option<&mut CoucheChargee> {
        self.recalage_photo = None;
        self.a_confirmer = None;
        let c = self.couche.as_mut()?;
        c.terminer_saisie();
        Some(c)
    }

    pub fn recalage_en_cours(&self) -> bool {
        self.recalage_photo.is_some()
    }

    /// Fin du recalage, sa dernière position gardée.
    pub fn terminer_recalage(&mut self) {
        self.recalage_photo = None;
    }

    /// Consigne à afficher sur la photo pendant un recalage.
    pub fn consigne_recalage(&self) -> Option<&'static str> {
        self.recalage_photo.as_ref().map(|rec| {
            if rec.sol_lu {
                "Recalage : cliquez la vraie place, flèches pour ajuster, Entrée ou Échap"
            } else {
                "Recalage : altitude du sol en cours de lecture…"
            }
        })
    }

    /// Relève les tâches de fond terminées (import, export, altimétrie).
    pub fn relever(&mut self) {
        if let Some(tache) = &mut self.tache_fichier {
            if let Some(res) = tache.relever() {
                self.tache_fichier = None;
                match res {
                    Ok(Some(ResultatFichier::Import {
                        couche,
                        nom,
                        chemin_geojson,
                    })) => self.recevoir_l_import(couche, nom, chemin_geojson),
                    Ok(Some(ResultatFichier::Enregistre {
                        chemin,
                        nom,
                        message,
                        revision,
                    })) => {
                        if let Some(c) = &mut self.couche {
                            // Modifiée pendant l'écriture : ces changements restent à enregistrer.
                            c.modifiee = c.revision != revision;
                            if let Some(p) = chemin {
                                c.chemin_geojson = Some(p);
                            }
                            if let Some(n) = nom {
                                c.nom = n;
                            }
                        }
                        self.message = Some(message);
                    }
                    Ok(Some(ResultatFichier::Exporte(msg))) => {
                        self.message = Some(msg);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.message = Some(format!("Erreur SIG : {e}"));
                    }
                }
            } else if !tache.en_cours() {
                self.tache_fichier = None;
                self.message = Some("L'opération sur le fichier s'est interrompue.".to_owned());
            }
        }

        if let Some(tache) = &mut self.tache_altitudes {
            if let Some(res) = tache.relever() {
                self.tache_altitudes = None;
                let en_vol = std::mem::take(&mut self.cles_altitudes_en_vol);
                if let Some(c) = &mut self.couche {
                    for cle in en_vol {
                        c.altitudes_demandees.remove(&cle);
                    }
                    match res {
                        Ok(points) => {
                            const ALTITUDES_SOL_MAX: usize = 4_000;
                            if c.altitudes_sol.len().saturating_add(points.len())
                                > ALTITUDES_SOL_MAX
                            {
                                c.altitudes_sol.clear();
                                c.altitudes_demandees.clear();
                            }
                            for (pos, z) in points {
                                c.altitudes_sol.insert(cle_sol(pos.lon, pos.lat), z);
                            }
                            self.prochain_essai_altitudes = None;
                        }
                        Err(_) => {
                            self.prochain_essai_altitudes =
                                Some(Instant::now() + Duration::from_secs(2));
                        }
                    }
                }
            } else if !tache.en_cours() {
                self.tache_altitudes = None;
                let en_vol = std::mem::take(&mut self.cles_altitudes_en_vol);
                if let Some(c) = &mut self.couche {
                    for cle in en_vol {
                        c.altitudes_demandees.remove(&cle);
                    }
                }
                self.prochain_essai_altitudes = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    /// Pose la couche importée, sauf si celle qu'elle doit remplacer a changé depuis : son travail serait perdu.
    fn recevoir_l_import(
        &mut self,
        couche: CoucheSig,
        nom: String,
        chemin_geojson: Option<PathBuf>,
    ) {
        let a_perdre = self
            .couche
            .as_ref()
            .is_some_and(|c| c.modifiee && Some(c.etat()) != self.couche_a_remplacer);
        if a_perdre {
            self.message = Some(format!(
                "{nom} n'a pas été importé : la couche chargée a changé entre-temps. Enregistrez-la, puis importez de nouveau."
            ));
            return;
        }
        let emprise = couche.emprise();
        let nb = couche.objets.len();
        let nb_ignores = couche.nb_ignores;
        let crs = couche.crs_origine.nom();
        self.remplacer_la_couche(CoucheChargee::nouvelle(couche, nom.clone(), chemin_geojson));
        self.emprise_a_cadrer = emprise;
        let ignores = match nb_ignores {
            0 => String::new(),
            1 => " ; 1 objet sans position lisible, non affiché".to_owned(),
            n => format!(" ; {n} objets sans position lisible, non affichés"),
        };
        self.message = Some(format!(
            "{nom} importé ({nb} objet{}, {crs}{ignores}).",
            if nb > 1 { "s" } else { "" }
        ));
    }

    /// Ouvre la fenêtre de choix de fichier pour importer une couche SIG.
    pub fn lancer_import(
        &mut self,
        ctx: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
    ) {
        if self.tache_fichier.is_some() {
            return;
        }
        let mut dialogue = dialogue_fichier(fenetre)
            .set_title("Importer une couche SIG")
            .add_filter(
                "Couches SIG (GeoJSON, Shapefile, CSV)",
                &[
                    "geojson", "json", "zip", "shp", "dbf", "prj", "cpg", "csv", "txt",
                ],
            );
        if let Some(dossier) = dossier_defaut() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
        self.couche_a_remplacer = self.couche.as_ref().map(CoucheChargee::etat);
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            let Some(chemins) = dialogue.pick_files() else {
                return Ok(None);
            };
            charger_chemins(chemins).map(Some)
        }));
    }

    /// Importe une liste de chemins (glisser-déposer ou sélection).
    pub fn importer_chemins(&mut self, ctx: &Context, chemins: Vec<PathBuf>) {
        if self.tache_fichier.is_some() || chemins.is_empty() {
            return;
        }
        self.message = None;
        self.couche_a_remplacer = self.couche.as_ref().map(CoucheChargee::etat);
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            charger_chemins(chemins).map(Some)
        }));
    }

    /// Enregistre les modifications dans le GeoJSON d'origine (ou « Enregistrer sous » sinon).
    pub fn lancer_enregistrement(
        &mut self,
        ctx: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
    ) {
        if self.tache_fichier.is_some() {
            return;
        }
        let Some(c) = &self.couche else {
            return;
        };
        let contenu = match ecrire_geojson(&c.couche) {
            Ok(s) => s,
            Err(e) => {
                self.message = Some(format!("Erreur d'enregistrement : {e}"));
                return;
            }
        };
        let revision = c.revision;
        let chemin_existant = c.chemin_geojson.clone();
        let nom_propose = format!("{}.geojson", base_nom(&c.nom));
        let dialogue = if chemin_existant.is_none() {
            let mut d = dialogue_fichier(fenetre)
                .set_title("Enregistrer la couche en GeoJSON")
                .set_file_name(&nom_propose)
                .add_filter("GeoJSON", &["geojson"]);
            if let Some(dossier) = dossier_defaut() {
                d = d.set_directory(dossier);
            }
            Some(d)
        } else {
            None
        };
        self.message = None;
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            if let Some(chemin) = chemin_existant {
                ecrire_atomique(&chemin, contenu.as_bytes())?;
                let nom = nom_fichier(&chemin);
                Ok(Some(ResultatFichier::Enregistre {
                    chemin: None,
                    nom: None,
                    message: format!("Couche enregistrée dans « {nom} »."),
                    revision,
                }))
            } else if let Some(d) = dialogue {
                let Some(chemin) = enregistrer_sous(d, "geojson", || Ok(contenu.into_bytes()))?
                else {
                    return Ok(None);
                };
                let nom = nom_fichier(&chemin);
                Ok(Some(ResultatFichier::Enregistre {
                    chemin: Some(chemin),
                    nom: Some(nom.clone()),
                    message: format!("Couche enregistrée dans « {nom} »."),
                    revision,
                }))
            } else {
                Ok(None)
            }
        }));
    }

    /// Exporte la couche en GeoJSON (`<nom>-recale.geojson`).
    pub fn lancer_export_geojson(
        &mut self,
        ctx: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
    ) {
        if self.tache_fichier.is_some() {
            return;
        }
        let Some(c) = &self.couche else {
            return;
        };
        let contenu = match ecrire_geojson(&c.couche) {
            Ok(s) => s,
            Err(e) => {
                self.message = Some(format!("Erreur d'export GeoJSON : {e}"));
                return;
            }
        };
        let nom_propose = format!("{}-recale.geojson", base_nom(&c.nom));
        let mut dialogue = dialogue_fichier(fenetre)
            .set_title("Exporter la couche en GeoJSON")
            .set_file_name(&nom_propose)
            .add_filter("GeoJSON", &["geojson"]);
        if let Some(dossier) = dossier_defaut() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            let Some(chemin) = enregistrer_sous(dialogue, "geojson", || Ok(contenu.into_bytes()))?
            else {
                return Ok(None);
            };
            Ok(Some(ResultatFichier::Exporte(format!(
                "GeoJSON exporté : {}",
                nom_fichier(&chemin)
            ))))
        }));
    }

    /// Exporte la couche en CSV (`<nom>.csv`).
    pub fn lancer_export_csv(
        &mut self,
        ctx: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
    ) {
        if self.tache_fichier.is_some() {
            return;
        }
        let Some(c) = &self.couche else {
            return;
        };
        let contenu = ecrire_csv(&c.couche);
        let nom_propose = format!("{}.csv", base_nom(&c.nom));
        let mut dialogue = dialogue_fichier(fenetre)
            .set_title("Exporter la couche en CSV")
            .set_file_name(&nom_propose)
            .add_filter("CSV", &["csv"]);
        if let Some(dossier) = dossier_defaut() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            let Some(chemin) = enregistrer_sous(dialogue, "csv", || Ok(contenu.into_bytes()))?
            else {
                return Ok(None);
            };
            Ok(Some(ResultatFichier::Exporte(format!(
                "CSV exporté : {}",
                nom_fichier(&chemin)
            ))))
        }));
    }

    /// Pose une autre couche, et oublie ce qui désignait un objet de l'ancienne.
    fn remplacer_la_couche(&mut self, chargee: CoucheChargee) {
        self.couche = Some(chargee);
        self.tache_altitudes = None;
        self.cles_altitudes_en_vol.clear();
        self.prochain_essai_altitudes = None;
        self.recalage_photo = None;
        self.a_confirmer = None;
        self.demande_fiche_objet = None;
    }

    /// Retire la couche chargée.
    pub fn retirer(&mut self) {
        self.couche = None;
        self.tache_altitudes = None;
        self.cles_altitudes_en_vol.clear();
        self.prochain_essai_altitudes = None;
        self.recalage_photo = None;
        self.a_confirmer = None;
        self.message = None;
    }

    /// Sélectionne un objet cliqué sur la carte ; un recalage en cours s'arrête, sa position gardée.
    pub fn selectionner(&mut self, index: usize) {
        self.recalage_photo = None;
        if let Some(c) = &mut self.couche {
            c.objet_selectionne = Some(index);
        }
    }

    /// Objet visible le plus proche du clic `clic` sur la carte ; aucun si c'est déjà l'objet sélectionné : un second clic
    /// ouvre ainsi la photo la plus proche, comme ailleurs sur la carte.
    pub fn objet_a_selectionner(&self, projector: &Projector, clic: Pos2) -> Option<usize> {
        let c = self.couche.as_ref().filter(|c| c.visible)?;
        let autour = Rect::from_center_size(clic, Vec2::splat(2.0 * RAYON_CLIC_POINT_CARTE_PX));
        let distances = c.objets_affiches().filter_map(|(i, objet, _)| {
            if !c.touche(i, projector, autour) {
                return None;
            }
            distance_au_clic(&objet.geometrie, projector, clic).map(|distance| (i, distance))
        });
        distances
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .filter(|&i| c.objet_selectionne != Some(i))
    }

    /// Ajoute un point à la couche suite à un clic sur la carte.
    pub fn ajouter_point_carte(&mut self, pos: LonLat) {
        if let Some(c) = &mut self.couche {
            c.terminer_saisie();
            c.historique
                .retenir(GesteSig::retirer_le_prochain(&c.couche));
            let idx = c.couche.ajouter_point(pos);
            c.ajout_sur_carte = false;
            c.marquer_modifiee();
            c.objet_selectionne = Some(idx);
            c.recalculer();
        }
    }

    /// Lance en tâche de fond le chargement des altitudes sol LiDAR HD manquantes autour de la caméra.
    pub fn actualiser_altitudes(
        &mut self,
        ctx: &Context,
        client: &Arc<ClientWeb>,
        cameras: &[LonLat],
    ) {
        if self.tache_altitudes.is_some()
            || self
                .prochain_essai_altitudes
                .is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        let Some(c) = &mut self.couche else {
            return;
        };
        if !c.visible {
            return;
        }
        let a_demander: Vec<LonLat> = points_proches_sans_z(&c.couche, &c.emprises, cameras)
            .into_iter()
            .filter(|p| {
                let k = cle_sol(p.lon, p.lat);
                !c.altitudes_sol.contains_key(&k) && !c.altitudes_demandees.contains(&k)
            })
            .take(MAX_POINTS_SOL_PAR_PHOTO)
            .collect();
        if a_demander.is_empty() {
            return;
        }
        self.cles_altitudes_en_vol.clear();
        for p in &a_demander {
            let cle = cle_sol(p.lon, p.lat);
            c.altitudes_demandees.insert(cle);
            self.cles_altitudes_en_vol.push(cle);
        }
        let client = Arc::clone(client);
        self.tache_altitudes = Some(Tache::lancer(ctx, move || {
            let res = altitudes_sol(&client, std::slice::from_ref(&a_demander))?;
            let alts = res
                .into_iter()
                .next()
                .map(|r| r.altitudes_m)
                .unwrap_or_else(|| vec![None; a_demander.len()]);
            Ok(a_demander.into_iter().zip(alts).collect())
        }));
    }

    /// Dessine la couche SIG sur la mini-carte (ou carte en grand / détachée).
    pub fn dessiner_sur_carte(
        &self,
        projector: &Projector,
        peintre: &Painter,
        zone: Rect,
        zoom: f64,
    ) {
        let Some(c) = &self.couche else {
            return;
        };
        if !c.visible {
            return;
        }
        let afficher_etiquettes = zoom >= ZOOM_ETIQUETTES_CARTE;
        let zone_elargie = zone.expand(MARGE_DESSIN_PX);
        let cadrage = Cadrage::new(projector, zone, zoom);
        for (i, objet, style) in c.objets_affiches() {
            if !c.touche(i, projector, zone_elargie) {
                continue;
            }
            let selectionne = c.objet_selectionne == Some(i);
            let [r, g, b] = style.couleur;
            let couleur = Color32::from_rgb(r, g, b);
            let remplissage = Color32::from_rgba_unmultiplied(r, g, b, 65);
            let epaisseur = if selectionne { 3.2 } else { 2.0 };
            let contour = Stroke::new(epaisseur, couleur);

            let projeter_liste = |pts: &[PointGeo]| -> Vec<Pos2> {
                pts.iter()
                    .map(|p| projeter(projector, p.lon_lat()))
                    .collect()
            };

            match &objet.geometrie {
                Geometrie::Point(p) => {
                    dessiner_point_carte(
                        peintre,
                        zone,
                        projeter(projector, p.lon_lat()),
                        couleur,
                        selectionne,
                    );
                }
                Geometrie::MultiPoint(pts) => {
                    for p in pts {
                        dessiner_point_carte(
                            peintre,
                            zone,
                            projeter(projector, p.lon_lat()),
                            couleur,
                            selectionne,
                        );
                    }
                }
                Geometrie::Ligne(pts) => {
                    let ecr = projeter_liste(pts);
                    if ecr.len() >= 2 {
                        peintre.add(Shape::line(ecr, contour));
                    }
                }
                Geometrie::MultiLigne(ls) => {
                    for l in ls {
                        let ecr = projeter_liste(l);
                        if ecr.len() >= 2 {
                            peintre.add(Shape::line(ecr, contour));
                        }
                    }
                }
                Geometrie::Polygone(anneaux) => {
                    c.dessiner_polygone(
                        (i, 0),
                        peintre,
                        (projector, &cadrage),
                        (anneaux, remplissage, contour),
                    );
                }
                Geometrie::MultiPolygone(polys) => {
                    for (idx_poly, anneaux) in polys.iter().enumerate() {
                        c.dessiner_polygone(
                            (i, idx_poly),
                            peintre,
                            (projector, &cadrage),
                            (anneaux, remplissage, contour),
                        );
                    }
                }
            }

            if afficher_etiquettes
                && !style.etiquette_carte.is_empty()
                && let Some(centre) = objet.geometrie.centre()
            {
                let pos = projeter(projector, centre);
                if zone.contains(pos) {
                    let [r_clair, g_clair, b_clair] = eclaircir(style.couleur);
                    dessiner_etiquette(
                        peintre,
                        pos + vec2(8.0, -8.0),
                        Align2::LEFT_BOTTOM,
                        &style.etiquette_carte,
                        Color32::from_rgb(r_clair, g_clair, b_clair),
                    );
                }
            }
        }
    }

    /// Dessine les objets SIG proches dans la photo 360° et, hors mesure active, gère leur recalage et leur fiche. Vrai
    /// si le pointeur est réservé à ces objets (recalage en cours ou pastille survolée) : il ne navigue alors pas.
    pub fn afficher_dans_photo(
        &mut self,
        ui: &mut Ui,
        vue: &VueSig,
        reponse: &Response,
        interactif: bool,
        clavier_libre: bool,
    ) -> bool {
        if !self.couche.as_ref().is_some_and(|c| c.visible) {
            self.recalage_photo = None;
            return false;
        }
        self.suivre_recalage(vue);
        let pastilles = self.dessiner_marques(ui, vue, interactif);
        if clavier_libre {
            self.recaler_au_clavier(ui, vue);
        }
        if !interactif {
            return false;
        }
        // Relevé avant le clic, qui peut terminer le recalage.
        let en_recalage = self.recalage_en_cours();
        let survole = reponse
            .hover_pos()
            .or(reponse.interact_pointer_pos())
            .is_some_and(|pos| pastille_proche(&pastilles, pos).is_some());
        if survole {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        } else if en_recalage && reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if let Some(clic) = reponse.interact_pointer_pos() {
            let vise = pastille_proche(&pastilles, clic);
            if reponse.secondary_clicked() {
                self.demander_fiche(vise);
            } else if reponse.clicked() {
                self.recaler_au_clic(vue, clic, vise);
            }
        }
        en_recalage || survole
    }

    /// Abandonne le recalage si la photo a changé, et note si le sol dont il dépend est lu.
    fn suivre_recalage(&mut self, vue: &VueSig) {
        let (Some(rec), Some(c)) = (&mut self.recalage_photo, &self.couche) else {
            return;
        };
        match c.couche.objets.get(rec.index_objet) {
            Some(objet) if rec.id_photo == vue.photo.id => {
                rec.sol_lu = altitudes_lues(objet, vue.photo.position, &c.altitudes_sol);
            }
            _ => self.recalage_photo = None,
        }
    }

    /// Dessine les marques et leurs étiquettes ; retourne les pastilles cliquables (indice d'objet, position).
    fn dessiner_marques(&self, ui: &Ui, vue: &VueSig, interactif: bool) -> Vec<(usize, Pos2)> {
        let mut pastilles = Vec::new();
        let Some(c) = &self.couche else {
            return pastilles;
        };
        let marques = projeter_dans_photo(
            &c.couche,
            &c.emprises,
            &c.cache_style,
            &vue.photo_de_projection(c),
        );
        let peintre = ui.painter_at(vue.cadre.zone);
        let recale = self.recalage_photo.as_ref().map(|rec| rec.index_objet);
        for marque in &marques {
            let Some(style) = c.cache_style.objets.get(marque.index_objet) else {
                continue;
            };
            let [r, g, b] = style.couleur;
            let pos_etiquette = dessiner_marque_photo(
                &peintre,
                vue.cadre,
                marque,
                Color32::from_rgb(r, g, b),
                interactif && c.objet_selectionne == Some(marque.index_objet),
                interactif && recale == Some(marque.index_objet),
                &mut pastilles,
            );
            if !style.etiquette_photo.is_empty()
                && let Some(pos) = pos_etiquette
                && vue.cadre.zone.contains(pos)
            {
                let [r, g, b] = eclaircir(style.couleur);
                dessiner_etiquette(
                    &peintre,
                    pos + vec2(0.0, -10.0),
                    Align2::CENTER_BOTTOM,
                    &style.etiquette_photo,
                    Color32::from_rgb(r, g, b),
                );
            }
        }
        pastilles
    }

    /// Flèches pour ajuster (Maj : pas plus grand), Entrée pour valider, Échap pour revenir à la position de départ.
    fn recaler_au_clavier(&mut self, ui: &Ui, vue: &VueSig) {
        let Some(rec) = self.recalage_photo.clone() else {
            return;
        };
        // Touches retirées de l'image : elles ne doivent ni changer de photo, ni quitter le plein écran.
        let presse = |touche| ui.input_mut(|i| i.consume_key(i.modifiers, touche));
        let sens = |plus: bool, moins: bool| f64::from(i8::from(plus) - i8::from(moins));
        let lacet = sens(presse(Key::ArrowRight), presse(Key::ArrowLeft));
        let tangage = sens(presse(Key::ArrowUp), presse(Key::ArrowDown));
        let (valider, annuler) = (presse(Key::Enter), presse(Key::Escape));
        if annuler {
            self.annuler_recalage(rec);
            return;
        }
        if (lacet != 0.0 || tangage != 0.0) && rec.sol_lu {
            let pas = if ui.input(|i| i.modifiers.shift) {
                PAS_FLECHE_RAPIDE_DEG
            } else {
                PAS_FLECHE_DEG
            }
            .to_radians();
            let depart = self
                .couche
                .as_ref()
                .and_then(|c| c.couche.objets.get(rec.index_objet))
                .and_then(|o| o.recalages.get(&rec.id_photo))
                .map_or([0.0, 0.0], |r| r.decalage);
            self.poser_recalage(
                &rec,
                vue,
                [depart[0] + lacet * pas, depart[1] + tangage * pas],
            );
        }
        if valider {
            self.recalage_photo = None;
        }
    }

    fn annuler_recalage(&mut self, rec: RecalageEnCours) {
        self.recalage_photo = None;
        let Some(c) = &mut self.couche else { return };
        if rec.geste.is_some() {
            if rec.geste == c.historique.dernier_fait() {
                // Le geste n'a plus rien à annuler.
                c.historique.abandonner();
            } else {
                // L'objet a été modifié entre-temps : l'annulation du recalage est un geste de plus.
                c.retenir_objet(rec.index_objet);
            }
        }
        if let Some(objet) = c.couche.objets.get_mut(rec.index_objet) {
            let change = objet.recalages.get(&rec.id_photo) != rec.decalage_initial.as_ref();
            match rec.decalage_initial {
                Some(initial) => objet.recalages.insert(rec.id_photo, initial),
                None => objet.recalages.remove(&rec.id_photo),
            };
            if change {
                c.marquer_modifiee();
            }
        }
    }

    /// Clic droit sur une pastille : demander la fiche PDF de l'objet.
    fn demander_fiche(&mut self, vise: Option<usize>) {
        if let Some(index) = vise
            && let Some(c) = &mut self.couche
        {
            c.objet_selectionne = Some(index);
            self.demande_fiche_objet = Some(index);
        }
    }

    /// Clic sur une pastille : commence ou termine son recalage. Clic ailleurs : nouvelle place de l'objet recalé.
    fn recaler_au_clic(&mut self, vue: &VueSig, clic: Pos2, vise: Option<usize>) {
        let en_cours = self.recalage_photo.clone();
        match (vise, en_cours) {
            (Some(index), Some(rec)) if rec.index_objet == index => self.recalage_photo = None,
            (Some(index), _) => self.commencer_recalage(vue, index),
            (None, Some(rec)) if rec.sol_lu => {
                let theorique = self.couche.as_ref().and_then(|c| {
                    premiere_direction_sans_recalage(
                        c.couche.objets.get(rec.index_objet)?,
                        &vue.photo_de_projection(c),
                    )
                });
                if let Some((lacet, tangage)) = theorique {
                    let direction = vue.cadre.depuis_ecran(clic);
                    let lacet_clic = (direction.cap - vue.cadre.cap_mesure).to_radians();
                    let tangage_clic = direction.elevation.to_radians();
                    self.poser_recalage(&rec, vue, [lacet_clic - lacet, tangage_clic - tangage]);
                    self.recalage_photo = None;
                }
            }
            (None, _) => {}
        }
    }

    fn commencer_recalage(&mut self, vue: &VueSig, index_objet: usize) {
        let Some(c) = &mut self.couche else { return };
        c.objet_selectionne = Some(index_objet);
        let Some(objet) = c.couche.objets.get(index_objet) else {
            return;
        };
        self.recalage_photo = Some(RecalageEnCours {
            index_objet,
            id_photo: vue.photo.id.clone(),
            decalage_initial: objet.recalages.get(&vue.photo.id).cloned(),
            geste: None,
            sol_lu: altitudes_lues(objet, vue.photo.position, &c.altitudes_sol),
        });
    }

    fn poser_recalage(&mut self, rec: &RecalageEnCours, vue: &VueSig, decalage: [f64; 2]) {
        if let Some(c) = &mut self.couche {
            // Les pas aux flèches d'un même recalage s'annulent d'un coup.
            if rec.geste.is_none()
                && let Some(en_cours) = &mut self.recalage_photo
            {
                en_cours.geste = c.retenir_objet(rec.index_objet);
            }
            let Some(objet) = c.couche.objets.get_mut(rec.index_objet) else {
                return;
            };
            objet.recalages.insert(
                rec.id_photo.clone(),
                Recalage {
                    decalage: [
                        normaliser_angle(decalage[0]),
                        decalage[1].clamp(-FRAC_PI_2, FRAC_PI_2),
                    ],
                    position: Some([vue.photo.position.lon, vue.photo.position.lat]),
                    sequence: vue.photo.sequence.clone().filter(|s| est_uuid(s)),
                    automatique: false,
                },
            );
            c.marquer_modifiee();
        }
    }
}

/// Photo affichée et ce qu'il faut pour y projeter la couche.
pub struct VueSig<'a> {
    pub photo: &'a Photo,
    pub cadre: &'a Cadre,
    pub calage: &'a Calage,
    pub hauteur_camera: f64,
}

impl VueSig<'_> {
    fn photo_de_projection<'b>(&'b self, couche: &'b CoucheChargee) -> PhotoDeProjection<'b> {
        PhotoDeProjection {
            id: &self.photo.id,
            position: self.photo.position,
            cap: self.cadre.cap_mesure,
            hauteur_camera: self.hauteur_camera,
            calage: self.calage,
            altitudes_sol: &couche.altitudes_sol,
        }
    }
}

/// Directions `(lacet, tangage)` des sommets d'un objet de `couche` dans une photo, affichée ou non.
pub fn directions_dans_la_photo(
    couche: &CoucheChargee,
    objet: &ObjetSig,
    photo: &Photo,
    preparations: &Preparations,
) -> Vec<(f64, f64)> {
    directions_objet(
        objet,
        &PhotoDeProjection {
            id: &photo.id,
            position: photo.position,
            cap: photo.cap_de_mesure().unwrap_or(0.0),
            hauteur_camera: hauteur_camera(preparations, photo),
            calage: preparations.calage(),
            altitudes_sol: &couche.altitudes_sol,
        },
    )
}

/// Objet dont une pastille est sous le clic, le plus proche d'abord.
fn pastille_proche(pastilles: &[(usize, Pos2)], clic: Pos2) -> Option<usize> {
    pastilles
        .iter()
        .map(|&(index, pos)| (index, pos.distance(clic)))
        .filter(|&(_, distance)| distance <= RAYON_CLIC_MARQUE_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

fn normalise_vers_ecran(cadre: &Cadre, nx: f64, ny: f64) -> Pos2 {
    let x = cadre.zone.center().x + nx as f32 * cadre.zone.width() * 0.5;
    let y = cadre.zone.center().y - ny as f32 * cadre.zone.height() * 0.5;
    pos2(x, y)
}

fn projeter_dans_cadre(cadre: &Cadre, lacet: f64, tangage: f64) -> Option<Pos2> {
    let (nx, ny) = cadre.vue.position(lacet, tangage, cadre.rapport)?;
    Some(normalise_vers_ecran(cadre, nx, ny))
}

fn dessiner_marque_photo(
    peintre: &Painter,
    cadre: &Cadre,
    marque: &MarquePhoto,
    couleur: Color32,
    selectionne: bool,
    en_recalage: bool,
    pastilles: &mut Vec<(usize, Pos2)>,
) -> Option<Pos2> {
    let mut ancre = None;
    let couleur_trait = if en_recalage {
        Color32::from_rgb(255, 215, 0)
    } else if selectionne {
        Color32::WHITE
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 200)
    };

    match marque.type_geom {
        TypeMarque::Point => {
            for partie in &marque.parties {
                for &(lacet, tangage) in partie {
                    if let Some(pos) = projeter_dans_cadre(cadre, lacet, tangage)
                        && cadre.zone.contains(pos)
                    {
                        let rayon = if en_recalage {
                            8.0
                        } else if selectionne {
                            7.0
                        } else {
                            5.5
                        };
                        peintre.circle_filled(pos, rayon, couleur);
                        peintre.circle_stroke(pos, rayon, Stroke::new(2.0, couleur_trait));
                        pastilles.push((marque.index_objet, pos));
                        if ancre.is_none() {
                            ancre = Some(pos);
                        }
                    }
                }
            }
        }
        TypeMarque::Ligne | TypeMarque::Polygone => {
            let epaisseur = if en_recalage || selectionne { 3.5 } else { 2.2 };
            for partie in &marque.parties {
                for fenetre in partie.windows(2) {
                    if let Some(((ax, ay), (bx, by))) =
                        cadre.vue.segment(fenetre[0], fenetre[1], cadre.rapport)
                    {
                        let pa = normalise_vers_ecran(cadre, ax, ay);
                        let pb = normalise_vers_ecran(cadre, bx, by);
                        if ancre.is_none() {
                            if cadre.zone.contains(pa) {
                                ancre = Some(pa);
                            } else if cadre.zone.contains(pb) {
                                ancre = Some(pb);
                            }
                        }
                        peintre.line_segment([pa, pb], Stroke::new(epaisseur, couleur));
                    }
                }
                if let Some(&(lacet, tangage)) = partie.first()
                    && let Some(pos) = projeter_dans_cadre(cadre, lacet, tangage)
                    && cadre.zone.contains(pos)
                {
                    peintre.circle_filled(pos, 4.5, couleur);
                    peintre.circle_stroke(pos, 4.5, Stroke::new(1.5, couleur_trait));
                    pastilles.push((marque.index_objet, pos));
                }
            }
        }
    }
    ancre
}

/// Distance (px) du clic à un objet de la carte, si elle est dans la tolérance de son type. Un polygone se prend par son
/// contour : son intérieur laisse ouvrir les photos.
fn distance_au_clic(geometrie: &Geometrie, projector: &Projector, clic: Pos2) -> Option<f32> {
    let (type_marque, parties) = parties_geometrie(geometrie);
    let tolerance = match type_marque {
        TypeMarque::Point => RAYON_CLIC_POINT_CARTE_PX,
        TypeMarque::Ligne | TypeMarque::Polygone => RAYON_CLIC_TRAIT_CARTE_PX,
    };
    let distance_partie = |partie: &&[PointGeo]| {
        let ecran: Vec<Pos2> = partie
            .iter()
            .map(|p| projeter(projector, p.lon_lat()))
            .collect();
        match ecran.as_slice() {
            [point] => point.distance(clic),
            points => points
                .windows(2)
                .map(|s| projeter_sur_segment(clic, s[0], s[1]).1)
                .fold(f32::INFINITY, f32::min),
        }
    };
    parties
        .iter()
        .map(distance_partie)
        .min_by(f32::total_cmp)
        .filter(|&distance| distance <= tolerance)
}

fn dessiner_point_carte(
    peintre: &Painter,
    zone: Rect,
    pos: Pos2,
    couleur: Color32,
    selectionne: bool,
) {
    if !zone.expand(MARGE_DESSIN_PX).contains(pos) {
        return;
    }
    let rayon = if selectionne { 7.0 } else { 5.0 };
    peintre.circle_filled(pos, rayon, couleur);
    peintre.circle_stroke(
        pos,
        rayon,
        Stroke::new(
            if selectionne { 2.5 } else { 1.5 },
            if selectionne {
                Color32::WHITE
            } else {
                Color32::from_rgb(25, 25, 25)
            },
        ),
    );
}

impl CoucheChargee {
    fn dessiner_polygone(
        &self,
        cle: (usize, usize),
        peintre: &Painter,
        (projector, cadrage): (&Projector, &Cadrage),
        (anneaux, remplissage, contour): (&[Vec<PointGeo>], Color32, Stroke),
    ) {
        let mut cache = self.maillages.borrow_mut();
        if cache.0 != self.revision {
            cache.0 = self.revision;
            cache.1.clear();
        }
        let entree = cache
            .1
            .entry(cle)
            .or_insert_with(|| MaillagePolygone::calculer(anneaux));
        let Some(maillage) = entree.as_ref() else {
            drop(cache);
            dessiner_polygone_carte(peintre, anneaux, projector, remplissage, contour);
            return;
        };
        let o = maillage.origine;
        let (m_min, m_max) = cadrage.vers_mercator(peintre.clip_rect());
        let zone_locale = Rect::from_min_max(
            pos2(
                ((m_min.x - o.x) * ECHELLE_MERCATOR_LOCALE) as f32,
                ((m_min.y - o.y) * ECHELLE_MERCATOR_LOCALE) as f32,
            ),
            pos2(
                ((m_max.x - o.x) * ECHELLE_MERCATOR_LOCALE) as f32,
                ((m_max.y - o.y) * ECHELLE_MERCATOR_LOCALE) as f32,
            ),
        );
        peintre.add(maillage_des_trapezes_dans(
            &maillage.trapezes,
            zone_locale,
            remplissage,
            |p| {
                cadrage.placer(PointMercator {
                    x: o.x + f64::from(p[0]) / ECHELLE_MERCATOR_LOCALE,
                    y: o.y + f64::from(p[1]) / ECHELLE_MERCATOR_LOCALE,
                })
            },
        ));
        drop(cache);
        for anneau in anneaux.iter().filter(|a| a.len() >= 3) {
            let points = anneau
                .iter()
                .map(|p| cadrage.placer(en_mercator(p.lon_lat())))
                .collect();
            peintre.add(Shape::closed_line(points, contour));
        }
    }
}

fn dessiner_polygone_carte(
    peintre: &Painter,
    anneaux: &[Vec<PointGeo>],
    projector: &Projector,
    remplissage: Color32,
    contour: Stroke,
) {
    let anneaux: Vec<Vec<[f32; 2]>> = anneaux
        .iter()
        .filter(|anneau| anneau.len() >= 3)
        .map(|anneau| {
            anneau
                .iter()
                .map(|p| projeter(projector, p.lon_lat()).into())
                .collect()
        })
        .collect();
    peintre.add(maillage_du_polygone(
        &anneaux,
        peintre.clip_rect(),
        remplissage,
    ));
    for anneau in anneaux {
        let points = anneau.into_iter().map(Pos2::from).collect();
        peintre.add(Shape::closed_line(points, contour));
    }
}

fn dessiner_etiquette(
    peintre: &Painter,
    pos: Pos2,
    align: Align2,
    texte: &str,
    couleur_texte: Color32,
) {
    let font = FontId::proportional(11.5);
    let galley = peintre.layout(texte.to_owned(), font, couleur_texte, 220.0);
    let rect = align.anchor_size(pos, galley.size() + Vec2::new(8.0, 4.0));
    peintre.rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(15, 18, 22, 195));
    peintre.galley(rect.min + Vec2::new(4.0, 2.0), galley, couleur_texte);
}

fn charger_chemins(chemins: Vec<PathBuf>) -> Result<ResultatFichier, String> {
    let par_ext = |ext_cible: &str| -> Option<&PathBuf> {
        chemins.iter().find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext_cible))
        })
    };

    if let Some(zip_path) = par_ext("zip") {
        let octets = fs::read(zip_path).map_err(|e| format!("lecture impossible : {e}"))?;
        let couche = lire_shapefile_zip(&octets)?;
        return Ok(ResultatFichier::Import {
            couche,
            nom: nom_fichier(zip_path),
            chemin_geojson: None,
        });
    }

    if let Some(shp_path) = par_ext("shp") {
        let shp = fs::read(shp_path).map_err(|e| format!("lecture .shp impossible : {e}"))?;
        let dbf_path = par_ext("dbf")
            .cloned()
            .or_else(|| frere_insensible_casse(shp_path, "dbf"))
            .ok_or_else(|| "fichier .dbf manquant pour accompagner le .shp".to_owned())?;
        let dbf = fs::read(&dbf_path).map_err(|e| format!("lecture .dbf impossible : {e}"))?;
        let prj = par_ext("prj")
            .cloned()
            .or_else(|| frere_insensible_casse(shp_path, "prj"))
            .and_then(|p| fs::read_to_string(p).ok());
        let cpg = par_ext("cpg")
            .cloned()
            .or_else(|| frere_insensible_casse(shp_path, "cpg"))
            .and_then(|p| fs::read_to_string(p).ok());
        let couche = lire_shapefile(&shp, &dbf, prj.as_deref(), cpg.as_deref())?;
        return Ok(ResultatFichier::Import {
            couche,
            nom: nom_fichier(shp_path),
            chemin_geojson: None,
        });
    }

    if let Some(csv_path) = par_ext("csv").or_else(|| par_ext("txt")) {
        let octets = fs::read(csv_path).map_err(|e| format!("lecture CSV impossible : {e}"))?;
        let couche = lire_csv(&octets)?;
        return Ok(ResultatFichier::Import {
            couche,
            nom: nom_fichier(csv_path),
            chemin_geojson: None,
        });
    }

    let geojson_path = par_ext("geojson")
        .or_else(|| par_ext("json"))
        .or_else(|| chemins.first())
        .ok_or_else(|| "aucun fichier sélectionné".to_owned())?;
    let texte =
        fs::read_to_string(geojson_path).map_err(|e| format!("lecture impossible : {e}"))?;
    let couche = lire_geojson(&texte)?;
    Ok(ResultatFichier::Import {
        couche,
        nom: nom_fichier(geojson_path),
        chemin_geojson: Some(geojson_path.clone()),
    })
}

fn frere_insensible_casse(principal: &Path, ext_cible: &str) -> Option<PathBuf> {
    let dossier = principal.parent()?;
    let stem = principal.file_stem()?.to_str()?;
    let entries = fs::read_dir(dossier).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(stem))
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext_cible))
        {
            return Some(p);
        }
    }
    None
}

fn dossier_defaut() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

fn nom_fichier(chemin: &Path) -> String {
    chemin
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("couche")
        .to_owned()
}

fn base_nom(nom: &str) -> String {
    Path::new(nom)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("couche")
        .to_owned()
}

fn vrai() -> bool {
    true
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CrsSauve {
    #[default]
    Wgs84,
    Lambert93,
}

impl CrsSauve {
    fn depuis_coeur(crs: Crs) -> Self {
        match crs {
            Crs::Wgs84 => Self::Wgs84,
            Crs::Lambert93 => Self::Lambert93,
        }
    }

    fn vers_coeur(self) -> Crs {
        match self {
            Self::Wgs84 => Crs::Wgs84,
            Self::Lambert93 => Crs::Lambert93,
        }
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OperateurFiltreSauve {
    #[default]
    Egal,
    Different,
    Inferieur,
    Superieur,
    Vide,
    NonVide,
}

impl OperateurFiltreSauve {
    fn depuis_coeur(op: OperateurFiltre) -> Self {
        match op {
            OperateurFiltre::Egal => Self::Egal,
            OperateurFiltre::Different => Self::Different,
            OperateurFiltre::Inferieur => Self::Inferieur,
            OperateurFiltre::Superieur => Self::Superieur,
            OperateurFiltre::Vide => Self::Vide,
            OperateurFiltre::NonVide => Self::NonVide,
        }
    }

    fn vers_coeur(self) -> OperateurFiltre {
        match self {
            Self::Egal => OperateurFiltre::Egal,
            Self::Different => OperateurFiltre::Different,
            Self::Inferieur => OperateurFiltre::Inferieur,
            Self::Superieur => OperateurFiltre::Superieur,
            Self::Vide => OperateurFiltre::Vide,
            Self::NonVide => OperateurFiltre::NonVide,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct EtiquetteSauvee {
    colonne: String,
    avec_intitule: bool,
    suffixe: String,
}

impl EtiquetteSauvee {
    fn depuis_coeur(r: &ReglageEtiquette) -> Self {
        Self {
            colonne: r.colonne.clone(),
            avec_intitule: r.avec_intitule,
            suffixe: r.suffixe.clone(),
        }
    }

    fn vers_coeur(&self) -> ReglageEtiquette {
        ReglageEtiquette {
            colonne: self.colonne.clone(),
            avec_intitule: self.avec_intitule,
            suffixe: self.suffixe.clone(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct StyleSauve {
    colonne_couleur: String,
    couleurs_perso: BTreeMap<String, BTreeMap<String, [u8; 3]>>,
    masques: BTreeMap<String, BTreeSet<String>>,
    etiquette1: EtiquetteSauvee,
    etiquette2: EtiquetteSauvee,
    etiquette_carte: String,
}

impl StyleSauve {
    fn depuis_coeur(s: &StyleCouche) -> Self {
        Self {
            colonne_couleur: s.colonne_couleur.clone(),
            couleurs_perso: s.couleurs_perso.clone(),
            masques: s.masques.clone(),
            etiquette1: EtiquetteSauvee::depuis_coeur(&s.etiquette1),
            etiquette2: EtiquetteSauvee::depuis_coeur(&s.etiquette2),
            etiquette_carte: s.etiquette_carte.clone(),
        }
    }

    fn vers_coeur(&self) -> StyleCouche {
        StyleCouche {
            colonne_couleur: self.colonne_couleur.clone(),
            couleurs_perso: self.couleurs_perso.clone(),
            masques: self.masques.clone(),
            etiquette1: self.etiquette1.vers_coeur(),
            etiquette2: self.etiquette2.vers_coeur(),
            etiquette_carte: self.etiquette_carte.clone(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FiltreSauve {
    colonne: String,
    operateur: OperateurFiltreSauve,
    valeur: String,
}

impl FiltreSauve {
    fn depuis_coeur(f: &FiltreAttribut) -> Self {
        Self {
            colonne: f.colonne.clone(),
            operateur: OperateurFiltreSauve::depuis_coeur(f.operateur),
            valeur: f.valeur.clone(),
        }
    }

    fn vers_coeur(&self) -> FiltreAttribut {
        FiltreAttribut {
            colonne: self.colonne.clone(),
            operateur: self.operateur.vers_coeur(),
            valeur: self.valeur.clone(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct EtatSigSauve {
    nom: String,
    chemin_geojson: Option<PathBuf>,
    modifiee: bool,
    #[serde(default = "vrai")]
    visible: bool,
    crs_origine: CrsSauve,
    colonnes: Vec<String>,
    style: StyleSauve,
    filtre: FiltreSauve,
    champs_fiche: Vec<(String, bool)>,
    recoit_le_releve: bool,
}

impl EtatSigSauve {
    fn de(chargee: &CoucheChargee) -> Self {
        Self {
            nom: chargee.nom.clone(),
            chemin_geojson: chargee.chemin_geojson.clone(),
            modifiee: chargee.modifiee,
            visible: chargee.visible,
            crs_origine: CrsSauve::depuis_coeur(chargee.couche.crs_origine),
            colonnes: chargee.couche.colonnes.clone(),
            style: StyleSauve::depuis_coeur(&chargee.style),
            filtre: FiltreSauve::depuis_coeur(&chargee.filtre),
            champs_fiche: chargee.champs_fiche.clone(),
            recoit_le_releve: chargee.recoit_le_releve,
        }
    }
}

impl CoucheChargee {
    /// Couche gardée, remise avec ses réglages et l'ordre de ses colonnes ; `nom_de_repli` si elle n'a pas de nom.
    fn reprise(
        etat: EtatSigSauve,
        mut couche: CoucheSig,
        nom_de_repli: impl FnOnce() -> String,
    ) -> Self {
        couche.crs_origine = etat.crs_origine.vers_coeur();
        let mut colonnes_ordonnees: Vec<String> = etat
            .colonnes
            .into_iter()
            .filter(|col| couche.colonnes.iter().any(|c| c == col))
            .collect();
        for col in &couche.colonnes {
            if !colonnes_ordonnees.iter().any(|c| c == col) {
                colonnes_ordonnees.push(col.clone());
            }
        }
        couche.colonnes = colonnes_ordonnees;
        let nom = if etat.nom.is_empty() {
            nom_de_repli()
        } else {
            etat.nom
        };
        let mut chargee = Self {
            modifiee: etat.modifiee,
            visible: etat.visible,
            style: etat.style.vers_coeur(),
            filtre: etat.filtre.vers_coeur(),
            champs_fiche: etat.champs_fiche,
            recoit_le_releve: etat.recoit_le_releve,
            ..Self::nouvelle(couche, nom, etat.chemin_geojson)
        };
        chargee.recalculer();
        chargee
    }
}

/// Réglages et couche de la séance précédente ; `None` si l'un des deux est illisible.
fn relire_seance(texte_reglages: &str, chemin_couche: &Path) -> Option<(EtatSigSauve, CoucheSig)> {
    let etat: EtatSigSauve = serde_json::from_str(texte_reglages).ok()?;
    let contenu = fs::read_to_string(chemin_couche).ok()?;
    let couche = lire_couche_gardee(&contenu, &etat.colonnes).ok()?;
    Some((etat, couche))
}

/// Couche écrite par Visura, même si elle n'a plus aucun objet.
fn lire_couche_gardee(geojson: &str, colonnes: &[String]) -> Result<CoucheSig, String> {
    lire_geojson(geojson).or_else(|erreur| couche_sans_objet(geojson, colonnes).ok_or(erreur))
}

/// Couche dont tous les objets affichables ont été supprimés : `lire_geojson` la refuse, comme tout import vide.
fn couche_sans_objet(contenu: &str, colonnes: &[String]) -> Option<CoucheSig> {
    let racine: serde_json::Value = serde_json::from_str(contenu).ok()?;
    let entites = racine.get("features")?.as_array()?;
    let aucun_affichable = entites
        .iter()
        .all(|entite| premier_sommet_entite(entite).is_none());
    aucun_affichable.then(|| CoucheSig {
        objets: Vec::new(),
        colonnes: colonnes.to_vec(),
        crs_origine: Crs::Wgs84,
        nb_ignores: entites.len(),
        entites_gardees: entites.clone(),
    })
}

/// Écrit la couche de la séance ; vrai si c'est fait.
fn ecrire_couche_de_seance(couche: &CoucheSig, chemin: &Path) -> bool {
    if let Some(parent) = chemin.parent() {
        let _ = fs::create_dir_all(parent);
    }
    ecrire_geojson(couche).is_ok_and(|contenu| ecrire_atomique(chemin, contenu.as_bytes()).is_ok())
}

impl SessionSig {
    /// Sauvegarde la couche chargée (données GeoJSON dans `chemin_couche`) et retourne le JSON des réglages pour le
    /// stockage d'eframe ; si aucune couche n'est chargée, supprime `chemin_couche` et retourne une chaîne vide, sauf si
    /// c'est la couche de la séance précédente qui n'a pas pu être relue.
    ///
    /// La frappe en cours y est, sans être terminée : la sauvegarde peut passer à tout moment.
    ///
    /// La couche est écrite en tâche de fond : [`Self::terminer_sauvegarde`] l'attend.
    pub fn sauvegarder_session(&mut self, chemin_couche: &Path) -> String {
        // Une seule écriture à la fois : la précédente ne doit finir ni après celle-ci, ni après une suppression.
        self.terminer_sauvegarde();
        let Some(c) = &mut self.couche else {
            if let Some(reglages) = &self.reglages_non_restaures {
                return reglages.clone();
            }
            if chemin_couche.exists() {
                let _ = fs::remove_file(chemin_couche);
            }
            return String::new();
        };
        // Le fichier de la séance est désormais celui de cette couche.
        self.reglages_non_restaures = None;
        let en_frappe = c.couche_avec_la_saisie();
        if c.donnees_a_sauver || en_frappe.is_some() || !chemin_couche.exists() {
            // Une frappe peut encore être abandonnée : la sauvegarde suivante réécrira la couche
            c.donnees_a_sauver = en_frappe.is_some();
            let couche = en_frappe.unwrap_or_else(|| c.couche.clone());
            let chemin = chemin_couche.to_owned();
            self.sauvegarde = Some(thread::spawn(move || {
                ecrire_couche_de_seance(&couche, &chemin)
            }));
        }
        serde_json::to_string(&EtatSigSauve::de(c)).unwrap_or_default()
    }

    /// Attend la fin de l'écriture de la couche ; si elle a échoué, la prochaine sauvegarde la refera.
    pub fn terminer_sauvegarde(&mut self) {
        let Some(ecriture) = self.sauvegarde.take() else {
            return;
        };
        let reussie = ecriture.join().unwrap_or(false);
        if !reussie && let Some(c) = &mut self.couche {
            c.donnees_a_sauver = true;
        }
    }

    /// Restaure silencieusement la couche SIG et ses réglages depuis la session précédente (sans recadrer la carte).
    pub fn restaurer_depuis_session(&mut self, texte_reglages: &str, chemin_couche: &Path) {
        if texte_reglages.trim().is_empty() {
            return;
        }
        if !chemin_couche.exists() {
            return;
        }
        let Some((etat, couche)) = relire_seance(texte_reglages, chemin_couche) else {
            self.reglages_non_restaures = Some(texte_reglages.to_owned());
            self.message = Some(format!(
                "La couche de la séance précédente est illisible ; son fichier est gardé : {}",
                chemin_couche.display()
            ));
            return;
        };
        self.couche = Some(CoucheChargee {
            donnees_a_sauver: false,
            ..CoucheChargee::reprise(etat, couche, || nom_fichier(chemin_couche))
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static COMPTEUR: AtomicUsize = AtomicUsize::new(0);

    fn chemin_test(prefixe: &str) -> PathBuf {
        let n = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "visura_test_sig_{prefixe}_{}_{n}.geojson",
            std::process::id()
        ))
    }

    #[test]
    fn maillage_polygone_en_cache_calcule_une_fois_et_se_reinitialise() {
        let carre = vec![vec![
            PointGeo {
                lon: 4.9,
                lat: 47.3,
                z: None,
            },
            PointGeo {
                lon: 5.0,
                lat: 47.3,
                z: None,
            },
            PointGeo {
                lon: 5.0,
                lat: 47.4,
                z: None,
            },
            PointGeo {
                lon: 4.9,
                lat: 47.4,
                z: None,
            },
        ]];
        let maillage = MaillagePolygone::calculer(&carre).expect("maillage");
        assert!(!maillage.trapezes.is_empty());
        assert!(MaillagePolygone::calculer(&[]).is_none());
    }

    #[test]
    fn session_sig_sauvegarde_et_restaure_couche_et_reglages() {
        let chemin = chemin_test("aller_retour");
        let _ = fs::remove_file(&chemin);

        let uuid_photo = "7af95369-e007-4f15-b189-a908a82a78c7";
        let mut attrs1 = BTreeMap::new();
        attrs1.insert("Z_col".to_owned(), Valeur::Texte("rouge".to_owned()));
        attrs1.insert("A_col".to_owned(), Valeur::Nombre(42.5));
        let mut recalages = BTreeMap::new();
        recalages.insert(
            uuid_photo.to_owned(),
            Recalage {
                decalage: [0.12, -0.04],
                position: Some([4.84, 47.02]),
                sequence: Some("11111111-2222-3333-4444-555555555555".to_owned()),
                automatique: false,
            },
        );
        let couche = CoucheSig {
            objets: vec![ObjetSig {
                id: 0,
                id_origine: None,
                geometrie: Geometrie::Point(PointGeo {
                    lon: 4.839,
                    lat: 47.023,
                    z: Some(215.4),
                }),
                attributs: attrs1,
                recalages,
            }],
            colonnes: vec!["Z_col".to_owned(), "A_col".to_owned()],
            crs_origine: Crs::Lambert93,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };

        let mut chargee = CoucheChargee::nouvelle(
            couche,
            "panneaux.geojson".to_owned(),
            Some(PathBuf::from("/tmp/origine/panneaux.geojson")),
        );
        chargee.visible = false;
        chargee.marquer_modifiee();
        chargee.style.colonne_couleur = "Z_col".to_owned();
        chargee
            .style
            .couleurs_perso
            .entry("Z_col".to_owned())
            .or_default()
            .insert("= rouge".to_owned(), [200, 10, 20]);
        chargee
            .style
            .masques
            .entry("Z_col".to_owned())
            .or_default()
            .insert("= bleu".to_owned());
        chargee.style.etiquette1 = ReglageEtiquette {
            colonne: "A_col".to_owned(),
            avec_intitule: true,
            suffixe: "cm".to_owned(),
        };
        chargee.style.etiquette2 = ReglageEtiquette {
            colonne: "Z_col".to_owned(),
            avec_intitule: false,
            suffixe: String::new(),
        };
        chargee.style.etiquette_carte = "Z_col".to_owned();
        chargee.filtre = FiltreAttribut {
            colonne: "A_col".to_owned(),
            operateur: OperateurFiltre::Superieur,
            valeur: "10".to_owned(),
        };
        chargee.champs_fiche = vec![("A_col".to_owned(), true), ("Z_col".to_owned(), false)];
        chargee.recoit_le_releve = true;
        chargee.recalculer();

        let mut session = SessionSig {
            couche: Some(chargee),
            ..Default::default()
        };
        let json = session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        assert!(!json.is_empty());
        assert!(chemin.exists());
        assert!(!session.couche().unwrap().donnees_a_sauver);

        let mut restauree = SessionSig::default();
        restauree.restaurer_depuis_session(&json, &chemin);
        assert!(restauree.prendre_emprise_a_cadrer().is_none());
        assert!(restauree.message().is_none());

        let c = restauree.couche().expect("couche restaurée");
        assert_eq!(c.nom, "panneaux.geojson");
        assert!(c.recoit_le_releve, "la question n'est pas reposée");
        assert_eq!(
            c.chemin_geojson,
            Some(PathBuf::from("/tmp/origine/panneaux.geojson"))
        );
        assert!(c.modifiee);
        assert!(!c.visible);
        assert!(!c.donnees_a_sauver);
        assert_eq!(c.couche.crs_origine, Crs::Lambert93);
        assert_eq!(c.couche.colonnes, vec!["Z_col", "A_col"]);
        assert_eq!(c.couche.objets.len(), 1);
        let obj = &c.couche.objets[0];
        assert_eq!(
            obj.geometrie,
            Geometrie::Point(PointGeo {
                lon: 4.839,
                lat: 47.023,
                z: Some(215.4),
            })
        );
        assert_eq!(
            obj.recalages.get(uuid_photo).map(|r| r.decalage),
            Some([0.12, -0.04])
        );
        assert_eq!(c.style.colonne_couleur, "Z_col");
        assert_eq!(
            c.style
                .couleurs_perso
                .get("Z_col")
                .and_then(|m| m.get("= rouge")),
            Some(&[200, 10, 20])
        );
        assert!(
            c.style
                .masques
                .get("Z_col")
                .is_some_and(|s| s.contains("= bleu"))
        );
        assert_eq!(c.style.etiquette1.colonne, "A_col");
        assert!(c.style.etiquette1.avec_intitule);
        assert_eq!(c.style.etiquette1.suffixe, "cm");
        assert_eq!(c.style.etiquette2.colonne, "Z_col");
        assert_eq!(c.style.etiquette_carte, "Z_col");
        assert_eq!(c.filtre.operateur, OperateurFiltre::Superieur);
        assert_eq!(c.filtre.valeur, "10");
        assert_eq!(
            c.champs_fiche,
            vec![("A_col".to_owned(), true), ("Z_col".to_owned(), false)]
        );
        assert_eq!(c.cache_style.objets[0].couleur, [200, 10, 20]);
        assert_eq!(c.cache_style.objets[0].etiquette_carte, "rouge");

        let _ = fs::remove_file(&chemin);
    }

    #[test]
    fn session_sig_retirer_efface_fichier_de_session() {
        let chemin = chemin_test("retirer");
        let _ = fs::remove_file(&chemin);
        let couche = CoucheSig {
            objets: vec![ObjetSig {
                id: 0,
                id_origine: None,
                geometrie: Geometrie::Point(PointGeo {
                    lon: 4.8,
                    lat: 47.0,
                    z: None,
                }),
                attributs: BTreeMap::new(),
                recalages: BTreeMap::new(),
            }],
            colonnes: Vec::new(),
            crs_origine: Crs::Wgs84,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };
        let mut session = SessionSig {
            couche: Some(CoucheChargee::nouvelle(
                couche,
                "test.geojson".to_owned(),
                None,
            )),
            ..Default::default()
        };
        assert!(!session.sauvegarder_session(&chemin).is_empty());
        session.terminer_sauvegarde();
        assert!(chemin.exists());

        session.retirer();
        let json = session.sauvegarder_session(&chemin);
        assert!(json.is_empty());
        assert!(!chemin.exists());
    }

    #[test]
    fn session_sig_restauration_ignore_json_ou_fichier_invalide() {
        let chemin = chemin_test("absent");
        let _ = fs::remove_file(&chemin);

        let mut session = SessionSig::default();
        session.restaurer_depuis_session("", &chemin);
        assert!(session.couche().is_none());

        session.restaurer_depuis_session("{invalide", &chemin);
        assert!(session.couche().is_none());

        session.restaurer_depuis_session("{}", &chemin);
        assert!(session.couche().is_none());
    }

    #[test]
    fn une_couche_illisible_garde_son_fichier_et_ses_reglages() {
        let chemin = chemin_test("illisible");
        fs::write(&chemin, "{tronqué").unwrap();
        let mut session = SessionSig::default();
        session.restaurer_depuis_session("{}", &chemin);
        assert!(session.message().is_some());
        assert_eq!(session.sauvegarder_session(&chemin), "{}");
        assert_eq!(fs::read_to_string(&chemin).unwrap(), "{tronqué");
        fs::remove_file(&chemin).unwrap();
    }

    #[test]
    fn les_reglages_d_une_couche_illisible_ne_passent_pas_a_la_suivante() {
        let chemin = chemin_test("illisible_puis_autre");
        fs::write(&chemin, "{tronqué").unwrap();
        let mut session = SessionSig::default();
        session.restaurer_depuis_session("{}", &chemin);
        // Une autre couche est importée, gardée avec la séance, puis retirée.
        session.couche = essais::session(&[(4.8, 47.0)]).couche;
        session.sauvegarder_session(&chemin);
        session.couche = None;
        assert_eq!(session.sauvegarder_session(&chemin), "");
        assert!(!chemin.exists());
    }

    #[test]
    fn une_sauvegarde_ratee_est_refaite() {
        // Un dossier à la place du fichier : l'écriture échoue.
        let chemin = chemin_test("ratee");
        fs::create_dir_all(chemin.join("occupe")).unwrap();
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        assert!(session.couche().unwrap().donnees_a_sauver);
        fs::remove_dir_all(&chemin).unwrap();
        session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        assert!(chemin.is_file());
        assert!(!session.couche().unwrap().donnees_a_sauver);
        fs::remove_file(&chemin).unwrap();
    }

    #[test]
    fn la_sauvegarde_garde_la_frappe_sans_en_faire_un_geste() {
        let chemin = chemin_test("en_frappe");
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        let nom_ecrit = || {
            let texte = fs::read_to_string(&chemin).expect("couche écrite");
            let couche = lire_geojson(&texte).expect("couche lisible");
            couche.objets[0].attributs["nom"].texte_saisie()
        };
        let c = session.couche.as_mut().expect("couche");
        c.saisir_attribut(0, "nom", "po".to_owned());
        session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        assert_eq!(nom_ecrit(), "po");
        let c = session.couche.as_mut().expect("couche");
        assert_eq!(
            c.couche.objets[0].attributs["nom"].texte_saisie(),
            "objet 0"
        );
        assert_eq!(c.revision, 0, "rien à annuler");
        // La frappe abandonnée, le fichier reprend la valeur de la couche
        c.saisie = None;
        session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        assert_eq!(nom_ecrit(), "objet 0");
        fs::remove_file(&chemin).unwrap();
    }

    #[test]
    fn les_objets_visibles_suivent_la_recherche_et_la_couche() {
        let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.1)]);
        let c = session.couche_mut().unwrap();
        assert_eq!(*c.indices_visibles(), [0, 1]);
        assert!(Arc::ptr_eq(&c.indices_visibles(), &c.indices_visibles()));
        c.recherche = "Borne".to_owned();
        assert!(c.indices_visibles().is_empty());
        c.poser_attribut(1, "nom", Valeur::Texte("borne".to_owned()));
        assert_eq!(*c.indices_visibles(), [1]);
        session.supprimer_objet(0);
        assert_eq!(*session.couche_mut().unwrap().indices_visibles(), [0]);
    }

    /// Mesure à la demande, en version optimisée : coût par image d'une grosse couche.
    #[test]
    #[ignore = "mesure de durée"]
    fn duree_d_une_grosse_couche() {
        let positions: Vec<_> = (0..50_000)
            .map(|i| (4.0 + f64::from(i) * 2e-5, 47.0))
            .collect();
        let mut session = essais::session(&positions);
        let c = session.couche_mut().unwrap();
        c.recherche = "objet 4".to_owned();
        for essai in ["recherche", "recherche gardée"] {
            let debut = Instant::now();
            assert!(!c.indices_visibles().is_empty());
            println!("{essai} : {:?}", debut.elapsed());
        }
        let chemin = chemin_test("duree");
        let debut = Instant::now();
        session.sauvegarder_session(&chemin);
        println!("sauvegarde, blocage : {:?}", debut.elapsed());
        session.terminer_sauvegarde();
        println!("sauvegarde, total : {:?}", debut.elapsed());
        fs::remove_file(&chemin).unwrap();
    }

    #[test]
    fn une_couche_videe_de_ses_objets_est_restauree() {
        let chemin = chemin_test("videe");
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.couche_mut().unwrap().couche.colonnes = vec!["nom".to_owned()];
        session.supprimer_objet(0);
        let reglages = session.sauvegarder_session(&chemin);
        session.terminer_sauvegarde();
        let mut restauree = SessionSig::default();
        restauree.restaurer_depuis_session(&reglages, &chemin);
        let couche = &restauree.couche().expect("couche vide").couche;
        assert!(couche.objets.is_empty());
        assert_eq!(couche.colonnes, ["nom"]);
        fs::remove_file(&chemin).unwrap();
    }

    fn attribut(session: &SessionSig, index: usize, colonne: &str) -> Valeur {
        session.couche().unwrap().couche.objets[index].attributs[colonne].clone()
    }

    fn carte_au_zoom(zoom: f64, lon: f64, lat: f64) -> (Projector<'static>, Rect) {
        let mut memoire = walkers::MapMemory::default();
        memoire.set_zoom(zoom).unwrap();
        let zone = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let centre = walkers::lon_lat(lon, lat);
        let projector = Projector::new(zone, &walkers::MercatorProjection, &memoire, centre);
        (projector, zone)
    }

    /// Nombre de formes dessinées par la couche sur la carte.
    fn formes_dessinees(session: &SessionSig, projector: &Projector, zone: Rect) -> usize {
        let contexte = Context::default();
        let peintre = Painter::new(contexte, eframe::egui::LayerId::background(), zone);
        session.dessiner_sur_carte(projector, &peintre, zone, 15.0);
        let mut nombre = 0;
        peintre.for_each_shape(|_| nombre += 1);
        nombre
    }

    /// Couche de lignes de 40 sommets, longues de 0,04° vers l'est, une par latitude.
    fn session_de_lignes(latitudes: &[f64]) -> SessionSig {
        let departs: Vec<_> = latitudes.iter().map(|&lat| (4.78, lat)).collect();
        let mut session = essais::session(&departs);
        let c = session.couche_mut().unwrap();
        for (objet, &lat) in c.couche.objets.iter_mut().zip(latitudes) {
            let sommet = |i| PointGeo {
                lon: 4.78 + f64::from(i) * 0.04 / 39.0,
                lat,
                z: None,
            };
            objet.geometrie = Geometrie::Ligne((0..40).map(sommet).collect());
        }
        c.recalculer();
        session
    }

    #[test]
    fn la_carte_ne_dessine_que_les_objets_en_vue() {
        // Au zoom 18, les deux bouts de la première ligne sont hors de l'écran, mais elle le traverse.
        let (projector, zone) = carte_au_zoom(18.0, 4.8, 47.0);
        let session = session_de_lignes(&[47.0, 47.1]);
        assert_eq!(formes_dessinees(&session, &projector, zone), 1);
    }

    #[test]
    #[ignore = "mesure de durée"]
    fn duree_du_dessin_de_lignes_lointaines() {
        let latitudes: Vec<f64> = (0..5_000).map(|i| 47.1 + f64::from(i) * 1e-5).collect();
        let session = session_de_lignes(&latitudes);
        let (projector, zone) = carte_au_zoom(18.0, 4.8, 47.0);
        let debut = Instant::now();
        assert_eq!(formes_dessinees(&session, &projector, zone), 0);
        println!("dessin hors de vue : {:?}", debut.elapsed());
    }

    #[test]
    fn un_clic_sur_la_carte_selectionne_puis_laisse_ouvrir_la_photo() {
        let (projector, _) = carte_au_zoom(18.0, 4.8, 47.0);
        let mut session = essais::session(&[(4.8, 47.0), (4.8003, 47.0), (4.8, 47.0005)]);
        let sommets = [(4.8, 47.0005), (4.801, 47.0005)];
        session.couche_mut().unwrap().couche.objets[2].geometrie = Geometrie::Ligne(
            sommets
                .map(|(lon, lat)| PointGeo { lon, lat, z: None })
                .to_vec(),
        );
        session.couche_mut().unwrap().recalculer();
        let ecran = |lon, lat| projeter(&projector, LonLat { lon, lat });

        let point = ecran(4.8003, 47.0);
        assert_eq!(
            session.objet_a_selectionner(&projector, point + vec2(6.0, 0.0)),
            Some(1)
        );
        session.selectionner(1);
        assert_eq!(session.objet_a_selectionner(&projector, point), None);
        // Une ligne se prend sur son tracé, entre ses sommets, mais de près seulement.
        let milieu = ecran(4.8005, 47.0005);
        assert_eq!(
            session.objet_a_selectionner(&projector, milieu + vec2(0.0, 4.0)),
            Some(2)
        );
        assert_eq!(
            session.objet_a_selectionner(&projector, milieu + vec2(0.0, 8.0)),
            None
        );
        session.couche_mut().unwrap().visible = false;
        assert_eq!(session.objet_a_selectionner(&projector, milieu), None);
    }

    #[test]
    fn annuler_et_refaire_rendent_la_couche_exacte() {
        let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
        let couche = |session: &SessionSig| session.couche().unwrap().couche.clone();
        let depart = couche(&session);
        let c = session.couche_mut().unwrap();
        // « verif » n'existe pas encore : annuler retire aussi la colonne.
        c.poser_attribut(0, "verif", Valeur::Texte("vérifié".to_owned()));
        c.objet_selectionne = Some(1);
        c.saisir_attribut(1, "nom", "autre".to_owned());
        c.terminer_saisie();
        session.supprimer_objet(0);
        session.ajouter_point_carte(LonLat {
            lon: 5.0,
            lat: 47.0,
        });
        let arrivee = couche(&session);
        for _ in 0..4 {
            assert!(session.dernier_geste().is_some());
            session.annuler();
        }
        assert_eq!(couche(&session), depart);
        assert!(session.dernier_geste().is_none());
        for _ in 0..4 {
            session.refaire();
        }
        assert_eq!(couche(&session), arrivee);
        assert!(session.geste_a_refaire().is_none());
    }

    #[test]
    fn suppr_vise_l_objet_selectionne() {
        let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
        let presser = |session: &SessionSig| {
            let contexte = Context::default();
            let entree = eframe::egui::RawInput {
                events: vec![eframe::egui::Event::Key {
                    key: Key::Delete,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut vise = None;
            let mut sortie = contexte.run_ui(entree, |ui| {
                vise = vise.or(session.suppression_au_clavier(ui.ctx()));
            });
            sortie.textures_delta.clear();
            vise
        };
        assert_eq!(presser(&session), None, "rien de sélectionné");
        session.couche_mut().unwrap().objet_selectionne = Some(1);
        assert_eq!(presser(&session), Some(1));
        session.couche_mut().unwrap().visible = false;
        assert_eq!(presser(&session), None, "couche masquée");
    }

    #[test]
    fn la_frappe_n_est_interpretee_qu_a_la_fin() {
        let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
        let c = session.couche_mut().unwrap();
        c.objet_selectionne = Some(0);
        for texte in ["1", "1,", "1,0", "1,05"] {
            c.saisir_attribut(0, "nom", texte.to_owned());
            assert_eq!(c.texte_attribut(0, "nom"), texte);
        }
        // Une sauvegarde automatique pendant la frappe écrit la valeur sans toucher au champ.
        c.appliquer_saisie();
        assert_eq!(c.texte_attribut(0, "nom"), "1,05");
        // Sélectionner un autre objet termine la frappe du premier, sans rien écrire sur le second.
        c.saisir_attribut(0, "nom", "mur haut ".to_owned());
        c.objet_selectionne = Some(1);
        c.terminer_saisie_ailleurs();
        assert_eq!(
            attribut(&session, 0, "nom"),
            Valeur::Texte("mur haut".to_owned())
        );
        assert_eq!(
            attribut(&session, 1, "nom"),
            Valeur::Texte("objet 1".to_owned())
        );
        assert!(session.couche().unwrap().modifiee);
    }

    #[test]
    fn revalider_un_nombre_garde_toutes_ses_decimales() {
        let mut session = essais::session(&[(4.8, 47.0)]);
        let c = session.couche_mut().unwrap();
        c.poser_attribut(0, "cote", Valeur::Nombre(12_345.678_9));
        c.modifiee = false;
        let texte = c.texte_attribut(0, "cote");
        assert_eq!(texte, "12345,6789");
        c.saisir_attribut(0, "cote", texte);
        c.terminer_saisie();
        assert!(!c.modifiee, "valeur inchangée");
        assert_eq!(attribut(&session, 0, "cote"), Valeur::Nombre(12_345.678_9));
    }

    #[test]
    fn supprimer_un_objet_abandonne_recalage_et_frappe() {
        let mut session = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
        session.recalage_photo = Some(RecalageEnCours {
            index_objet: 0,
            id_photo: "photo".to_owned(),
            decalage_initial: None,
            geste: None,
            sol_lu: true,
        });
        let c = session.couche_mut().unwrap();
        c.saisir_attribut(0, "nom", "à perdre".to_owned());
        session.supprimer_objet(0);
        assert!(!session.recalage_en_cours());
        session.appliquer_saisie();
        assert_eq!(
            attribut(&session, 0, "nom"),
            Valeur::Texte("objet 1".to_owned())
        );
    }

    #[test]
    fn annuler_un_recalage_apres_une_autre_modification_est_un_geste_de_plus() {
        let recale = |session: &SessionSig| {
            let objets = &session.couche.as_ref().expect("couche").couche.objets;
            objets[0].recalages.contains_key("photo")
        };
        let mut session = essais::session(&[(4.8, 47.0)]);
        let c = session.couche_mut().unwrap();
        let geste = c.retenir_objet(0);
        let decale = Recalage {
            decalage: [0.1, 0.0],
            position: None,
            sequence: None,
            automatique: false,
        };
        c.couche.objets[0]
            .recalages
            .insert("photo".to_owned(), decale);
        c.poser_attribut(0, "nom", Valeur::Texte("renommé".to_owned()));
        session.annuler_recalage(RecalageEnCours {
            index_objet: 0,
            id_photo: "photo".to_owned(),
            decalage_initial: None,
            geste,
            sol_lu: true,
        });
        assert!(!recale(&session));
        session.annuler();
        assert_eq!(
            attribut(&session, 0, "nom"),
            Valeur::Texte("renommé".to_owned()),
            "seule l'annulation du recalage est défaite"
        );
        assert!(recale(&session));
        session.annuler();
        session.annuler();
        assert!(!recale(&session));
    }

    #[test]
    fn une_nouvelle_couche_abandonne_les_demandes_sur_l_ancienne() {
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.a_confirmer = Some(ActionSensible::Supprimer(0));
        session.demande_fiche_objet = Some(0);
        let couche = essais::session(&[(4.9, 47.0)]).couche.unwrap().couche;
        session.tache_fichier = Some(Tache::lancer(&Context::default(), move || {
            Ok(Some(ResultatFichier::Import {
                couche,
                nom: "nouvelle".to_owned(),
                chemin_geojson: None,
            }))
        }));
        while session.tache_fichier.is_some() {
            session.relever();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(session.a_confirmer(), None);
        assert_eq!(session.prendre_demande_fiche_objet(), None);
    }

    #[test]
    fn les_actions_qui_perdent_du_travail_se_confirment() {
        let mut session = essais::session(&[(4.8, 47.0)]);
        assert_eq!(
            session.autoriser(ActionSensible::Retirer),
            Some(ActionSensible::Retirer),
            "rien à perdre"
        );
        assert_eq!(session.autoriser(ActionSensible::Supprimer(0)), None);
        assert_eq!(
            session.prendre_a_confirmer(),
            Some(ActionSensible::Supprimer(0))
        );
        session.couche_mut().unwrap().marquer_modifiee();
        assert_eq!(session.autoriser(ActionSensible::Importer), None);
        assert!(session.a_confirmer().is_some());
    }

    #[test]
    fn un_import_ne_remplace_pas_une_couche_changee_entre_temps() {
        for (changee_entre_temps, attendu) in [(false, 2), (true, 1)] {
            let importee = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
            let importee = importee.couche().unwrap().couche.clone();
            let import = Tache::lancer(&Context::default(), move || {
                Ok(Some(ResultatFichier::Import {
                    couche: importee,
                    nom: "routes.csv".to_owned(),
                    chemin_geojson: None,
                }))
            });
            let mut session = SessionSig {
                tache_fichier: Some(import),
                ..SessionSig::default()
            };
            if changee_entre_temps {
                session.creer_la_couche_du_releve("Relevé".to_owned());
                session.ajouter_point_carte(LonLat {
                    lon: 4.8,
                    lat: 47.0,
                });
            }
            let limite = Instant::now() + Duration::from_secs(5);
            while session.en_cours_fichier() && Instant::now() < limite {
                session.relever();
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(session.nombre_objets(), attendu, "{:?}", session.message());
        }
    }

    #[test]
    fn une_modification_pendant_l_enregistrement_reste_a_enregistrer() {
        for (modifiee_entre_temps, attendu) in [(false, false), (true, true)] {
            let mut session = essais::session(&[(4.8, 47.0)]);
            session.couche_mut().unwrap().marquer_modifiee();
            let revision = session.couche().unwrap().revision;
            if modifiee_entre_temps {
                session.couche_mut().unwrap().marquer_modifiee();
            }
            session.tache_fichier = Some(Tache::lancer(&Context::default(), move || {
                Ok(Some(ResultatFichier::Enregistre {
                    chemin: None,
                    nom: None,
                    message: String::new(),
                    revision,
                }))
            }));
            let limite = Instant::now() + Duration::from_secs(5);
            while session.en_cours_fichier() && Instant::now() < limite {
                session.relever();
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(session.couche().unwrap().modifiee, attendu);
        }
    }

    #[test]
    fn annuler_recalage_apres_enregistrement_remarque_la_couche_modifiee() {
        let mut session = essais::session(&[(4.8, 47.0)]);
        let c = session.couche_mut().unwrap();
        let geste = c.retenir_objet(0);
        c.couche.objets[0].recalages.insert(
            "photo".to_owned(),
            Recalage {
                decalage: [0.1, 0.0],
                position: None,
                sequence: None,
                automatique: false,
            },
        );
        c.marquer_modifiee();
        let rev_enregistree = c.revision;
        c.modifiee = false;
        session.annuler_recalage(RecalageEnCours {
            index_objet: 0,
            id_photo: "photo".to_owned(),
            decalage_initial: None,
            geste,
            sol_lu: true,
        });
        let c = session.couche().unwrap();
        assert!(c.modifiee);
        assert!(c.revision > rev_enregistree);

        // Sans changement de décalage, la couche ne redevient pas modifiée.
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.annuler_recalage(RecalageEnCours {
            index_objet: 0,
            id_photo: "photo".to_owned(),
            decalage_initial: None,
            geste: None,
            sol_lu: true,
        });
        assert!(!session.couche().unwrap().modifiee);
    }

    #[test]
    fn remplacer_la_couche_annule_la_tache_d_altitudes() {
        let mut session = essais::session(&[(4.8, 47.0)]);
        session.tache_altitudes = Some(Tache::lancer(&Context::default(), || Ok(Vec::new())));
        let nouvelle = essais::session(&[(4.9, 47.0)]).couche.unwrap();
        session.remplacer_la_couche(nouvelle);
        assert!(session.tache_altitudes.is_none());
    }

    #[test]
    fn une_couche_videe_se_relit_meme_avec_une_entite_nulle() {
        let mut couche = lire_geojson(
            r#"{"type":"FeatureCollection","features":[null,
                {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[4.8,47.0]}}]}"#,
        )
        .expect("un point valide");
        couche.objets.clear();
        let ecrite = ecrire_geojson(&couche).expect("écriture");
        let relue = lire_couche_gardee(&ecrite, &[]).expect("relecture");
        assert!(relue.objets.is_empty());
        assert_eq!(relue.entites_gardees, [serde_json::Value::Null]);
    }

    #[test]
    fn une_couche_videe_se_relit_avec_une_geometrie_sans_sommet() {
        let mut couche = lire_geojson(
            r#"{"type":"FeatureCollection","features":[
                {"type":"Feature","properties":{},"geometry":{"type":"LineString","coordinates":[]}},
                {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[4.8,47.0]}}]}"#,
        )
        .expect("un point valide");
        couche.objets.clear();
        let ecrite = ecrire_geojson(&couche).expect("écriture");
        let relue = lire_couche_gardee(&ecrite, &[]).expect("relecture");
        assert!(relue.objets.is_empty());
        assert_eq!(relue.nb_ignores, 1);
        assert!(lire_couche_gardee(r#"{"type":"FeatureCollection"}"#, &[]).is_err());
    }
}

#[cfg(test)]
pub mod essais {
    use coeur::sig::ObjetSig;

    use super::*;

    /// Session dont la couche a un point par position, nommé « objet 0 », « objet 1 »…
    pub fn session(positions: &[(f64, f64)]) -> SessionSig {
        let objets = positions
            .iter()
            .enumerate()
            .map(|(id, &(lon, lat))| ObjetSig {
                id,
                id_origine: None,
                geometrie: Geometrie::Point(PointGeo { lon, lat, z: None }),
                attributs: BTreeMap::from([(
                    "nom".to_owned(),
                    Valeur::Texte(format!("objet {id}")),
                )]),
                recalages: BTreeMap::new(),
            })
            .collect();
        let couche = CoucheSig {
            objets,
            colonnes: vec!["nom".to_owned()],
            crs_origine: Crs::Wgs84,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };
        SessionSig {
            couche: Some(CoucheChargee::nouvelle(couche, "essai".to_owned(), None)),
            ..Default::default()
        }
    }

    /// Commence le recalage de l'objet 0 dans `photo`, le sol étant lu ou non.
    pub fn recaler_le_premier(session: &mut SessionSig, photo: &Photo, sol_lu: bool) {
        let c = session.couche.as_mut().expect("couche");
        if sol_lu {
            let Geometrie::Point(p) = c.couche.objets[0].geometrie else {
                panic!("un point est attendu");
            };
            for position in [photo.position, p.lon_lat()] {
                c.altitudes_sol
                    .insert(cle_sol(position.lon, position.lat), Some(200.0));
            }
        }
        session.recalage_photo = Some(RecalageEnCours {
            index_objet: 0,
            id_photo: photo.id.clone(),
            decalage_initial: None,
            geste: None,
            sol_lu,
        });
    }

    /// Abandonne la sélection de recalage : l'objet 0 attend un clic sur sa pastille.
    pub fn quitter_le_recalage(session: &mut SessionSig) {
        session.recalage_photo = None;
    }

    /// Décalage de l'objet 0 dans la photo d'identifiant `id`.
    pub fn decalage(session: &SessionSig, id: &str) -> Option<[f64; 2]> {
        let objet = &session.couche.as_ref()?.couche.objets[0];
        objet.recalages.get(id).map(|r| r.decalage)
    }
}
