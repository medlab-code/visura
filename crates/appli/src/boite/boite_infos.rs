// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Boîte d'informations sous la carte, repliable : en haut ce sur quoi on travaille (« Mesures », « Photo », « Favoris »,
//! « SIG »), en bas les réglages et outils (« Simulation », « Dessus », « Filtres », « Application »)
//! (`barre_onglets`). La mesure qui démarre ouvre « Mesures » ; la simulation ouvre « Simulation ».

use std::path::Path;

use eframe::egui::{Align, Frame, Label, Layout, Margin, Popup, RichText, ScrollArea, Ui, vec2};
use interface::theme::{COULEUR_DANGER, alerte};

use crate::boite::barre_onglets::{Clic, HAUTEUR_BAS, Repli, Signaux, barre_du_bas, barre_du_haut};
use crate::boite::fiche::{
    ESPACE_FICHES, MARGE_CONTENU, bouton_icone_ou_raison, fiche, fiche_selon, fiche_vide,
    interrupteur, intertitre,
};
use crate::boite::onglet_application::{CarteGraphique, onglet_application};
use crate::boite::onglet_dessus::onglet_dessus;
use crate::boite::onglet_favoris::{Renommage, onglet_favoris};
use crate::boite::onglet_filtres::onglet_filtres;
use crate::boite::onglet_photo::onglet_photo;
use crate::dessus::export_dessus::ExportDessus;
use crate::dessus::vue_dessus::VueDuDessus;
use crate::dossier::EtatDuDossier;
use crate::favoris::Favoris;
use crate::filtres::{Filtres, formater_date_fr};
use crate::icones::Icone;
use crate::mesures::export::{ExportMesures, Format};
use crate::mesures::ligne_de_mesure::{RenommageMesure, terminer_le_renommage};
use crate::mesures::mesure_hauteur::{Mesures, SessionHauteur};
use crate::mesures::panneau_hauteur;
use crate::mesures::panneau_largeur;
use crate::mesures::panneau_releve;
use crate::mesures::preparation::Preparations;
use crate::mesures::releve::OutilPhoto;
use crate::photo::PhotoOuverte;
use crate::photo::carte_dates::Legende;
use crate::services_reseau::VerificationServices;
use crate::sig::SessionSig;
use crate::sig::panneau_sig::{self, ActionSig};
use crate::simulation::panneau;

/// Onglet de la boîte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onglet {
    Mesures,
    Photo,
    Favoris,
    Sig,
    Simulation,
    Dessus,
    Filtres,
    Application,
}

impl Onglet {
    /// Barre du haut : ce sur quoi on travaille.
    pub const HAUT: [Onglet; 4] = [Onglet::Mesures, Onglet::Photo, Onglet::Favoris, Onglet::Sig];
    /// Barre du bas : les réglages et la simulation.
    pub const BAS: [Onglet; 4] = [
        Onglet::Simulation,
        Onglet::Dessus,
        Onglet::Filtres,
        Onglet::Application,
    ];

