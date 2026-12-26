// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Requêteur géographique flottant (en haut à droite de la carte) :
//! recherche de lieux par autocomplétion IGN et localisation Route + PR + distance dans le département choisi.

use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{
    Align2, Area, Button, Context, Frame, Id, Key, Order, Pos2, Rect, ScrollArea, TextEdit, Ui,
    pos2, vec2,
};
use geo::departements::Departement;
use geo::geodesie::LonLat;
use services::ClientWeb;
use services::requeteur::{
    PointPr, PrRoute, SuggestionLieu, contour_commune, localiser_pr_oriente, normaliser_route,
    prs_de_route, rechercher_lieux, routes_du_departement,
};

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
    EffacerRepere,
}

type RxLieu = mpsc::Receiver<(u64, String, Result<Vec<SuggestionLieu>, String>)>;
type RxContour = mpsc::Receiver<(u64, Result<Option<Vec<Vec<LonLat>>>, String>)>;
type RxPrs = mpsc::Receiver<(String, Result<Vec<PrRoute>, String>)>;

/// État et interface du requêteur géographique.
pub struct RequeteurGeo {
    client: Arc<ClientWeb>,
    departement: &'static Departement,
    champ_lieu: String,
    suggestions: Vec<SuggestionLieu>,
    suggestions_ouvertes: bool,
    /// Réponses déjà reçues, par texte cherché : effacer une lettre ou refaire une recherche n'attend plus le réseau.
    lieux_connus: HashMap<String, Vec<SuggestionLieu>>,
    ticket_lieu: u64,
    en_attente_lieu: Option<Instant>,
    rx_lieu: Option<RxLieu>,
    ticket_contour: u64,
    rx_contour: Option<RxContour>,

    routes: Option<Vec<String>>,
    rx_routes: Option<mpsc::Receiver<Result<Vec<String>, String>>>,
    champ_route: String,
    route_choisie: Option<String>,
    routes_ouvertes: bool,

    prs_route: Vec<PrRoute>,
    rx_prs: Option<RxPrs>,
    champ_pr: String,
    pr_choisi: Option<PrRoute>,
    prs_ouvertes: bool,

