// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! État applicatif de la couche SIG : import/export non bloquant (GeoJSON, Shapefile, CSV), altimétrie sol LiDAR HD,
//! dessin sur la carte, projection et recalage interactif dans la photo Panoramax.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::calage::Calage;
use coeur::sig::csv::{ecrire_csv, lire_csv};
use coeur::sig::geojson::{ecrire_geojson, lire_geojson};
use coeur::sig::projection::{
    MAX_POINTS_SOL_PAR_PHOTO, MarquePhoto, TypeMarque, cle_sol, direction_theorique,
    points_proches_sans_z, projeter_dans_photo,
};
use coeur::sig::shapefile::{lire_shapefile, lire_shapefile_zip};
use coeur::sig::style::{
    FiltreAttribut, OperateurFiltre, ReglageEtiquette, StyleCalcule, StyleCouche, calculer_style,
    eclaircir,
};
use coeur::sig::{CoucheSig, Crs, Geometrie, PointGeo, Recalage, est_uuid};
use coeur::vue::normaliser_angle;
use eframe::egui::epaint::PathShape;
use eframe::egui::{
    Align2, Color32, Context, FontId, Key, Modifiers, Painter, Pos2, Rect, Response, Shape, Stroke,
    Ui, Vec2, pos2, vec2,
};
use geo::geodesie::{EmpriseWgs84, LonLat};
use interface::tache::Tache;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::FileDialog;
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::altimetrie::altitudes_sol;
use walkers::Projector;

use crate::carte::projeter;
use crate::dessin_hauteur::Cadre;
use crate::photo::PhotoOuverte;