    /// Chaîne courte du stockage de l'application.
    pub fn en_chaine(self) -> &'static str {
        match self {
            Onglet::Mesures => "mesures",
            Onglet::Photo => "photo",
            Onglet::Favoris => "favoris",
            Onglet::Simulation => "simulation",
            Onglet::Dessus => "dessus",
            Onglet::Sig => "sig",
            Onglet::Filtres => "filtres",
            Onglet::Application => "application",
        }
    }

    /// Onglet de la chaîne du stockage ; « Photo » si elle est inconnue.
    pub fn depuis_chaine(chaine: &str) -> Self {
        match chaine {
            "mesures" => Onglet::Mesures,
            "favoris" => Onglet::Favoris,
            "simulation" => Onglet::Simulation,
            "dessus" => Onglet::Dessus,
            "sig" => Onglet::Sig,
            "filtres" => Onglet::Filtres,
            // « services » : son nom jusqu'au 22/12/2026.
            "application" | "services" => Onglet::Application,
            _ => Onglet::Photo,
        }
    }

    /// Nom affiché dans la barre d'onglets.
    pub fn nom(self) -> &'static str {
        match self {
            Onglet::Mesures => "Mesures",
            Onglet::Photo => "Photo",
            Onglet::Favoris => "Favoris",
            Onglet::Simulation => "Simulation",
            Onglet::Dessus => "Dessus",
            Onglet::Sig => "SIG",
            Onglet::Filtres => "Filtres",
            Onglet::Application => "Application",
        }
    }

    /// Nom en toutes lettres, pour l'infobulle.
    pub fn nom_complet(self) -> &'static str {
        match self {
            Onglet::Dessus => "Vue du dessus",
            autre => autre.nom(),
        }
    }

    pub fn icone(self) -> Icone {
        match self {
            Onglet::Mesures => Icone::Mesures,
            Onglet::Photo => Icone::Photo,
            Onglet::Favoris => Icone::Favoris,
            Onglet::Simulation => Icone::Crayon,
            Onglet::Dessus => Icone::Dessus,
            Onglet::Sig => Icone::Sig,
            Onglet::Filtres => Icone::Filtres,
            Onglet::Application => Icone::Informations,
        }
    }
}

/// Ce que la boîte demande à l'application après une image.
#[derive(Default)]
pub struct ReponseBoite {
    /// Photo à ouvrir : un favori cliqué (avec le cap demandé) ou une mesure de la liste.
    pub a_ouvrir: Option<ChoixPhoto>,
    /// La photo affichée est demandée aux favoris.
    pub ajouter_favori: bool,
    /// L'enregistrement des favoris dans un fichier est demandé.
    pub exporter_favoris: bool,
    /// La lecture des favoris d'un fichier est demandée.
    pub importer_favoris: bool,
    /// L'export des mesures est demandé, dans ce format.
    pub exporter_mesures: Option<Format>,
    /// L'enregistrement du dossier de travail est demandé.
    pub enregistrer_dossier: bool,
    /// L'ouverture d'un dossier de travail est demandée.
    pub ouvrir_dossier: bool,
    /// Les fichiers `.visura` doivent s'ouvrir ici par double-clic, ou ne plus le faire.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub associer_les_dossiers: Option<bool>,
    /// Une nouvelle vérification des services web est demandée.
    pub verifier_services: bool,
    /// Le vidage du cache disque est demandé.
    pub vider_cache: bool,
    /// La limite à 30 images par seconde doit être mise ou retirée.
    pub basculer_cadence: bool,
    /// La fenêtre « À propos » est demandée.
    pub ouvrir_a_propos: bool,
    /// La fenêtre des raccourcis clavier est demandée.
    pub ouvrir_raccourcis: bool,
    /// Au moins un critère de filtrage des photos a changé.
    pub filtres_modifies: bool,
    /// L'instance Panoramax sélectionnée a changé.
    pub instance_modifiee: bool,
    /// Le département choisi a changé.
    pub departement_modifie: bool,
    /// Identifiant (UUID) saisi pour le filtre par séquence.
    pub appliquer_sequence: Option<String>,
    /// Le filtre par séquence doit être retiré.
    pub retirer_sequence: bool,
    /// La vue du dessus doit être allumée ou éteinte.
    pub basculer_dessus: bool,
    /// Action demandée dans l'onglet « SIG ».
    pub action_sig: Option<ActionSig>,
}

/// Photo à ouvrir depuis la boîte : son identifiant et, pour un favori, le cap de vision demandé (degrés).
pub struct ChoixPhoto {
    pub id: String,
    pub cap: Option<f64>,
}

impl ChoixPhoto {
    pub fn seule(id: String) -> Self {
        Self { id, cap: None }
    }
}

