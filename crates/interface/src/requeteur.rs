// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Requêteur géographique flottant (en haut à droite de la carte) :
//! recherche de lieux par autocomplétion IGN et localisation Route + PR + distance dans le département choisi.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    Align2, Area, Button, Context, Frame, Id, Key, Order, Pos2, Rect, ScrollArea, TextEdit, Ui,
    pos2, vec2,
};
use geo::Point2;
use geo::departements::Departement;
use geo::geodesie::{LonLat, lambert93_vers_wgs84};
use services::ClientWeb;
use services::panoramax::identifiant_photo;
use services::requeteur::{
    PointPr, PrRoute, SuggestionLieu, contour_commune, localiser_pr_oriente, normaliser_route,
    prs_de_route, rechercher_lieux, routes_du_departement,
};

use crate::tache::Tache;
use crate::theme;

const DELAI_FRAPPE: Duration = Duration::from_millis(120);
const LONGUEUR_MIN_LIEU: usize = 3;
const MAX_ROUTES_AFFICHEES: usize = 10;
const MAX_PRS_AFFICHES: usize = 12;
/// Largeur du contenu du requêteur : les deux lignes de saisie et les listes finissent au même bord droit.
const LARGEUR_CONTENU: f32 = 300.0;
/// Écart entre les cadres flottants et les bords de la carte, en points d'écran.
pub const MARGE_CARTE: f32 = 10.0;
/// Largeur du requêteur, bords du cadre compris.
pub const LARGEUR_CADRE: f32 = LARGEUR_CONTENU + 16.0;
/// Largeur de carte sous laquelle le requêteur déborderait.
pub const LARGEUR_MIN_CARTE: f32 = LARGEUR_CADRE + 2.0 * MARGE_CARTE;

/// Action émise par le requêteur vers la carte.
pub enum ActionRequeteur {
    Centrer {
        position: LonLat,
        zoom: f64,
        marquer: bool,
        effacer_contour: bool,
    },
    ContourCommune(Vec<Vec<LonLat>>),
    OuvrirPhoto(String),
    EffacerRepere,
}

/// Interprétation locale de la saisie dans le champ lieu : coordonnées WGS 84 / Lambert 93 ou UUID Panoramax.
#[derive(Clone, Debug, PartialEq)]
enum SaisieDirecte {
    Coordonnees {
        position: LonLat,
        systeme: &'static str,
    },
    Photo(String),
}

/// Lecture d'un service, sur un fil de fond.
type Lecture<T> = Tache<Result<T, String>>;

/// État et interface du requêteur géographique.
pub struct RequeteurGeo {
    client: Arc<ClientWeb>,
    departement: &'static Departement,
    champ_lieu: String,
    suggestions: Vec<SuggestionLieu>,
    suggestions_ouvertes: bool,
    directe_ouverte: bool,
    focus_demande: bool,
    /// Reconnaît aussi un UUID ou un lien Panoramax dans le champ lieu (activé par les applications à visionneuse).
    accepter_id_photo: bool,
    /// Réponses déjà reçues, par texte cherché : effacer une lettre ou refaire une recherche n'attend plus le réseau.
    lieux_connus: HashMap<String, Vec<SuggestionLieu>>,
    en_attente_lieu: Option<Instant>,
    /// Texte cherché et sa recherche.
    tache_lieu: Option<(String, Lecture<Vec<SuggestionLieu>>)>,
    tache_contour: Option<Lecture<Option<Vec<Vec<LonLat>>>>>,

    routes: Option<Vec<String>>,
    tache_routes: Option<Lecture<Vec<String>>>,
    champ_route: String,
    route_choisie: Option<String>,
    routes_ouvertes: bool,

    prs_route: Vec<PrRoute>,
    /// Route et la lecture de ses PR.
    tache_prs: Option<(String, Lecture<Vec<PrRoute>>)>,
    champ_pr: String,
    pr_choisi: Option<PrRoute>,
    prs_ouvertes: bool,

    champ_distance: String,
    tache_loc: Option<Lecture<PointPr>>,
    /// Dernier point localisé, gardé jusqu'à ce que `prendre_point_pr` le rende.
    point_pr: Option<PointPr>,
    message_erreur: Option<String>,
}

/// Coin supérieur droit du requêteur : à côté de la barre d'outils, ou dessous si la place manque.
fn coin_haut_droit(zone_carte: Rect, barre: Rect, largeur: f32) -> Pos2 {
    let droite = zone_carte.right() - MARGE_CARTE;
    let tient_a_cote = droite - largeur >= barre.right() + MARGE_CARTE;
    let haut = if tient_a_cote {
        zone_carte.top()
    } else {
        barre.bottom()
    };
    pos2(droite, haut + MARGE_CARTE)
}