    champ_distance: String,
    rx_loc: Option<mpsc::Receiver<Result<PointPr, String>>>,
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
            lieux_connus: HashMap::new(),
            ticket_lieu: 0,
            en_attente_lieu: None,
            rx_lieu: None,
            ticket_contour: 0,
            rx_contour: None,
            routes: None,
            rx_routes: None,
            champ_route: String::new(),
            route_choisie: None,
            routes_ouvertes: false,
            prs_route: Vec::new(),
            rx_prs: None,
            champ_pr: String::new(),
            pr_choisi: None,
            prs_ouvertes: false,
            champ_distance: "0".to_owned(),
            rx_loc: None,
            point_pr: None,
            message_erreur: None,
        }
    }

    /// Repart d'un requêteur neuf : saisies, listes et réponses attendues ne valaient que pour l'ancien département.
    pub fn changer_departement(&mut self, departement: &'static Departement) {
        *self = Self::new(Arc::clone(&self.client), departement);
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
                    self.ticket_lieu += 1;
                    let ticket = self.ticket_lieu;
                    let (tx, rx) = mpsc::channel();
                    self.rx_lieu = Some(rx);
                    let ctx_bg = ctx.clone();
                    let client = Arc::clone(&self.client);
                    let code = self.departement.code;
                    std::thread::spawn(move || {
                        let reponse = rechercher_lieux(&client, &texte, code);
                        let _ = tx.send((ticket, texte, reponse));
                        ctx_bg.request_repaint();
                    });
                }
            } else {
                ctx.request_repaint_after(instant - maintenant);
            }
        }

        if let Some(rx) = &self.rx_lieu
            && let Ok((ticket, texte, res)) = rx.try_recv()
        {
            self.rx_lieu = None;
            if let Ok(liste) = &res {
                self.lieux_connus.insert(texte, liste.clone());
            }
            if ticket == self.ticket_lieu {
                match res {
                    Ok(liste) => {
                        self.suggestions = liste;
                        self.suggestions_ouvertes = !self.suggestions.is_empty();
                        self.message_erreur = None;
                    }
                    Err(e) => self.message_erreur = Some(e),
                }
            }
        }

        if let Some(rx) = &self.rx_contour
            && let Ok((ticket, res)) = rx.try_recv()
        {
            self.rx_contour = None;
            if ticket == self.ticket_contour {
                match res {
                    Ok(Some(anneaux)) => {
                        actions.push(ActionRequeteur::ContourCommune(anneaux));
                        self.message_erreur = None;
                    }
                    Ok(None) => self.message_erreur = Some("Contour introuvable.".to_owned()),
                    Err(e) => self.message_erreur = Some(e),
                }
            }
        }

        if let Some(rx) = &self.rx_routes
            && let Ok(res) = rx.try_recv()
        {
            self.rx_routes = None;
            match res {
                Ok(liste) => {
                    self.routes = Some(liste);
                    self.appliquer_correspondance_exacte_route(ctx);
                    self.message_erreur = None;
                }
                Err(e) => self.message_erreur = Some(e),
            }
        }

        if let Some(rx) = &self.rx_prs
            && let Ok((route, res)) = rx.try_recv()
        {
            self.rx_prs = None;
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

        if let Some(rx) = &self.rx_loc
            && let Ok(res) = rx.try_recv()
        {
            self.rx_loc = None;
            match res {
                Ok(point) => {
                    self.rx_contour = None;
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

    fn assurer_routes_chargees(&mut self, ctx: &Context) {
        if self.routes.is_some() || self.rx_routes.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx_routes = Some(rx);
        let ctx_bg = ctx.clone();
        let client = Arc::clone(&self.client);
        let code = self.departement.code;
        std::thread::spawn(move || {
            let _ = tx.send(routes_du_departement(&client, code));
            ctx_bg.request_repaint();
        });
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

        let (tx, rx) = mpsc::channel();
        self.rx_prs = Some(rx);
        let ctx_bg = ctx.clone();
        let client = Arc::clone(&self.client);
        let code = self.departement.code;
        std::thread::spawn(move || {
            let _ = tx.send((route.clone(), prs_de_route(&client, code, &route)));
            ctx_bg.request_repaint();
        });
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
        self.rx_contour = None;
        actions.push(ActionRequeteur::Centrer {
            position: lieu.position,
            zoom: lieu.zoom_conseille,
            marquer: !lieu.est_commune,
            effacer_contour: true,
        });
        if lieu.est_commune {
            self.ticket_contour += 1;
            let ticket = self.ticket_contour;
            let (tx, rx) = mpsc::channel();
            self.rx_contour = Some(rx);
            let ctx_bg = ctx.clone();
            let client = Arc::clone(&self.client);
            let pos = lieu.position;
            std::thread::spawn(move || {
                let _ = tx.send((ticket, contour_commune(&client, pos)));
                ctx_bg.request_repaint();
            });
        }
    }

    fn lancer_localisation_pr(&mut self, ctx: &Context) {
        let Some(pr) = self.pr_choisi.clone() else {
            return;
        };
        let decalage_m = self.champ_distance.trim().parse::<f64>().unwrap_or(0.0);
        let (tx, rx) = mpsc::channel();
        self.rx_loc = Some(rx);
        self.point_pr = None;
        let ctx_bg = ctx.clone();
        let client = Arc::clone(&self.client);
        std::thread::spawn(move || {
            let _ = tx.send(localiser_pr_oriente(&client, &pr, decalage_m));
            ctx_bg.request_repaint();
        });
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
            let resp = ui.add(
                TextEdit::singleline(&mut self.champ_lieu)
                    .desired_width(largeur_champ)
                    .hint_text("Rechercher un lieu…"),
            );
            if resp.changed() {
                self.suggestions.clear();
                self.suggestions_ouvertes = false;
                self.ticket_lieu += 1;
                self.rx_lieu = None;
                self.en_attente_lieu = None;
                let texte = self.champ_lieu.trim();
                if let Some(connus) = self.lieux_connus.get(texte) {
                    self.suggestions.clone_from(connus);
                    self.suggestions_ouvertes = !connus.is_empty();
                    self.message_erreur = None;
                } else if texte.chars().count() >= LONGUEUR_MIN_LIEU {
                    self.en_attente_lieu = Some(Instant::now() + DELAI_FRAPPE);
                    ui.ctx().request_repaint_after(DELAI_FRAPPE);
                }
            }
            if resp.gained_focus() && !self.suggestions.is_empty() {
                self.suggestions_ouvertes = true;
            }
            if resp.lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter))
                && let Some(premier) = self.suggestions.first().cloned()
            {
                self.choisir_lieu(ui.ctx(), premier, actions);
            }
            if ui
                .add_enabled(!self.champ_lieu.is_empty(), theme::bouton_carre(ui, "✕"))
                .on_hover_text("Effacer la recherche")
                .clicked()
            {
                self.champ_lieu.clear();
                self.suggestions.clear();
                self.suggestions_ouvertes = false;
                self.en_attente_lieu = None;
                self.rx_lieu = None;
                self.rx_contour = None;
                actions.push(ActionRequeteur::EffacerRepere);
            }
        });

        if self.suggestions_ouvertes && !self.suggestions.is_empty() {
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
                    self.pr_choisi.is_some() && self.rx_loc.is_none(),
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

        let en_cours = self.rx_lieu.is_some()
            || self.rx_contour.is_some()
            || self.rx_routes.is_some()
            || self.rx_prs.is_some()
            || self.rx_loc.is_some();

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
    fn un_autre_lieu_abandonne_le_contour_attendu() {
        let mut requeteur = requeteur();
        let (tx, rx) = mpsc::channel();
        requeteur.rx_contour = Some(rx);
        tx.send((requeteur.ticket_contour, Ok(Some(Vec::new()))))
            .unwrap();
        let contexte = Context::default();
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
        let (tx, rx) = mpsc::channel();
        requeteur.route_choisie = Some("D974".to_owned());
        requeteur.rx_prs = Some(rx);
        tx.send(("D974".to_owned(), Err("panne".to_owned())))
            .unwrap();
        requeteur.relever_taches(&Context::default(), &mut Vec::new());
        assert_eq!(requeteur.message_erreur.as_deref(), Some("panne"));
        assert_eq!(requeteur.route_choisie(), None);
    }
}