/// État de la boîte : onglet choisi, repliée ou non.
pub struct Boite {
    pub onglet: Onglet,
    pub repliee: bool,
    /// Seule dans la colonne : elle reste ouverte.
    pub seule: bool,
    /// Contenu du champ « Aller à une photo » de l'onglet « Photo ».
    id_saisi: String,
    /// Contenu du champ « Depuis le » de l'onglet « Filtres ».
    date_saisie: String,
    /// Contenu du champ « Séquence » de l'onglet « Filtres ».
    sequence_saisie: String,
    /// Favori en cours de renommage.
    renommage: Option<Renommage>,
    /// Mesure en cours de renommage dans l'onglet « Mesures ».
    renommage_mesure: Option<RenommageMesure>,
    /// Message du dernier export ou import de favoris, tant qu'une autre opération n'a pas commencé.
    message_favoris: Option<String>,
    /// Onglet que voulait l'outil actif à l'image précédente.
    onglet_de_l_outil: Option<Onglet>,
}

/// État emprunté par [`Boite::afficher`] : regroupe les données des différents onglets sans tuples anonymes.
pub struct ContexteBoite<'a> {
    pub hauteur: &'a mut SessionHauteur,
    pub export_mesures: &'a ExportMesures,
    pub photo: Option<&'a PhotoOuverte>,
    pub legende: Legende<'a>,
    pub dessus: &'a mut VueDuDessus,
    pub limite_texture: u32,
    pub export_dessus: &'a mut ExportDessus,
    /// Liste des favoris, que l'onglet « Favoris » modifie (renommage, suppression, réorganisation).
    pub favoris: &'a mut Favoris,
    pub ajout_en_cours: bool,
    pub fichier_en_cours: bool,
    pub services: &'a VerificationServices,
    pub vidage_cache_en_cours: bool,
    pub carte_graphique: &'a CarteGraphique,
    pub cadence_limitee: bool,
    pub dossier: EtatDuDossier<'a>,
    pub filtres: &'a mut Filtres,
    pub sig: &'a mut SessionSig,
    pub fiche_en_cours: bool,
    pub fiche_info: Option<(&'a str, Option<&'a Path>)>,
}

impl Boite {
    pub fn new(onglet: Onglet, repliee: bool) -> Self {
        Self {
            onglet,
            repliee,
            seule: false,
            id_saisi: String::new(),
            date_saisie: String::new(),
            sequence_saisie: String::new(),
            renommage: None,
            renommage_mesure: None,
            message_favoris: None,
            onglet_de_l_outil: None,
        }
    }

    /// Initialise le champ date depuis la configuration chargée.
    pub fn initialiser_filtres(&mut self, filtres: &Filtres) {
        self.date_saisie = filtres
            .criteres
            .depuis
            .as_deref()
            .map(formater_date_fr)
            .unwrap_or_default();
    }

    /// Met à jour le champ séquence avec l'UUID résolu.
    pub fn synchroniser_sequence(&mut self, id: &str) {
        self.sequence_saisie = id.to_owned();
    }

    /// Message du dernier export ou import de favoris, affiché dans l'onglet « Favoris ».
    pub fn noter_le_message_de_favoris(&mut self, message: String) {
        self.message_favoris = Some(message);
    }

    /// À appeler à chaque image : l'outil qui démarre ouvre son onglet, boîte dépliée ; ensuite, l'onglet choisi reste.
    pub fn suivre_l_outil(&mut self, outil: Option<OutilPhoto>) {
        let voulu = outil.map(|outil| match outil {
            OutilPhoto::Hauteur | OutilPhoto::Largeur => Onglet::Mesures,
            OutilPhoto::Simulation => Onglet::Simulation,
            OutilPhoto::Releve => Onglet::Sig,
        });
        if let Some(onglet) = voulu.filter(|_| voulu != self.onglet_de_l_outil) {
            self.ouvrir(onglet);
        }
        self.onglet_de_l_outil = voulu;
    }