impl RequeteurGeo {
    pub fn new(client: Arc<ClientWeb>, departement: &'static Departement) -> Self {
        Self {
            client,
            departement,
            champ_lieu: String::new(),
            suggestions: Vec::new(),
            suggestions_ouvertes: false,
            directe_ouverte: false,
            focus_demande: false,
            accepter_id_photo: false,
            lieux_connus: HashMap::new(),
            en_attente_lieu: None,
            tache_lieu: None,
            tache_contour: None,
            routes: None,
            tache_routes: None,
            champ_route: String::new(),
            route_choisie: None,
            routes_ouvertes: false,
            prs_route: Vec::new(),
            tache_prs: None,
            champ_pr: String::new(),
            pr_choisi: None,
            prs_ouvertes: false,
            champ_distance: "0".to_owned(),
            tache_loc: None,
            point_pr: None,
            message_erreur: None,
        }
    }

    /// Repart d'un requêteur neuf : saisies, listes et réponses attendues ne valaient que pour l'ancien département.
    pub fn changer_departement(&mut self, departement: &'static Departement) {
        *self = Self {
            accepter_id_photo: self.accepter_id_photo,
            ..Self::new(Arc::clone(&self.client), departement)
        };
    }

    pub fn route_choisie(&self) -> Option<&str> {
        self.route_choisie.as_deref()
    }

    fn relever_taches(&mut self, ctx: &Context, actions: &mut Vec<ActionRequeteur>) {
        if let Some(instant) = self.en_attente_lieu {
            let maintenant = Instant::now();
            if maintenant >= instant {
                self.en_attente_lieu = None;
                let texte = self.champ_lieu.trim().to_owned();
                if texte.chars().count() >= LONGUEUR_MIN_LIEU {
                    let client = Arc::clone(&self.client);
                    let code = self.departement.code;
                    let cherche = texte.clone();
                    let tache =
                        Tache::lancer(ctx, move || rechercher_lieux(&client, &cherche, code));
                    self.tache_lieu = Some((texte, tache));
                }
            } else {
                ctx.request_repaint_after(instant - maintenant);
            }
        }

        if let Some((texte, tache)) = &mut self.tache_lieu
            && let Some(res) = tache.relever_l_issue()
        {
            let texte = std::mem::take(texte);
            self.tache_lieu = None;
            match res {
                Ok(liste) => {
                    self.lieux_connus.insert(texte, liste.clone());
                    self.suggestions = liste;
                    self.suggestions_ouvertes = !self.suggestions.is_empty();
                    self.message_erreur = None;
                }
                Err(e) => self.message_erreur = Some(e),
            }
        }

        if let Some(tache) = &mut self.tache_contour
            && let Some(res) = tache.relever_l_issue()
        {
            self.tache_contour = None;
            match res {
                Ok(Some(anneaux)) => {
                    actions.push(ActionRequeteur::ContourCommune(anneaux));
                    self.message_erreur = None;
                }
                Ok(None) => self.message_erreur = Some("Contour introuvable.".to_owned()),
                Err(e) => self.message_erreur = Some(e),
            }
        }

        if let Some(tache) = &mut self.tache_routes
            && let Some(res) = tache.relever_l_issue()
        {
            self.tache_routes = None;
            match res {
                Ok(liste) => {
                    self.routes = Some(liste);
                    self.appliquer_correspondance_exacte_route(ctx);
                    self.message_erreur = None;
                }
                Err(e) => self.message_erreur = Some(e),
            }
        }

        if let Some((route, tache)) = &mut self.tache_prs
            && let Some(res) = tache.relever_l_issue()
        {
            let route = std::mem::take(route);
            self.tache_prs = None;
            if self.route_choisie.as_deref() == Some(route.as_str()) {
                match res {
                    Ok(liste) => {
                        self.prs_route = liste;
                        self.message_erreur = None;
                    }
                    Err(e) => {
                        // La route n'est plus choisie : la choisir à nouveau relance la lecture de ses PR.
                        self.route_choisie = None;
                        self.message_erreur = Some(e);
                    }
                }
            }
        }

        if let Some(tache) = &mut self.tache_loc
            && let Some(res) = tache.relever_l_issue()
        {
            self.tache_loc = None;
            match res {
                Ok(point) => {
                    self.tache_contour = None;
                    actions.push(ActionRequeteur::Centrer {
                        position: point.position,
                        zoom: 17.0,
                        marquer: true,
                        effacer_contour: true,
                    });
                    self.point_pr = Some(point);
                    self.message_erreur = None;
                }
                Err(e) => self.message_erreur = Some(e),
            }
        }
    }