const RAYON_CLIC_MARQUE_PX: f32 = 12.0;
const PAS_FLECHE_DEG: f64 = 0.1;
const PAS_FLECHE_RAPIDE_DEG: f64 = 0.5;
const ZOOM_ETIQUETTES_CARTE: f64 = 16.0;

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
    pub objet_selectionne: Option<usize>,
    pub ajout_sur_carte: bool,
    pub recherche: String,
    pub champs_fiche: Vec<(String, bool)>,
    pub altitudes_sol: HashMap<(i64, i64), Option<f64>>,
    pub altitudes_demandees: HashSet<(i64, i64)>,
    donnees_a_sauver: bool,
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
            altitudes_sol: HashMap::new(),
            altitudes_demandees: HashSet::new(),
            donnees_a_sauver: true,
        }
    }

    /// Marque la couche comme modifiée (active « Enregistrer » et planifie la sauvegarde de session).
    pub fn marquer_modifiee(&mut self) {
        self.modifiee = true;
        self.donnees_a_sauver = true;
    }

    pub fn recalculer_style(&mut self) {
        self.cache_style = calculer_style(&self.couche, &self.style, &self.filtre);
        if let Some(sel) = self.objet_selectionne
            && sel >= self.couche.objets.len()
        {
            self.objet_selectionne = None;
        }
    }

    /// Indices des objets visibles (filtrés par légende, attribut et champ de recherche).
    pub fn indices_visibles(&self) -> Vec<usize> {
        let q = self.recherche.trim().to_lowercase();
        self.couche
            .objets
            .iter()
            .enumerate()
            .filter(|(i, objet)| {
                let visible = self.cache_style.objets.get(*i).is_some_and(|s| s.visible);
                if !visible {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                if objet.id.to_string().contains(&q) {
                    return true;
                }
                objet
                    .attributs
                    .values()
                    .any(|v| v.formater().to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Titre court d'un objet pour la liste de parcours.
    pub fn titre_objet(&self, index: usize) -> String {
        let Some(objet) = self.couche.objets.get(index) else {
            return String::new();
        };
        let label = self
            .cache_style
            .objets
            .get(index)
            .map(|s| s.etiquette_carte.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.couche
                    .colonnes
                    .first()
                    .and_then(|c| objet.attributs.get(c))
                    .map(|v| {
                        let _ = v;
                        ""
                    })
            });
        if let Some(l) = label
            && !l.is_empty()
        {
            return format!("#{} — {l}", index + 1);
        }
        if let Some(col) = self.couche.colonnes.first()
            && let Some(val) = objet.attributs.get(col)
        {
            let txt = val.formater();
            if !txt.is_empty() {
                return format!("#{} — {txt}", index + 1);
            }
        }
        format!("#{} ({})", index + 1, objet.geometrie.nom_type())
    }
}

/// Objet en cours de recalage manuel dans la photo affichée.
#[derive(Clone, Debug)]
struct RecalageEnCours {
    index_objet: usize,
    id_photo: String,
    decalage_initial: Option<Recalage>,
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
    },
    Exporte(String),
}

type TacheAltitudes = Tache<Result<Vec<(LonLat, Option<f64>)>, String>>;

/// Gestionnaire SIG de l'application.
#[derive(Default)]
pub struct SessionSig {
    couche: Option<CoucheChargee>,
    tache_fichier: Option<Tache<Result<Option<ResultatFichier>, String>>>,
    tache_altitudes: Option<TacheAltitudes>,
    cles_altitudes_en_vol: Vec<(i64, i64)>,
    prochain_essai_altitudes: Option<Instant>,
    message: Option<String>,
    emprise_a_cadrer: Option<EmpriseWgs84>,
    recalage_photo: Option<RecalageEnCours>,
    demande_fiche_objet: Option<usize>,
}

impl SessionSig {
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

    pub fn tache_altitudes_en_cours(&self) -> bool {
        self.tache_altitudes.is_some()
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
                    })) => {
                        let emprise = couche.emprise();
                        let nb = couche.objets.len();
                        let crs = couche.crs_origine.nom();
                        self.couche =
                            Some(CoucheChargee::nouvelle(couche, nom.clone(), chemin_geojson));
                        self.cles_altitudes_en_vol.clear();
                        self.prochain_essai_altitudes = None;
                        self.recalage_photo = None;
                        self.emprise_a_cadrer = emprise;
                        self.message = Some(format!("{nom} importé ({nb} objets, {crs})."));
                    }
                    Ok(Some(ResultatFichier::Enregistre {
                        chemin,
                        nom,
                        message,
                    })) => {
                        if let Some(c) = &mut self.couche {
                            c.modifiee = false;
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

    /// Ouvre la fenêtre de choix de fichier pour importer une couche SIG.
    pub fn lancer_import(
        &mut self,
        ctx: &Context,
        fenetre: &(impl HasWindowHandle + HasDisplayHandle),
    ) {
        if self.tache_fichier.is_some() {
            return;
        }
        let mut dialogue = FileDialog::new()
            .set_title("Importer une couche SIG")
            .add_filter(
                "Couches SIG (GeoJSON, Shapefile, CSV)",
                &[
                    "geojson", "json", "zip", "shp", "dbf", "prj", "cpg", "csv", "txt",
                ],
            )
            .set_parent(fenetre);
        if let Some(dossier) = dossier_defaut() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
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
        let chemin_existant = c.chemin_geojson.clone();
        let nom_propose = format!("{}.geojson", base_nom(&c.nom));
        let dialogue = if chemin_existant.is_none() {
            let mut d = FileDialog::new()
                .set_title("Enregistrer la couche en GeoJSON")
                .set_file_name(&nom_propose)
                .add_filter("GeoJSON", &["geojson", "json"])
                .set_parent(fenetre);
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
                }))
            } else if let Some(d) = dialogue {
                let Some(mut chemin) = d.save_file() else {
                    return Ok(None);
                };
                if chemin.extension().is_none() {
                    chemin.set_extension("geojson");
                }
                ecrire_atomique(&chemin, contenu.as_bytes())?;
                let nom = nom_fichier(&chemin);
                Ok(Some(ResultatFichier::Enregistre {
                    chemin: Some(chemin),
                    nom: Some(nom.clone()),
                    message: format!("Couche enregistrée dans « {nom} »."),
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
        let mut dialogue = FileDialog::new()
            .set_title("Exporter la couche en GeoJSON")
            .set_file_name(&nom_propose)
            .add_filter("GeoJSON", &["geojson", "json"])
            .set_parent(fenetre);
        if let Some(dossier) = dossier_defaut() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            let Some(mut chemin) = dialogue.save_file() else {
                return Ok(None);
            };
            if chemin.extension().is_none() {
                chemin.set_extension("geojson");
            }
            ecrire_atomique(&chemin, contenu.as_bytes())?;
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
        let mut dialogue = FileDialog::new()
            .set_title("Exporter la couche en CSV")
            .set_file_name(&nom_propose)
            .add_filter("CSV", &["csv"])
            .set_parent(fenetre);
        if let Some(dossier) = dossier_defaut() {
            dialogue = dialogue.set_directory(dossier);
        }
        self.message = None;
        self.tache_fichier = Some(Tache::lancer(ctx, move || {
            let Some(mut chemin) = dialogue.save_file() else {
                return Ok(None);
            };
            if chemin.extension().is_none() {
                chemin.set_extension("csv");
            }
            ecrire_atomique(&chemin, contenu.as_bytes())?;
            Ok(Some(ResultatFichier::Exporte(format!(
                "CSV exporté : {}",
                nom_fichier(&chemin)
            ))))
        }));
    }

    /// Retire la couche chargée.
    pub fn retirer(&mut self) {
        self.couche = None;
        self.tache_altitudes = None;
        self.cles_altitudes_en_vol.clear();
        self.prochain_essai_altitudes = None;
        self.recalage_photo = None;
        self.message = None;
    }

    /// Ajoute un point à la couche suite à un clic sur la carte.
    pub fn ajouter_point_carte(&mut self, pos: LonLat) {
        if let Some(c) = &mut self.couche {
            let idx = c.couche.ajouter_point(pos);
            c.ajout_sur_carte = false;
            c.marquer_modifiee();
            c.objet_selectionne = Some(idx);
            c.recalculer_style();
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
        let a_demander: Vec<LonLat> = points_proches_sans_z(&c.couche, cameras)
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
        for (i, objet) in c.couche.objets.iter().enumerate() {
            let Some(style) = c.cache_style.objets.get(i) else {
                continue;
            };
            if !style.visible {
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
                    dessiner_polygone_carte(peintre, anneaux, projector, remplissage, contour);
                }
                Geometrie::MultiPolygone(polys) => {
                    for anneaux in polys {
                        dessiner_polygone_carte(peintre, anneaux, projector, remplissage, contour);
                    }
                }
            }

            if afficher_etiquettes
                && !style.etiquette_carte.is_empty()
                && let Some(centre) = objet.geometrie.centre()
            {
                let pos = projeter(projector, centre);
                if zone.contains(pos) {
                    dessiner_etiquette(
                        peintre,
                        pos + vec2(8.0, -8.0),
                        Align2::LEFT_BOTTOM,
                        &style.etiquette_carte,
                        Color32::from_rgb(
                            eclaircir(style.couleur)[0],
                            eclaircir(style.couleur)[1],
                            eclaircir(style.couleur)[2],
                        ),
                    );
                }
            }
        }
    }

    /// Dessine les objets SIG proches dans la photo 360° et gère le recalage interactif hors mesure active.
    #[allow(clippy::too_many_arguments)]
    pub fn dessiner_et_recaler_dans_photo(
        &mut self,
        ui: &mut Ui,
        photo: &PhotoOuverte,
        cadre: &Cadre,
        reponse: &Response,
        calage: &Calage,
        hauteur_camera: f64,
        interactif: bool,
    ) {
        let Some(c) = &self.couche else {
            return;
        };
        if !c.visible {
            return;
        }
        if let Some(rec) = &self.recalage_photo
            && rec.id_photo != photo.fiche.id
        {
            self.recalage_photo = None;
        }

        let marques = projeter_dans_photo(
            &c.couche,
            &c.cache_style,
            &photo.fiche.id,
            photo.fiche.position,
            cadre.cap_mesure,
            hauteur_camera,
            calage,
            &c.altitudes_sol,
        );

        let peintre = ui.painter_at(cadre.zone);
        let mut pastilles: Vec<(usize, Pos2)> = Vec::new();

        for marque in &marques {
            let Some(style) = c.cache_style.objets.get(marque.index_objet) else {
                continue;
            };
            let [r, g, b] = style.couleur;
            let couleur = Color32::from_rgb(r, g, b);
            let en_recalage = interactif
                && self
                    .recalage_photo
                    .as_ref()
                    .is_some_and(|rec| rec.index_objet == marque.index_objet);
            let selectionne = interactif && c.objet_selectionne == Some(marque.index_objet);

            let pos_etiquette = dessiner_marque_photo(
                &peintre,
                cadre,
                marque,
                couleur,
                selectionne,
                en_recalage,
                &mut pastilles,
            );

            if !style.etiquette_photo.is_empty()
                && let Some(pos) = pos_etiquette
                && cadre.zone.contains(pos)
            {
                let [er, eg, eb] = eclaircir(style.couleur);
                dessiner_etiquette(
                    &peintre,
                    pos + vec2(0.0, -10.0),
                    Align2::CENTER_BOTTOM,
                    &style.etiquette_photo,
                    Color32::from_rgb(er, eg, eb),
                );
            }
        }

        if !interactif {
            return;
        }

        // Gestion du clavier en mode recalage (flèches pour ajuster, Entrée pour valider, Échap pour annuler).
        if let Some(rec) = self.recalage_photo.clone() {
            let maj = ui.input(|i| i.modifiers.shift);
            let pas = if maj {
                PAS_FLECHE_RAPIDE_DEG
            } else {
                PAS_FLECHE_DEG
            }
            .to_radians();
            let (mut dl, mut dt) = (0.0, 0.0);
            if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                dl -= pas;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                dl += pas;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                dt += pas;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                dt -= pas;
            }
            if (dl != 0.0 || dt != 0.0)
                && let Some(c) = &mut self.couche
                && let Some(objet) = c.couche.objets.get_mut(rec.index_objet)
            {
                let entree = objet
                    .recalages
                    .entry(rec.id_photo.clone())
                    .or_insert_with(|| Recalage {
                        decalage: [0.0, 0.0],
                        position: Some([photo.fiche.position.lon, photo.fiche.position.lat]),
                        sequence: photo.fiche.sequence.clone().filter(|s| est_uuid(s)),
                    });
                entree.decalage[0] = normaliser_angle(entree.decalage[0] + dl);
                entree.decalage[1] = (entree.decalage[1] + dt)
                    .clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
                c.marquer_modifiee();
                ui.ctx().request_repaint();
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                self.recalage_photo = None;
                ui.ctx().request_repaint();
            } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                if let Some(c) = &mut self.couche
                    && let Some(objet) = c.couche.objets.get_mut(rec.index_objet)
                {
                    if let Some(init) = rec.decalage_initial {
                        objet.recalages.insert(rec.id_photo.clone(), init);
                    } else {
                        objet.recalages.remove(&rec.id_photo);
                    }
                    c.donnees_a_sauver = true;
                }
                self.recalage_photo = None;
                ui.ctx().request_repaint();
            }
        }

        // Clic droit sur une pastille : demander la fiche PDF de l'objet.
        if reponse.secondary_clicked()
            && let Some(pos_clic) = reponse.interact_pointer_pos()
            && let Some((idx_clique, _)) = pastilles
                .iter()
                .filter_map(|&(idx, p)| {
                    let d = p.distance(pos_clic);
                    (d <= RAYON_CLIC_MARQUE_PX).then_some((idx, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            if let Some(c) = &mut self.couche {
                c.objet_selectionne = Some(idx_clique);
            }
            self.demande_fiche_objet = Some(idx_clique);
            ui.ctx().request_repaint();
            return;
        }

        // Gestion du clic sur une pastille ou sur la nouvelle position en mode recalage.
        if reponse.clicked()
            && let Some(pos_clic) = reponse.interact_pointer_pos()
        {
            let pastille_proche = pastilles
                .iter()
                .filter_map(|&(idx, p)| {
                    let d = p.distance(pos_clic);
                    (d <= RAYON_CLIC_MARQUE_PX).then_some((idx, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(idx, _)| idx);

            if let Some(idx_clique) = pastille_proche {
                let deja = self
                    .recalage_photo
                    .as_ref()
                    .is_some_and(|r| r.index_objet == idx_clique);
                if deja {
                    self.recalage_photo = None;
                } else if let Some(c) = &mut self.couche {
                    c.objet_selectionne = Some(idx_clique);
                    let initial = c
                        .couche
                        .objets
                        .get(idx_clique)
                        .and_then(|o| o.recalages.get(&photo.fiche.id))
                        .cloned();
                    self.recalage_photo = Some(RecalageEnCours {
                        index_objet: idx_clique,
                        id_photo: photo.fiche.id.clone(),
                        decalage_initial: initial,
                    });
                }
                ui.ctx().request_repaint();
            } else if let Some(rec) = self.recalage_photo.clone()
                && let Some(c) = &mut self.couche
                && let Some(objet) = c.couche.objets.get_mut(rec.index_objet)
                && let Some(sommet) = premier_sommet(&objet.geometrie)
            {
                let (lacet_theo, tangage_theo) = direction_theorique(
                    sommet,
                    photo.fiche.position,
                    cadre.cap_mesure,
                    hauteur_camera,
                    calage,
                    &photo.fiche.id,
                    &c.altitudes_sol,
                );
                let dir_clic = cadre.depuis_ecran(pos_clic);
                let lacet_clic = normaliser_angle((dir_clic.cap - cadre.cap_mesure).to_radians());
                let tangage_clic = dir_clic.elevation.to_radians();
                objet.recalages.insert(
                    photo.fiche.id.clone(),
                    Recalage {
                        decalage: [
                            normaliser_angle(lacet_clic - lacet_theo),
                            tangage_clic - tangage_theo,
                        ],
                        position: Some([photo.fiche.position.lon, photo.fiche.position.lat]),
                        sequence: photo.fiche.sequence.clone().filter(|s| est_uuid(s)),
                    },
                );
                c.marquer_modifiee();
                self.recalage_photo = None;
                ui.ctx().request_repaint();
            }
        }
    }
}

fn premier_sommet(g: &Geometrie) -> Option<PointGeo> {
    let mut res = None;
    g.pour_chaque_point(&mut |p| {
        if res.is_none() {
            res = Some(p);
        }
    });
    res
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

fn dessiner_point_carte(
    peintre: &Painter,
    zone: Rect,
    pos: Pos2,
    couleur: Color32,
    selectionne: bool,
) {
    if !zone.expand(12.0).contains(pos) {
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

fn dessiner_polygone_carte(
    peintre: &Painter,
    anneaux: &[Vec<PointGeo>],
    projector: &Projector,
    remplissage: Color32,
    contour: Stroke,
) {
    for (idx, anneau) in anneaux.iter().enumerate() {
        let pts: Vec<Pos2> = anneau
            .iter()
            .map(|p| projeter(projector, p.lon_lat()))
            .collect();
        if pts.len() < 3 {
            continue;
        }
        if idx == 0 {
            peintre.add(Shape::Path(PathShape::convex_polygon(
                pts,
                remplissage,
                contour,
            )));
        } else {
            peintre.add(Shape::closed_line(pts, contour));
        }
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

fn ecrire_atomique(chemin: &Path, octets: &[u8]) -> Result<(), String> {
    let tmp = chemin.with_extension("tmp");
    if fs::write(&tmp, octets).is_ok() && fs::rename(&tmp, chemin).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&tmp);
    fs::write(chemin, octets).map_err(|e| format!("écriture impossible : {e}"))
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
}

impl SessionSig {
    /// Sauvegarde la couche chargée (données GeoJSON dans `chemin_couche`) et retourne le JSON des réglages pour le
    /// stockage d'eframe ; si aucune couche n'est chargée, supprime `chemin_couche` et retourne une chaîne vide.
    pub fn sauvegarder_session(&mut self, chemin_couche: &Path) -> String {
        let Some(c) = &mut self.couche else {
            if chemin_couche.exists() {
                let _ = fs::remove_file(chemin_couche);
            }
            return String::new();
        };
        if c.donnees_a_sauver || !chemin_couche.exists() {
            if let Some(parent) = chemin_couche.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(contenu) = ecrire_geojson(&c.couche)
                && ecrire_atomique(chemin_couche, contenu.as_bytes()).is_ok()
            {
                c.donnees_a_sauver = false;
            }
        }
        let etat = EtatSigSauve {
            nom: c.nom.clone(),
            chemin_geojson: c.chemin_geojson.clone(),
            modifiee: c.modifiee,
            visible: c.visible,
            crs_origine: CrsSauve::depuis_coeur(c.couche.crs_origine),
            colonnes: c.couche.colonnes.clone(),
            style: StyleSauve::depuis_coeur(&c.style),
            filtre: FiltreSauve::depuis_coeur(&c.filtre),
            champs_fiche: c.champs_fiche.clone(),
        };
        serde_json::to_string(&etat).unwrap_or_default()
    }

    /// Restaure silencieusement la couche SIG et ses réglages depuis la session précédente (sans recadrer la carte).
    pub fn restaurer_depuis_session(&mut self, texte_reglages: &str, chemin_couche: &Path) {
        if texte_reglages.trim().is_empty() {
            return;
        }
        let Ok(etat) = serde_json::from_str::<EtatSigSauve>(texte_reglages) else {
            return;
        };
        let Ok(contenu) = fs::read_to_string(chemin_couche) else {
            return;
        };
        let Ok(mut couche) = lire_geojson(&contenu) else {
            return;
        };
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

        let style = etat.style.vers_coeur();
        let filtre = etat.filtre.vers_coeur();
        let cache_style = calculer_style(&couche, &style, &filtre);
        let nom = if etat.nom.is_empty() {
            nom_fichier(chemin_couche)
        } else {
            etat.nom
        };
        self.couche = Some(CoucheChargee {
            couche,
            nom,
            chemin_geojson: etat.chemin_geojson,
            modifiee: etat.modifiee,
            visible: etat.visible,
            style,
            filtre,
            cache_style,
            objet_selectionne: None,
            ajout_sur_carte: false,
            recherche: String::new(),
            champs_fiche: etat.champs_fiche,
            altitudes_sol: HashMap::new(),
            altitudes_demandees: HashSet::new(),
            donnees_a_sauver: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use coeur::sig::{ObjetSig, Valeur};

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
            },
        );
        let couche = CoucheSig {
            objets: vec![ObjetSig {
                id: 0,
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
        chargee.recalculer_style();

        let mut session = SessionSig {
            couche: Some(chargee),
            ..Default::default()
        };
        let json = session.sauvegarder_session(&chemin);
        assert!(!json.is_empty());
        assert!(chemin.exists());
        assert!(!session.couche().unwrap().donnees_a_sauver);

        let mut restauree = SessionSig::default();
        restauree.restaurer_depuis_session(&json, &chemin);
        assert!(restauree.prendre_emprise_a_cadrer().is_none());
        assert!(restauree.message().is_none());

        let c = restauree.couche().expect("couche restaurée");
        assert_eq!(c.nom, "panneaux.geojson");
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
}