    /// Valide et termine un éventuel renommage de mesure ou de favori (avant un enregistrement par `Ctrl+S`).
    pub fn terminer_les_renommages(&mut self, mesures: &mut Mesures, favoris: &mut Favoris) {
        terminer_le_renommage(&mut self.renommage_mesure, mesures);
        if let Some(renommage) = self.renommage.take() {
            renommage.appliquer(favoris);
        }
    }

    /// Ouvre l'onglet, boîte dépliée.
    pub fn ouvrir(&mut self, onglet: Onglet) {
        self.onglet = onglet;
        self.repliee = false;
    }

    /// Barre du haut, contenu de l'onglet, barre du bas (les deux barres seules si la boîte est repliée).
    pub fn afficher(&mut self, ui: &mut Ui, ctx: ContexteBoite<'_>) -> ReponseBoite {
        let ContexteBoite {
            hauteur,
            export_mesures,
            photo,
            legende,
            dessus,
            limite_texture,
            export_dessus: export,
            favoris,
            ajout_en_cours,
            fichier_en_cours,
            services,
            vidage_cache_en_cours,
            carte_graphique,
            cadence_limitee,
            dossier,
            filtres,
            sig,
            fiche_en_cours,
            fiche_info,
        } = ctx;
        let resume_filtres = filtres
            .criteres
            .est_actif()
            .then(|| filtres.criteres.resume());
        let signaux = Signaux {
            mesures: hauteur.mesures.nombre_total(),
            favoris: favoris.nombre(),
            objets_sig: sig.nombre_objets(),
            alerte_services: services.a_un_echec(),
            simulation_active: hauteur.simulation.active(),
            filtres: resume_filtres.as_deref(),
        };
        let espacement = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
        let repli = self.repli();
        let repliee = repli == Repli::Repliee;
        let choisi = (!repliee).then_some(self.onglet);
        let largeur = ui.available_width();
        let mut clic = barre_du_haut(ui, choisi, &signaux, repli);
        let hauteur_du_contenu = ui.available_height() - HAUTEUR_BAS;
        let mut reponse = ReponseBoite::default();
        if !repliee {
            let onglet = self.onglet;
            reponse = zone_du_contenu(
                ui,
                hauteur_du_contenu,
                espacement,
                onglet,
                |ui| match onglet {
                    Onglet::Mesures => {
                        let SessionHauteur {
                            mesures,
                            preparations,
                            ..
                        } = hauteur;
                        onglet_mesures(
                            ui,
                            (mesures, export_mesures),
                            preparations,
                            photo,
                            &mut self.renommage_mesure,
                        )
                    }
                    Onglet::Simulation => onglet_simulation(ui, hauteur),
                    Onglet::Photo => onglet_photo(ui, &mut self.id_saisi, photo, legende, filtres),
                    Onglet::Favoris => onglet_favoris(
                        ui,
                        favoris,
                        photo,
                        &mut self.renommage,
                        &mut self.message_favoris,
                        (ajout_en_cours, fichier_en_cours),
                    ),
                    Onglet::Dessus => {
                        let preparations = &mut hauteur.preparations;
                        onglet_dessus(ui, (dessus, export), preparations, photo, limite_texture)
                    }
                    Onglet::Sig => onglet_sig(ui, hauteur, (sig, fiche_en_cours, fiche_info)),
                    Onglet::Filtres => onglet_filtres(
                        ui,
                        filtres,
                        &mut self.date_saisie,
                        &mut self.sequence_saisie,
                    ),
                    Onglet::Application => onglet_application(
                        ui,
                        services,
                        vidage_cache_en_cours,
                        carte_graphique,
                        cadence_limitee,
                        dossier,
                    ),
                },
            );
            if reponse.retirer_sequence {
                self.sequence_saisie.clear();
            }
        }
        clic = barre_du_bas(ui, largeur, choisi, &signaux).or(clic);
        self.suivre_le_clic(clic);
        if repliee || self.onglet != Onglet::Favoris {
            self.renommage = None;
        }
        if repliee || self.onglet != Onglet::Mesures {
            self.renommage_mesure = None;
        }
        reponse
    }