    /// Rend une fois le point localisé par route, PR et distance (avec le sens des PR croissants).
    pub fn prendre_point_pr(&mut self) -> Option<PointPr> {
        self.point_pr.take()
    }

    /// Donne le focus au champ de recherche de lieu au prochain affichage.
    pub fn demander_le_focus(&mut self) {
        self.focus_demande = true;
    }

    /// Active la reconnaissance directe d'un identifiant ou lien de photo Panoramax dans le champ lieu.
    pub fn avec_id_photo(mut self) -> Self {
        self.accepter_id_photo = true;
        self
    }

    fn assurer_routes_chargees(&mut self, ctx: &Context) {
        if self.routes.is_some() || self.tache_routes.is_some() {
            return;
        }
        let client = Arc::clone(&self.client);
        let code = self.departement.code;
        self.tache_routes = Some(Tache::lancer(ctx, move || {
            routes_du_departement(&client, code)
        }));
    }

    fn selectionner_route(&mut self, ctx: &Context, route: String) {
        self.champ_route = route.clone();
        self.routes_ouvertes = false;
        self.choisir_route(ctx, route);
    }

    /// Choisit la route et charge ses PR, sans toucher au texte du champ : pendant la frappe, le réécrire (« 1 » en
    /// « D1 ») laisserait le curseur avant le chiffre tapé.
    fn choisir_route(&mut self, ctx: &Context, route: String) {
        if self.route_choisie.as_deref() == Some(route.as_str()) {
            return;
        }
        self.route_choisie = Some(route.clone());
        self.prs_route.clear();
        self.champ_pr.clear();
        self.pr_choisi = None;
        self.prs_ouvertes = false;

        let client = Arc::clone(&self.client);
        let code = self.departement.code;
        let lue = route.clone();
        let tache = Tache::lancer(ctx, move || prs_de_route(&client, code, &lue));
        self.tache_prs = Some((route, tache));
    }

    /// Saisie tapée avant l'arrivée de la liste des routes : la route est choisie si elle existe, sans réécrire le
    /// champ (la forme normalisée y est mise à la sortie du champ).
    fn appliquer_correspondance_exacte_route(&mut self, ctx: &Context) {
        let norm = normaliser_route(&self.champ_route);
        if norm.is_empty() {
            return;
        }
        if self.routes.as_ref().is_some_and(|l| l.contains(&norm)) {
            self.choisir_route(ctx, norm);
        }
    }

    fn routes_filtrees(&self) -> Vec<String> {
        let Some(routes) = &self.routes else {
            return Vec::new();
        };
        let norm = normaliser_route(&self.champ_route);
        routes
            .iter()
            .filter(|r| norm.is_empty() || r.starts_with(&norm))
            .take(MAX_ROUTES_AFFICHEES)
            .cloned()
            .collect()
    }

    fn prs_filtres(&self) -> Vec<PrRoute> {
        let prefixe = self.champ_pr.trim();
        self.prs_route
            .iter()
            .filter(|pr| prefixe.is_empty() || pr.numero.to_string().starts_with(prefixe))
            .take(MAX_PRS_AFFICHES)
            .cloned()
            .collect()
    }

    fn choisir_lieu(
        &mut self,
        ctx: &Context,
        lieu: SuggestionLieu,
        actions: &mut Vec<ActionRequeteur>,
    ) {
        self.champ_lieu = lieu.libelle;
        self.suggestions_ouvertes = false;
        self.message_erreur = None;
        // Le contour d'une commune choisie avant ne doit plus arriver.
        self.tache_contour = None;
        actions.push(ActionRequeteur::Centrer {
            position: lieu.position,
            zoom: lieu.zoom_conseille,
            marquer: !lieu.est_commune,
            effacer_contour: true,
        });
        if lieu.est_commune {
            let client = Arc::clone(&self.client);
            let pos = lieu.position;
            self.tache_contour = Some(Tache::lancer(ctx, move || contour_commune(&client, pos)));
        }
    }

    fn lancer_localisation_pr(&mut self, ctx: &Context) {
        let Some(pr) = self.pr_choisi.clone() else {
            return;
        };
        let decalage_m = self.champ_distance.trim().parse::<f64>().unwrap_or(0.0);
        self.point_pr = None;
        let client = Arc::clone(&self.client);
        self.tache_loc = Some(Tache::lancer(ctx, move || {
            localiser_pr_oriente(&client, &pr, decalage_m)
        }));
    }

    fn nettoyer_distance(&mut self) {
        let brut = self.champ_distance.trim();
        let negatif = brut.starts_with('-');
        let chiffres: String = brut.chars().filter(char::is_ascii_digit).take(4).collect();
        self.champ_distance = if negatif {
            format!("-{chiffres}")
        } else if chiffres.is_empty() {
            String::new()
        } else {
            chiffres
        };
    }

    fn afficher_ligne_lieu(&mut self, ui: &mut Ui, actions: &mut Vec<ActionRequeteur>) {
        ui.horizontal(|ui| {
            // Le champ prend la largeur laissée par le bouton carré.
            let largeur_champ =
                ui.available_width() - ui.spacing().interact_size.y - ui.spacing().item_spacing.x;
            let indication = if self.accepter_id_photo {
                "Lieu, coordonnées ou ID photo…"
            } else {
                "Lieu ou coordonnées…"
            };
            let resp = ui.add(
                TextEdit::singleline(&mut self.champ_lieu)
                    .desired_width(largeur_champ)
                    .hint_text(indication),
            );
            if std::mem::take(&mut self.focus_demande) {
                resp.request_focus();
            }
            if resp.changed() {
                self.suggestions.clear();
                self.suggestions_ouvertes = false;
                self.tache_lieu = None;
                self.en_attente_lieu = None;
                let texte = self.champ_lieu.trim();
                self.directe_ouverte = saisie_directe(texte, self.accepter_id_photo).is_some();
                if !self.directe_ouverte {
                    if let Some(connus) = self.lieux_connus.get(texte) {
                        self.suggestions.clone_from(connus);
                        self.suggestions_ouvertes = !connus.is_empty();
                        self.message_erreur = None;
                    } else if texte.chars().count() >= LONGUEUR_MIN_LIEU {
                        self.en_attente_lieu = Some(Instant::now() + DELAI_FRAPPE);
                        ui.ctx().request_repaint_after(DELAI_FRAPPE);
                    }
                }
            }
            if resp.gained_focus() {
                if saisie_directe(self.champ_lieu.trim(), self.accepter_id_photo).is_some() {
                    self.directe_ouverte = true;
                } else if !self.suggestions.is_empty() {
                    self.suggestions_ouvertes = true;
                }
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(directe) =
                    saisie_directe(self.champ_lieu.trim(), self.accepter_id_photo)
                {
                    self.appliquer_saisie_directe(directe, actions);
                } else if let Some(premier) = self.suggestions.first().cloned() {
                    self.choisir_lieu(ui.ctx(), premier, actions);
                }
            }
            if ui
                .add_enabled(!self.champ_lieu.is_empty(), theme::bouton_carre(ui, "✕"))
                .on_hover_text("Effacer la recherche")
                .clicked()
            {
                self.champ_lieu.clear();
                self.suggestions.clear();
                self.suggestions_ouvertes = false;
                self.directe_ouverte = false;
                self.en_attente_lieu = None;
                self.tache_lieu = None;
                self.tache_contour = None;
                actions.push(ActionRequeteur::EffacerRepere);
            }
        });

        if self.directe_ouverte
            && let Some(directe) = saisie_directe(self.champ_lieu.trim(), self.accepter_id_photo)
        {
            let libelle = match &directe {
                SaisieDirecte::Coordonnees { position, systeme } => {
                    format!(
                        "Aller en {systeme} ({:.6}, {:.6})",
                        position.lat, position.lon
                    )
                }
                SaisieDirecte::Photo(id) => format!("Ouvrir la photo {id}"),
            };
            Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if ui.selectable_label(false, libelle).clicked() {
                    self.appliquer_saisie_directe(directe, actions);
                }
            });
        } else if self.suggestions_ouvertes && !self.suggestions.is_empty() {
            let choix = self.suggestions.clone();
            Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                    for s in choix {
                        let texte = match &s.nature {
                            Some(n) => format!("{} ({n})", s.libelle),
                            None => s.libelle.clone(),
                        };
                        if ui.selectable_label(false, texte).clicked() {
                            self.choisir_lieu(ui.ctx(), s, actions);
                            break;
                        }
                    }
                });
            });
        }
    }

    fn appliquer_saisie_directe(
        &mut self,
        directe: SaisieDirecte,
        actions: &mut Vec<ActionRequeteur>,
    ) {
        self.directe_ouverte = false;
        self.suggestions_ouvertes = false;
        self.tache_contour = None;
        self.message_erreur = None;
        match directe {
            SaisieDirecte::Coordonnees { position, .. } => {
                actions.push(ActionRequeteur::Centrer {
                    position,
                    zoom: 17.0,
                    marquer: true,
                    effacer_contour: true,
                });
            }
            SaisieDirecte::Photo(id) => actions.push(ActionRequeteur::OuvrirPhoto(id)),
        }
    }

    fn afficher_ligne_route_pr(&mut self, ui: &mut Ui) {
        let mut valider_pr = false;
        ui.horizontal(|ui| {
            let r_route = ui.add(
                TextEdit::singleline(&mut self.champ_route)
                    .desired_width(60.0)
                    .hint_text("Route"),
            );
            if r_route.gained_focus() {
                self.assurer_routes_chargees(ui.ctx());
                self.routes_ouvertes = true;
                self.prs_ouvertes = false;
            }
            if r_route.changed() {
                self.assurer_routes_chargees(ui.ctx());
                self.routes_ouvertes = true;
                let norm = normaliser_route(&self.champ_route);
                if self.routes.as_ref().is_some_and(|l| l.contains(&norm)) {
                    self.choisir_route(ui.ctx(), norm);
                } else if self.route_choisie.as_deref() != Some(norm.as_str()) {
                    self.route_choisie = None;
                    self.prs_route.clear();
                    self.pr_choisi = None;
                    self.champ_pr.clear();
                }
            }
            if r_route.lost_focus() {
                let norm = normaliser_route(&self.champ_route);
                if self.routes.as_ref().is_some_and(|l| l.contains(&norm)) {
                    self.selectionner_route(ui.ctx(), norm);
                } else if ui.input(|i| i.key_pressed(Key::Enter))
                    && let Some(premiere) = self.routes_filtrees().into_iter().next()
                {
                    self.selectionner_route(ui.ctx(), premiere);
                }
            }

            ui.label("PR");
            let r_pr = ui.add_enabled(
                self.route_choisie.is_some(),
                TextEdit::singleline(&mut self.champ_pr)
                    .desired_width(36.0)
                    .hint_text("n°"),
            );
            if r_pr.gained_focus() {
                self.prs_ouvertes = true;
                self.routes_ouvertes = false;
            }
            if r_pr.changed() {
                self.prs_ouvertes = true;
                let trim = self.champ_pr.trim();
                self.pr_choisi = trim
                    .parse::<u32>()
                    .ok()
                    .and_then(|num| self.prs_route.iter().find(|p| p.numero == num).cloned());
            }
            if r_pr.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                if self.pr_choisi.is_none()
                    && let Some(premier) = self.prs_filtres().into_iter().next()
                {
                    self.champ_pr = premier.numero.to_string();
                    self.pr_choisi = Some(premier);
                    self.prs_ouvertes = false;
                }
                valider_pr = self.pr_choisi.is_some();
            }

            ui.label("±");
            let r_dist = ui.add_enabled(
                self.pr_choisi.is_some(),
                TextEdit::singleline(&mut self.champ_distance).desired_width(40.0),
            );
            if r_dist.changed() {
                self.nettoyer_distance();
            }
            if r_dist.lost_focus() {
                if self.champ_distance.is_empty() || self.champ_distance == "-" {
                    self.champ_distance = "0".to_owned();
                }
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    valider_pr = self.pr_choisi.is_some();
                }
            }
            ui.label("m");

            if ui
                .add_enabled(
                    self.pr_choisi.is_some() && self.tache_loc.is_none(),
                    // Remplit la fin de la ligne.
                    Button::new("Aller").min_size(vec2(ui.available_width(), 0.0)),
                )
                .clicked()
            {
                valider_pr = true;
            }
        });

        if valider_pr {
            self.lancer_localisation_pr(ui.ctx());
        }

        if self.routes_ouvertes {
            let filtrees = self.routes_filtrees();
            if !filtrees.is_empty() {
                Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical().max_height(130.0).show(ui, |ui| {
                        for r in filtrees {
                            if ui.selectable_label(false, &r).clicked() {
                                self.selectionner_route(ui.ctx(), r);
                                break;
                            }
                        }
                    });
                });
            }
        }

        if self.prs_ouvertes && !self.prs_route.is_empty() {
            let filtres = self.prs_filtres();
            if !filtres.is_empty() {
                Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical().max_height(130.0).show(ui, |ui| {
                        for pr in filtres {
                            let libelle = format!("PR {}", pr.numero);
                            if ui.selectable_label(false, libelle).clicked() {
                                self.champ_pr = pr.numero.to_string();
                                self.pr_choisi = Some(pr);
                                self.prs_ouvertes = false;
                                self.lancer_localisation_pr(ui.ctx());
                                break;
                            }
                        }
                    });
                });
            }
        }
    }

    /// Affiche le requêteur en haut à droite de `zone_carte`, sans recouvrir la `barre` d'outils,
    /// et retourne les actions pour la carte.
    pub fn afficher(
        &mut self,
        ctx: &Context,
        zone_carte: Rect,
        barre: Rect,
    ) -> Vec<ActionRequeteur> {
        let mut actions = Vec::new();
        self.relever_taches(ctx, &mut actions);

        let en_cours = self.tache_lieu.is_some()
            || self.tache_contour.is_some()
            || self.tache_routes.is_some()
            || self.tache_prs.is_some()
            || self.tache_loc.is_some();

        let id = Id::unique("requeteur_geo");
        // Largeur de l'image précédente ; inconnue à la première, le requêteur se place sous la barre.
        let largeur = ctx
            .memory(|m| m.area_rect(id))
            .map_or(f32::INFINITY, |rect| rect.width());
        Area::new(id)
            .order(Order::Middle)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(coin_haut_droit(zone_carte, barre, largeur))
            .show(ctx, |ui| {
                Frame::window(ui.style()).show(ui, |ui| {
                    ui.set_width(LARGEUR_CONTENU);
                    self.afficher_ligne_lieu(ui, &mut actions);
                    self.afficher_ligne_route_pr(ui);
                    if en_cours || self.message_erreur.is_some() {
                        if en_cours {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                theme::note(ui, "Requête IGN…");
                            });
                        }
                        if let Some(err) = &self.message_erreur {
                            let couleur = theme::texte_colore(ui, theme::COULEUR_VIGILANCE);
                            theme::alerte(ui, couleur, err);
                        }
                    }
                });
            });

        actions
    }
}