    fn repli(&self) -> Repli {
        if self.seule {
            Repli::Impossible
        } else if self.repliee {
            Repli::Repliee
        } else {
            Repli::Depliee
        }
    }

    /// Un clic sur un onglet le choisit et déplie la boîte.
    fn suivre_le_clic(&mut self, clic: Option<Clic>) {
        match clic {
            Some(Clic::Onglet(onglet)) => self.ouvrir(onglet),
            Some(Clic::Replier) => self.repliee = !self.repliee,
            None => {}
        }
    }
}

/// Contenu d'un onglet, entre les deux barres : il défile seul, et chaque onglet garde sa position.
fn zone_du_contenu<R>(
    ui: &mut Ui,
    hauteur: f32,
    espacement: f32,
    onglet: Onglet,
    contenu: impl FnOnce(&mut Ui) -> R,
) -> R {
    ScrollArea::vertical()
        .id_salt(onglet.en_chaine())
        .max_height(hauteur)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::NONE
                .inner_margin(Margin::same(MARGE_CONTENU))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = espacement;
                    contenu(ui)
                })
                .inner
        })
        .inner
}

/// Texte grisé qui renvoie à l'action utile.
pub fn texte_grise(ui: &mut Ui, texte: &str) {
    ui.add(Label::new(RichText::new(texte).weak()).wrap());
}

/// « Toutes les mesures », et à droite le bouton d'export ; rend le format choisi dans son menu.
fn titre_et_export(ui: &mut Ui, mesures: &Mesures, export: &ExportMesures) -> Option<Format> {
    let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(taille, Layout::right_to_left(Align::Center), |ui| {
        let raison = export.raison_de_l_interdiction(mesures);
        let bouton = bouton_icone_ou_raison(ui, Icone::Exporter, "Exporter les mesures", raison);
        let mut format = None;
        Popup::menu(&bouton).show(|ui| {
            if ui.button("CSV (tableur français)").clicked() {
                format = Some(Format::Csv);
            }
            if ui.button("GeoJSON (QGIS)").clicked() {
                format = Some(Format::GeoJson);
            }
        });
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            intertitre(ui, "Toutes les mesures");
        });
        format
    })
    .inner
}

/// Objet en cours de relevé, puis la couche.
fn onglet_sig(
    ui: &mut Ui,
    hauteur: &mut SessionHauteur,
    (sig, fiche_en_cours, fiche_info): (&mut SessionSig, bool, Option<(&str, Option<&Path>)>),
) -> ReponseBoite {
    let mut a_ouvrir = None;
    if hauteur.releve.actif() {
        a_ouvrir = fiche_selon(ui, true, |ui| panneau_releve::afficher(ui, hauteur, sig));
        ui.add_space(ESPACE_FICHES);
    }
    ReponseBoite {
        a_ouvrir: a_ouvrir.map(ChoixPhoto::seule),
        action_sig: panneau_sig::afficher(ui, sig, fiche_en_cours, fiche_info),
        ..ReponseBoite::default()
    }
}