/// Reconnaît une saisie directe de coordonnées ou, si `accepter_id_photo` est vrai, un identifiant/lien Panoramax.
fn saisie_directe(texte: &str, accepter_id_photo: bool) -> Option<SaisieDirecte> {
    if let Some((position, systeme)) = analyser_coordonnees(texte) {
        return Some(SaisieDirecte::Coordonnees { position, systeme });
    }
    if accepter_id_photo {
        identifiant_photo(texte).map(SaisieDirecte::Photo)
    } else {
        None
    }
}

/// Lit une paire de coordonnées en WGS 84 (degrés) ou Lambert 93 (mètres, EPSG:2154).
pub fn analyser_coordonnees(texte: &str) -> Option<(LonLat, &'static str)> {
    let (a_str, b_str) = separer_paire(texte.trim())?;
    let a = parser_nombre(a_str)?;
    let b = parser_nombre(b_str)?;

    if (90_000.0..=1_300_000.0).contains(&a) && (6_000_000.0..=7_200_000.0).contains(&b) {
        return Some((lambert93_vers_wgs84(Point2 { x: a, y: b }), "Lambert 93"));
    }

    let a_decimale = a_str.contains('.') || a_str.contains(',');
    let b_decimale = b_str.contains('.') || b_str.contains(',');
    if !a_decimale && !b_decimale {
        return None;
    }

    if (40.0..=52.0).contains(&a) && (-6.0..=11.0).contains(&b) {
        return Some((LonLat { lon: b, lat: a }, "WGS 84"));
    }
    if (-6.0..=11.0).contains(&a) && (40.0..=52.0).contains(&b) {
        return Some((LonLat { lon: a, lat: b }, "WGS 84"));
    }
    if a.abs() <= 90.0 && b.abs() <= 180.0 {
        return Some((LonLat { lon: b, lat: a }, "WGS 84"));
    }
    None
}

fn separer_paire(texte: &str) -> Option<(&str, &str)> {
    if let Some((a, b)) = texte.split_once(';') {
        return (!b.contains(';')).then_some((a.trim(), b.trim()));
    }
    if let Some((a, b)) = texte.split_once(',')
        && !b.contains(',')
    {
        let (a, b) = (a.trim(), b.trim());
        if !a.is_empty()
            && !b.is_empty()
            && !a.contains(char::is_whitespace)
            && !b.contains(char::is_whitespace)
        {
            return Some((a, b));
        }
    }
    let morceaux: Vec<&str> = texte.split_whitespace().collect();
    if morceaux.len() == 2 {
        return Some((morceaux[0].trim_end_matches(',').trim(), morceaux[1].trim()));
    }
    None
}

fn parser_nombre(texte: &str) -> Option<f64> {
    let normalise = texte.replace(',', ".");
    normalise.parse::<f64>().ok().filter(|n| n.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LARGEUR: f32 = 280.0;

    fn requeteur_et_barre(largeur_carte: f32, barre: Rect) -> Rect {
        let zone = Rect::from_min_max(pos2(0.0, 0.0), pos2(largeur_carte, 600.0));
        let coin = coin_haut_droit(zone, barre, LARGEUR);
        Rect::from_min_max(pos2(coin.x - LARGEUR, coin.y), pos2(coin.x, coin.y + 60.0))
    }

    #[test]
    fn requeteur_sous_la_barre_si_la_carte_est_etroite() {
        let barre = Rect::from_min_max(pos2(10.0, 10.0), pos2(390.0, 70.0));
        let requeteur = requeteur_et_barre(400.0, barre);
        assert!(!requeteur.intersects(barre));
        assert_eq!(requeteur.top(), barre.bottom() + MARGE_CARTE);
    }

    #[test]
    fn requeteur_a_cote_de_la_barre_si_la_carte_est_large() {
        let barre = Rect::from_min_max(pos2(10.0, 10.0), pos2(700.0, 45.0));
        let requeteur = requeteur_et_barre(1500.0, barre);
        assert!(!requeteur.intersects(barre));
        assert_eq!(requeteur.top(), MARGE_CARTE);
    }

    fn requeteur() -> RequeteurGeo {
        let application = services::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        RequeteurGeo::new(
            Arc::new(ClientWeb::new(application, None)),
            Departement::cote_dor(),
        )
    }

    #[test]
    fn changer_de_departement_oublie_saisies_et_listes() {
        let mut requeteur = requeteur();
        requeteur.champ_lieu = "Dijon".to_owned();
        requeteur.routes = Some(vec!["D974".to_owned()]);
        requeteur.route_choisie = Some("D974".to_owned());
        let jura = Departement::trouver("39").expect("Jura");
        requeteur.changer_departement(jura);
        assert_eq!(requeteur.departement, jura);
        assert!(requeteur.champ_lieu.is_empty());
        assert!(requeteur.routes.is_none());
        assert_eq!(requeteur.route_choisie(), None);
    }

    #[test]
    fn changer_de_departement_garde_la_reconnaissance_des_identifiants_de_photos() {
        let mut requeteur = requeteur().avec_id_photo();
        requeteur.changer_departement(Departement::trouver("39").expect("Jura"));
        assert!(requeteur.accepter_id_photo);
    }

    #[test]
    fn un_autre_lieu_abandonne_le_contour_attendu() {
        let mut requeteur = requeteur();
        let contexte = Context::default();
        requeteur.tache_contour = Some(Tache::lancer(&contexte, || Ok(Some(Vec::new()))));
        let mut actions = Vec::new();
        let adresse = SuggestionLieu {
            libelle: "1 rue de la Liberté".to_owned(),
            nature: None,
            position: geo::geodesie::LonLat {
                lon: 5.04,
                lat: 47.32,
            },
            zoom_conseille: 17.0,
            est_commune: false,
        };
        requeteur.choisir_lieu(&contexte, adresse, &mut actions);
        assert!(requeteur.tache_contour.is_none());
        requeteur.relever_taches(&contexte, &mut actions);
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, ActionRequeteur::ContourCommune(_)))
        );
    }

    #[test]
    fn une_route_en_panne_peut_etre_choisie_a_nouveau() {
        let mut requeteur = requeteur();
        let contexte = Context::default();
        requeteur.route_choisie = Some("D974".to_owned());
        let tache = Tache::lancer(&contexte, || Err("panne".to_owned()));
        requeteur.tache_prs = Some(("D974".to_owned(), tache));
        relever_jusqu_a(&mut requeteur, |r| r.tache_prs.is_none());
        assert_eq!(requeteur.message_erreur.as_deref(), Some("panne"));
        assert_eq!(requeteur.route_choisie(), None);
    }

    /// Relève les tâches jusqu'à ce que `fini` soit vrai, 5 s au plus.
    fn relever_jusqu_a(requeteur: &mut RequeteurGeo, fini: impl Fn(&RequeteurGeo) -> bool) {
        let limite = Instant::now() + Duration::from_secs(5);
        while !fini(requeteur) && Instant::now() < limite {
            requeteur.relever_taches(&Context::default(), &mut Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(fini(requeteur));
    }

    #[test]
    fn une_localisation_interrompue_libere_le_requeteur() {
        let mut requeteur = requeteur();
        requeteur.tache_loc = Some(Tache::lancer(&Context::default(), || panic!("essai")));
        relever_jusqu_a(&mut requeteur, |r| r.tache_loc.is_none());
        assert!(requeteur.message_erreur.is_some());
    }

    #[test]
    fn demander_le_focus_active_le_champ_de_lieu() {
        let mut requeteur = requeteur();
        let contexte = Context::default();
        let zone = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let barre = Rect::from_min_size(pos2(10.0, 10.0), vec2(40.0, 120.0));

        contexte
            .run_ui(Default::default(), |ui| {
                requeteur.afficher(ui.ctx(), zone, barre);
            })
            .textures_delta
            .clear();
        assert!(!contexte.text_edit_focused());

        requeteur.demander_le_focus();
        contexte
            .run_ui(Default::default(), |ui| {
                requeteur.afficher(ui.ctx(), zone, barre);
            })
            .textures_delta
            .clear();
        assert!(contexte.text_edit_focused());
        assert!(!requeteur.focus_demande);
    }

    #[test]
    fn analyser_coordonnees_lit_wgs84_et_lambert93_sans_confondre_une_adresse() {
        let (p, sys) = analyser_coordonnees("47.321540, 5.041230").expect("WGS 84");
        assert_eq!(sys, "WGS 84");
        assert!((p.lat - 47.32154).abs() < 1e-6 && (p.lon - 5.04123).abs() < 1e-6);

        let (p_fr, sys_fr) = analyser_coordonnees("47,321540 ; 5,041230").expect("WGS 84 fr");
        assert_eq!(sys_fr, "WGS 84");
        assert!((p_fr.lat - 47.32154).abs() < 1e-6);

        let (p_lonlat, _) = analyser_coordonnees("5.04123, 47.32154").expect("lon lat France");
        assert!((p_lonlat.lat - 47.32154).abs() < 1e-6);

        let (p_l93, sys_l93) = analyser_coordonnees("854312.4 6692841.2").expect("Lambert 93");
        assert_eq!(sys_l93, "Lambert 93");
        assert!((p_l93.lat - 47.32).abs() < 0.05 && (p_l93.lon - 5.04).abs() < 0.05);

        let (p_esp, _) =
            analyser_coordonnees("47.321540 , 5.041230").expect("espace avant virgule");
        assert!((p_esp.lat - 47.32154).abs() < 1e-6 && (p_esp.lon - 5.04123).abs() < 1e-6);
        let (_, sys_l93_esp) =
            analyser_coordonnees("854312.4 , 6692841.2").expect("Lambert 93 virgule espacée");
        assert_eq!(sys_l93_esp, "Lambert 93");

        assert_eq!(analyser_coordonnees("21000 Dijon"), None);
        assert_eq!(analyser_coordonnees("12 45"), None);
        assert_eq!(analyser_coordonnees("47,32"), None);
        assert_eq!(analyser_coordonnees("12, rue de la Paix"), None);
    }

    #[test]
    fn saisie_directe_reconnait_coordonnees_et_uuid_selon_l_option_photo() {
        let mut requeteur = requeteur();
        let id = "333ff0ba-b1e5-4038-983f-5cff95b45f6b";
        let lien = format!("https://panoramax.ign.fr/#focus=pic&pic={id}");
        assert!(!requeteur.accepter_id_photo);
        assert_eq!(saisie_directe(&lien, false), None);
        assert_eq!(
            saisie_directe(&lien, true),
            Some(SaisieDirecte::Photo(id.to_owned()))
        );
        requeteur = requeteur.avec_id_photo();
        assert!(requeteur.accepter_id_photo);

        let mut actions = Vec::new();
        requeteur.appliquer_saisie_directe(SaisieDirecte::Photo(id.to_owned()), &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [ActionRequeteur::OuvrirPhoto(u)] if u == id
        ));

        actions.clear();
        let pos = LonLat {
            lon: 5.04123,
            lat: 47.32154,
        };
        requeteur.appliquer_saisie_directe(
            SaisieDirecte::Coordonnees {
                position: pos,
                systeme: "WGS 84",
            },
            &mut actions,
        );
        assert!(matches!(
            actions.as_slice(),
            [ActionRequeteur::Centrer { position, zoom, marquer: true, effacer_contour: true }]
                if (*zoom - 17.0).abs() < 1e-9 && (position.lat - 47.32154).abs() < 1e-6
        ));
    }
}