/// Mesure en cours, puis toutes les mesures.
fn onglet_mesures(
    ui: &mut Ui,
    (mesures, export): (&mut Mesures, &ExportMesures),
    preparations: &mut Preparations,
    photo: Option<&PhotoOuverte>,
    renommage: &mut Option<RenommageMesure>,
) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    if let Some(avertissement) = &mesures.avertissement {
        alerte(ui, COULEUR_DANGER, avertissement);
    }
    let en_cours = photo.filter(|_| mesures.outil_de_photo_actif());
    if let Some(photo) = en_cours {
        fiche_selon(ui, true, |ui| {
            if mesures.largeur_active() {
                panneau_largeur::commandes_et_bilan(ui, mesures);
            } else {
                panneau_hauteur::commandes_et_alertes(ui, mesures, preparations, photo);
            }
        });
    }
    let mut reponse = ReponseBoite {
        exporter_mesures: titre_et_export(ui, mesures, export),
        ..ReponseBoite::default()
    };
    if let Some(message) = export.message() {
        texte_grise(ui, message);
        if let Some(dossier) = export.dossier() {
            crate::enregistrer_sous::lien_ouvrir_dossier(ui, dossier);
        }
    }
    if mesures.nombre_total() > 0 {
        reponse.a_ouvrir = panneau_hauteur::liste(ui, mesures, renommage).map(ChoixPhoto::seule);
    } else {
        *renommage = None;
        if en_cours.is_none() {
            fiche_vide(
                ui,
                Icone::Mesures,
                "Aucune mesure pour l'instant",
                "Hauteur et largeur se lancent depuis la photo ; longueur et surface, depuis la carte.",
            );
        }
    }
    reponse
}

/// Mode simulation : son panneau quand il est actif, sinon l'interrupteur pour l'activer.
fn onglet_simulation(ui: &mut Ui, hauteur: &mut SessionHauteur) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    if hauteur.simulation.active() {
        fiche_selon(ui, true, |ui| {
            panneau::afficher(ui, &mut hauteur.simulation, None);
        });
    } else {
        let possible = hauteur.simulation.photo_possible();
        let mut active = false;
        fiche(ui, |ui| {
            if ui
                .add_enabled(
                    possible,
                    interrupteur(ui.available_width(), &mut active, "Mode simulation"),
                )
                .on_disabled_hover_text("La simulation demande une photo à 360° qui a son cap")
                .changed()
                && active
            {
                hauteur.choisir_l_outil(Some(OutilPhoto::Simulation));
            }
            texte_grise(
                ui,
                "Simuler des marquages, panneaux et aménagements sur la photo.",
            );
        });
    }
    ReponseBoite::default()
}

#[cfg(test)]
pub mod essais {
    use eframe::egui::epaint::ClippedShape;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, Rect, Shape};

    /// Centre du texte `cible` parmi les formes dessinées.
    pub fn centre_du_texte(shapes: &[ClippedShape], cible: &str) -> Pos2 {
        fn chercher(shape: &Shape, cible: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(texte) if texte.galley.text() == cible => {
                    Some(Rect::from_min_size(texte.pos, texte.galley.size()).center())
                }
                Shape::Vec(liste) => liste.iter().find_map(|s| chercher(s, cible)),
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|clipped| chercher(&clipped.shape, cible))
            .unwrap_or_else(|| panic!("texte « {cible} » introuvable"))
    }

    /// Appui ou relâchement du bouton principal.
    pub fn clic(pos: Pos2, presse: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: presse,
            modifiers: Modifiers::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_mesure_qui_demarre_ouvre_les_mesures_et_deplie() {
        let mut boite = Boite::new(Onglet::Photo, true);
        boite.suivre_l_outil(Some(OutilPhoto::Hauteur));
        assert_eq!(boite.onglet, Onglet::Mesures);
        assert!(!boite.repliee);
    }

    #[test]
    fn pendant_et_apres_la_mesure_l_onglet_choisi_reste() {
        let mut boite = Boite::new(Onglet::Photo, false);
        boite.suivre_l_outil(Some(OutilPhoto::Hauteur));
        boite.onglet = Onglet::Sig;
        for outil in [Some(OutilPhoto::Largeur), None, None] {
            boite.suivre_l_outil(outil);
            assert_eq!(boite.onglet, Onglet::Sig);
        }
    }

    #[test]
    fn le_releve_ouvre_la_couche_et_la_mesure_ses_mesures() {
        let mut boite = Boite::new(Onglet::Photo, true);
        boite.suivre_l_outil(Some(OutilPhoto::Releve));
        assert_eq!(boite.onglet, Onglet::Sig);
        assert!(!boite.repliee);
        boite.suivre_l_outil(Some(OutilPhoto::Hauteur));
        assert_eq!(boite.onglet, Onglet::Mesures);
    }

    #[test]
    fn la_simulation_ouvre_son_onglet_et_deplie() {
        let mut boite = Boite::new(Onglet::Photo, true);
        boite.suivre_l_outil(Some(OutilPhoto::Simulation));
        assert_eq!(boite.onglet, Onglet::Simulation);
        assert!(!boite.repliee);
        assert_eq!(Onglet::Simulation.en_chaine(), "simulation");
        assert_eq!(Onglet::depuis_chaine("simulation"), Onglet::Simulation);
    }

    #[test]
    fn l_onglet_fait_l_aller_retour_par_sa_chaine() {
        for onglet in Onglet::HAUT.into_iter().chain(Onglet::BAS) {
            assert_eq!(Onglet::depuis_chaine(onglet.en_chaine()), onglet);
        }
        assert_eq!(Onglet::depuis_chaine("inconnu"), Onglet::Photo);
        // Onglets supprimés ou renommés, encore dans les réglages enregistrés.
        assert_eq!(Onglet::depuis_chaine("informations"), Onglet::Photo);
        assert_eq!(Onglet::depuis_chaine("services"), Onglet::Application);
        // Chaîne enregistrée par l'application pour cet onglet
        assert_eq!(Onglet::Dessus.en_chaine(), "dessus");
        assert_eq!(Onglet::depuis_chaine("dessus"), Onglet::Dessus);
        assert_eq!(Onglet::Filtres.en_chaine(), "filtres");
        assert_eq!(Onglet::depuis_chaine("filtres"), Onglet::Filtres);
    }

    #[test]
    fn l_onglet_de_la_vue_du_dessus_s_ouvre_boite_depliee() {
        let mut boite = Boite::new(Onglet::Photo, true);
        boite.ouvrir(Onglet::Dessus);
        assert_eq!(boite.onglet, Onglet::Dessus);
        assert!(!boite.repliee);
    }

    #[test]
    fn un_clic_sur_un_onglet_deplie_la_boite() {
        let mut boite = Boite::new(Onglet::Photo, false);
        boite.suivre_le_clic(Some(Clic::Replier));
        assert!(boite.repliee);
        boite.suivre_le_clic(None);
        assert!(boite.repliee);
        boite.suivre_le_clic(Some(Clic::Onglet(Onglet::Filtres)));
        assert!(!boite.repliee);
        assert_eq!(boite.onglet, Onglet::Filtres);
    }

    #[test]
    fn terminer_les_renommages_valide_les_saisies_en_cours() {
        use crate::favoris::Favori;
        use crate::mesures::ligne_de_mesure::GenreMesure;
        use crate::photo::essais::fiche_a_360;
        use coeur::hauteur::Direction;

        let mut boite = Boite::new(Onglet::Mesures, false);
        let mut mesures = Mesures::default();
        mesures.poser_visee(
            &fiche_a_360(Some(0.0)),
            Direction {
                cap: 0.0,
                elevation: -5.0,
            },
        );
        boite.renommage_mesure = Some(RenommageMesure {
            genre: GenreMesure::Hauteur,
            indice: 0,
            saisie: "Portique nord".to_owned(),
            focus_demande: false,
        });
        let mut favoris = Favoris::default();
        let id = "00000000-0000-0000-0000-000000000001";
        favoris.ajouter(Favori::de_la_photo(id.to_owned(), None, None, None));
        boite.renommage = Some(Renommage::nouveau(id, "Virage"));
        boite.terminer_les_renommages(&mut mesures, &mut favoris);
        assert!(boite.renommage.is_none());
        assert_eq!(favoris.liste()[0].titre.as_deref(), Some("Virage"));
        assert!(boite.renommage_mesure.is_none());
        assert_eq!(mesures.liste()[0].saisie.nom, "Portique nord");
    }
}
