// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Boîte d'informations sous la carte, repliable : en haut les onglets « Informations », « Mesures », « Photo » et
//! « SIG », en bas les outils « Favoris », « Vue du dessus », « Filtres » et « Services » (`barre_onglets`). Elle suit la mesure de hauteur : l'onglet
//! change tout seul quand la mesure démarre ou s'arrête.

use coeur::dessus::pose::{REGLETTE_MAX, REGLETTE_MIN, REGLETTE_PAS};
use eframe::egui::{
    Align, Button, Color32, Event, Frame, Label, Layout, Margin, RichText, ScrollArea, Sense,
    Slider, TextEdit, Ui, Vec2, vec2,
};
use interface::theme::{self, nombre, nombre_signe};
use services::panoramax::Photo;

use crate::barre_onglets::{Clic, HAUTEUR_BAS, Signaux, barre_du_bas, barre_du_haut};
use crate::export_dessus::ExportDessus;
use crate::favoris::Favoris;
use crate::fiche::{
    ESPACE_FICHES, Ligne, MARGE_CONTENU, bouton_icone, bouton_icone_ou_raison, fiche, fiche_selon,
    fiche_titree, fiche_vide, interrupteur, intertitre, lignes, reglage_au_libelle_de,
};
use crate::filtres::{Filtres, formater_date_fr};
use crate::icones::Icone;
use crate::mesure_hauteur::Mesures;
use crate::onglet_favoris::{Renommage, onglet_favoris};
use crate::onglet_filtres::onglet_filtres;
use crate::panneau_hauteur;
use crate::panneau_largeur;
use crate::panneau_sig::{self, ActionSig};
use crate::photo::PhotoOuverte;
use crate::preparation::Preparations;
use crate::reglage_dessus::{crans_de_molette, regler_par_crans};
use crate::services_reseau::{EtatService, VerificationServices};
use crate::sig::SessionSig;
use crate::vue_dessus::{TEXTURE_HAUTE_RESOLUTION, VueDuDessus};

/// Onglet de la boîte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onglet {
    Informations,
    Mesures,
    Photo,
    Favoris,
    Dessus,
    Sig,
    Filtres,
    Services,
}

impl Onglet {
    /// Onglets de la barre du haut.
    pub const HAUT: [Onglet; 4] = [
        Onglet::Informations,
        Onglet::Mesures,
        Onglet::Photo,
        Onglet::Sig,
    ];
    /// Outils de la barre du bas.
    pub const BAS: [Onglet; 4] = [
        Onglet::Favoris,
        Onglet::Dessus,
        Onglet::Filtres,
        Onglet::Services,
    ];

    /// Chaîne courte du stockage de l'application.
    pub fn en_chaine(self) -> &'static str {
        match self {
            Onglet::Informations => "informations",
            Onglet::Mesures => "mesures",
            Onglet::Photo => "photo",
            Onglet::Favoris => "favoris",
            Onglet::Dessus => "dessus",
            Onglet::Sig => "sig",
            Onglet::Filtres => "filtres",
            Onglet::Services => "services",
        }
    }

    /// Onglet de la chaîne du stockage ; « Informations » si elle est inconnue.
    pub fn depuis_chaine(chaine: &str) -> Self {
        match chaine {
            "mesures" => Onglet::Mesures,
            "photo" => Onglet::Photo,
            "favoris" => Onglet::Favoris,
            "dessus" => Onglet::Dessus,
            "sig" => Onglet::Sig,
            "filtres" => Onglet::Filtres,
            "services" => Onglet::Services,
            _ => Onglet::Informations,
        }
    }

    /// Nom affiché dans la barre d'onglets.
    pub fn nom(self) -> &'static str {
        match self {
            Onglet::Informations => "Informations",
            Onglet::Mesures => "Mesures",
            Onglet::Photo => "Photo",
            Onglet::Favoris => "Favoris",
            Onglet::Dessus => "Dessus",
            Onglet::Sig => "SIG",
            Onglet::Filtres => "Filtres",
            Onglet::Services => "Services",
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
            Onglet::Informations => Icone::Informations,
            Onglet::Mesures => Icone::Mesures,
            Onglet::Photo => Icone::Photo,
            Onglet::Favoris => Icone::Favoris,
            Onglet::Dessus => Icone::Dessus,
            Onglet::Sig => Icone::Sig,
            Onglet::Filtres => Icone::Filtres,
            Onglet::Services => Icone::Services,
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
    /// Une nouvelle vérification des services web est demandée.
    pub verifier_services: bool,
    /// Le vidage du cache disque est demandé.
    pub vider_cache: bool,
    /// La fenêtre « À propos » est demandée.
    pub ouvrir_a_propos: bool,
    /// Au moins un critère de filtrage des photos a changé.
    pub filtres_modifies: bool,
    /// L'instance Panoramax sélectionnée a changé.
    pub instance_modifiee: bool,
    /// Identifiant (UUID) saisi pour le filtre par séquence.
    pub appliquer_sequence: Option<String>,
    /// Le filtre par séquence doit être retiré.
    pub retirer_sequence: bool,
    /// Action demandée dans l'onglet « SIG ».
    pub action_sig: Option<ActionSig>,
}

/// Photo à ouvrir depuis la boîte : son identifiant et, pour un favori, le cap de vision demandé (degrés).
pub struct ChoixPhoto {
    pub id: String,
    pub cap: Option<f64>,
}

impl ChoixPhoto {
    fn seule(id: String) -> Self {
        Self { id, cap: None }
    }
}

/// État de la boîte : onglet choisi, repliée ou non.
pub struct Boite {
    pub onglet: Onglet,
    pub repliee: bool,
    /// Contenu du champ « Aller à une photo » de l'onglet « Photo ».
    id_saisi: String,
    /// Contenu du champ « Depuis le » de l'onglet « Filtres ».
    date_saisie: String,
    /// Contenu du champ « Séquence » de l'onglet « Filtres ».
    sequence_saisie: String,
    /// Favori en cours de renommage.
    renommage: Option<Renommage>,
    /// Message du dernier export ou import de favoris, tant qu'une autre opération n'a pas commencé.
    message_favoris: Option<String>,
    /// La mesure de hauteur était active à l'image précédente.
    mesure_active_avant: bool,
}

impl Boite {
    pub fn new(onglet: Onglet, repliee: bool) -> Self {
        Self {
            onglet,
            repliee,
            id_saisi: String::new(),
            date_saisie: String::new(),
            sequence_saisie: String::new(),
            renommage: None,
            message_favoris: None,
            mesure_active_avant: false,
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

    /// À appeler à chaque image : la mesure qui démarre ouvre « Informations » (boîte dépliée) ; la mesure qui s'arrête
    /// ouvre « Mesures » s'il y en a. Sans changement d'état, l'onglet choisi reste.
    pub fn suivre_la_mesure(&mut self, active: bool, liste_vide: bool) {
        if active && !self.mesure_active_avant {
            self.onglet = Onglet::Informations;
            self.repliee = false;
        } else if !active && self.mesure_active_avant && !liste_vide {
            self.onglet = Onglet::Mesures;
        }
        self.mesure_active_avant = active;
    }

    /// Ouvre l'onglet, boîte dépliée.
    pub fn ouvrir(&mut self, onglet: Onglet) {
        self.onglet = onglet;
        self.repliee = false;
    }

    /// Barre du haut, contenu de l'onglet, barre du bas (les deux barres seules si la boîte est repliée). `favoris` : la liste, que l'onglet
    /// « Favoris » modifie (renommage, suppression, réorganisation). `(ajout_en_cours, fichier_en_cours)` : l'état
    /// des opérations de favoris lancées par l'application. `(services, vidage_cache_en_cours)` : état de la
    /// vérification réseau et du vidage du cache disque.
    #[allow(clippy::too_many_arguments)]
    pub fn afficher(
        &mut self,
        ui: &mut Ui,
        mesures: &mut Mesures,
        preparations: &mut Preparations,
        photo: Option<&PhotoOuverte>,
        lieu: Option<&str>,
        (dessus, limite_texture, export): (&mut VueDuDessus, u32, &mut ExportDessus),
        favoris: &mut Favoris,
        (ajout_en_cours, fichier_en_cours): (bool, bool),
        (services, vidage_cache_en_cours): (&VerificationServices, bool),
        filtres: &mut Filtres,
        (sig, fiche_en_cours, message_fiche): (&mut SessionSig, bool, Option<&str>),
    ) -> ReponseBoite {
        let resume_filtres = filtres
            .criteres
            .est_actif()
            .then(|| filtres.criteres.resume());
        let signaux = Signaux {
            mesures: mesures.nombre_total(),
            favoris: favoris.nombre(),
            objets_sig: sig.nombre_objets(),
            alerte_services: services.a_un_echec(),
            filtres: resume_filtres.as_deref(),
        };
        let espacement = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
        let choisi = (!self.repliee).then_some(self.onglet);
        let largeur = ui.available_width();
        let mut clic = barre_du_haut(ui, choisi, &signaux, self.repliee);
        let hauteur = ui.available_height() - HAUTEUR_BAS;
        let mut reponse = ReponseBoite::default();
        if !self.repliee {
            let onglet = self.onglet;
            reponse = zone_du_contenu(ui, hauteur, espacement, onglet, |ui| match onglet {
                Onglet::Informations => informations(ui, mesures, preparations, photo, lieu),
                Onglet::Mesures => onglet_mesures(ui, mesures),
                Onglet::Photo => onglet_photo(ui, &mut self.id_saisi, photo),
                Onglet::Favoris => onglet_favoris(
                    ui,
                    favoris,
                    photo,
                    &mut self.renommage,
                    &mut self.message_favoris,
                    (ajout_en_cours, fichier_en_cours),
                ),
                Onglet::Dessus => {
                    onglet_dessus(ui, (dessus, export), preparations, photo, limite_texture);
                    ReponseBoite::default()
                }
                Onglet::Sig => ReponseBoite {
                    action_sig: panneau_sig::afficher(ui, sig, fiche_en_cours, message_fiche),
                    ..ReponseBoite::default()
                },
                Onglet::Filtres => onglet_filtres(
                    ui,
                    filtres,
                    &mut self.date_saisie,
                    &mut self.sequence_saisie,
                ),
                Onglet::Services => onglet_services(ui, services, vidage_cache_en_cours),
            });
        }
        clic = barre_du_bas(ui, largeur, choisi, &signaux).or(clic);
        self.suivre_le_clic(clic);
        if self.repliee || self.onglet != Onglet::Favoris {
            self.renommage = None;
        }
        reponse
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

/// Commandes et alertes de la mesure, lieu et producteur de la photo ouverte, et accès à « À propos ».
fn informations(
    ui: &mut Ui,
    mesures: &mut Mesures,
    preparations: &mut Preparations,
    photo: Option<&PhotoOuverte>,
    lieu: Option<&str>,
) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    let mut reponse = ReponseBoite::default();
    if let Some(photo) = photo {
        // La mesure en cours d'abord : l'autre, arrêtée, ne fait que rester affichée.
        if mesures.largeur_active() {
            fiche_de_la_largeur(ui, mesures);
            fiche_de_la_hauteur(ui, mesures, preparations, photo);
        } else {
            fiche_de_la_hauteur(ui, mesures, preparations, photo);
            fiche_de_la_largeur(ui, mesures);
        }
        fiches_de_la_photo(ui, &photo.fiche, lieu);
    } else {
        texte_grise(
            ui,
            "Aucune photo ouverte : cliquez sur une ligne orange de la carte.",
        );
    }
    let version = concat!("Visura ", env!("CARGO_PKG_VERSION"));
    reponse.ouvrir_a_propos = fiche_titree(
        ui,
        Icone::Informations,
        version,
        "Version, licence, sources de données",
        |ui| {
            ui.button("À propos")
                .on_hover_text("Version, licence, sources de données et bibliothèques externes")
                .clicked()
        },
    );
    reponse
}

/// Mesure de hauteur, si elle est en cours ou s'il y en a.
fn fiche_de_la_hauteur(
    ui: &mut Ui,
    mesures: &mut Mesures,
    preparations: &mut Preparations,
    photo: &PhotoOuverte,
) {
    if mesures.visible() {
        fiche_selon(ui, mesures.active(), |ui| {
            panneau_hauteur::commandes_et_alertes(ui, mesures, preparations, photo);
        });
    }
}

/// Mesure de largeur, si elle est en cours ou s'il y en a.
fn fiche_de_la_largeur(ui: &mut Ui, mesures: &mut Mesures) {
    if mesures.largeur_visible() {
        fiche_selon(ui, mesures.largeur_active(), |ui| {
            panneau_largeur::commandes_et_bilan(ui, mesures);
        });
    }
}

/// Lieu, puis date et producteur de la photo.
fn fiches_de_la_photo(ui: &mut Ui, fiche: &Photo, lieu: Option<&str>) {
    intertitre(ui, "Cette photo");
    let (route, commune) = route_et_commune(lieu.unwrap_or("Recherche du lieu…"));
    fiche_titree(ui, Icone::Lieu, route, commune, |_| {});
    let date = fiche.date.as_deref().map(texte_date);
    let producteur = texte_producteur(fiche);
    fiche_titree(
        ui,
        Icone::Photo,
        date.as_deref().unwrap_or("Date inconnue"),
        producteur.as_deref().unwrap_or("Producteur inconnu"),
        |_| {},
    );
}

/// Le lieu coupé avant la commune, son dernier élément : « D981 – PR 28 +1619 » et « Pouilly-en-Auxois ».
fn route_et_commune(lieu: &str) -> (&str, &str) {
    lieu.rsplit_once(" – ").unwrap_or((lieu, ""))
}

fn onglet_mesures(ui: &mut Ui, mesures: &mut Mesures) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    if mesures.nombre_total() == 0 {
        fiche_vide(
            ui,
            Icone::Mesures,
            "Aucune mesure pour l'instant",
            "Hauteur et largeur se lancent depuis la photo ; longueur et surface, depuis la carte.",
        );
        return ReponseBoite::default();
    }
    let mut reponse = ReponseBoite::default();
    if let Some(id) = panneau_hauteur::liste(ui, mesures) {
        reponse.a_ouvrir = Some(ChoixPhoto::seule(id));
    }
    reponse
}

/// Infobulle du champ « Aller à une photo ».
const ALLER_A_UNE_PHOTO: &str = "Ouvre la photo par son identifiant (l'identifiant de la photo ouverte peut être copié plus bas)";

/// Place gardée à droite du champ pour le bouton « Aller ».
const LARGEUR_ALLER: f32 = 60.0;

/// Bas de l'onglet : un identifiant de photo (ou un lien qui en contient un) à ouvrir, comme dans
/// web-measures. Utile pour déboguer, même sans photo ouverte ; retourne l'identifiant à ouvrir.
fn aller_a_une_photo(ui: &mut Ui, id_saisi: &mut String) -> Option<String> {
    let identifiant = identifiant_photo(id_saisi);
    intertitre(ui, "Aller à une photo");
    ui.horizontal(|ui| {
        let largeur = (ui.available_width() - LARGEUR_ALLER).max(LARGEUR_ALLER);
        let reponse_champ = TextEdit::singleline(id_saisi)
            .desired_width(largeur)
            .hint_text("Identifiant ou lien Panoramax")
            .show(ui)
            .response;
        // egui n'a pas de menu d'édition tout seul : coller par le menu du clic droit.
        let mut colle = None;
        reponse_champ.context_menu(|ui| {
            if ui.button("Coller").clicked() {
                colle = texte_du_presse_papiers();
                ui.close();
            }
        });
        if let Some(texte) = colle {
            *id_saisi = texte;
        }
        if reponse_champ.lost_focus()
            && ui.input(|entree| entree.key_pressed(eframe::egui::Key::Enter))
            && let Some(identifiant) = &identifiant
        {
            return Some(identifiant.clone());
        }
        let reponse = ui.add_enabled(identifiant.is_some(), Button::new("Aller"));
        let reponse = if identifiant.is_some() {
            reponse.on_hover_text(ALLER_A_UNE_PHOTO)
        } else {
            reponse.on_disabled_hover_text(
                "Collez l'identifiant de la photo (8-4-4-4-12 caractères) ou un lien qui le contient",
            )
        };
        if reponse.clicked()
            && let Some(identifiant) = &identifiant
        {
            return Some(identifiant.clone());
        }
        None
    })
    .inner
}

/// Fiche de la photo ouverte (date et producteur, position, détails), puis l'ouverture d'une autre photo.
fn onglet_photo(ui: &mut Ui, id_saisi: &mut String, photo: Option<&PhotoOuverte>) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    match photo {
        Some(photo) => details_de_la_photo(ui, &photo.fiche),
        None => fiche_vide(
            ui,
            Icone::Photo,
            "Aucune photo ouverte",
            "Cliquez sur une ligne orange de la carte.",
        ),
    }
    let mut reponse = ReponseBoite::default();
    if let Some(identifiant) = aller_a_une_photo(ui, id_saisi) {
        id_saisi.clear();
        reponse.a_ouvrir = Some(ChoixPhoto::seule(identifiant));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Photos : contributeurs").small().weak());
        ui.hyperlink_to(RichText::new("Panoramax").small(), "https://panoramax.fr");
    });
    reponse
}

/// Ce que l'on sait de la photo ; une valeur inconnue n'a pas de ligne.
fn details_de_la_photo(ui: &mut Ui, photo: &Photo) {
    let date = photo.date.as_deref().map(texte_date);
    fiche_titree(
        ui,
        Icone::Photo,
        date.as_deref().unwrap_or("Date inconnue"),
        photo.producteur.as_deref().unwrap_or("Producteur inconnu"),
        |ui| {
            if bouton_icone(ui, Icone::Copier, "Copier l'identifiant de la photo").clicked() {
                ui.ctx().copy_text(photo.id.clone());
            }
        },
    );
    let position = lignes_de_la_position(photo);
    if !position.is_empty() {
        intertitre(ui, "Position");
        fiche(ui, |ui| lignes(ui, &position));
    }
    let details: Vec<Ligne> = [
        ("Appareil", photo.appareil.clone()),
        (
            "Dimensions",
            photo.dimensions.map(|(l, h)| texte_dimensions(l, h)),
        ),
        ("Licence", photo.licence.clone()),
        ("Séquence", photo.sequence.clone()),
        ("Identifiant", Some(photo.id.clone())),
    ]
    .into_iter()
    .filter_map(|(libelle, valeur)| Some(Ligne::new(libelle, valeur?)))
    .collect();
    intertitre(ui, "Détails");
    fiche(ui, |ui| lignes(ui, &details));
}

/// Précision GPS, cap et altitude, avec un voyant vert pour une position corrigée et un cap précis.
fn lignes_de_la_position(photo: &Photo) -> Vec<Ligne<'static>> {
    let voyant = |sur: bool| {
        if sur {
            theme::COULEUR_CONFORT
        } else {
            theme::COULEUR_VIGILANCE
        }
    };
    let precision = texte_precision(photo).map(|texte| {
        Ligne::new("Précision GPS", texte).avec_voyant(voyant(photo.correction_differentielle))
    });
    let cap = photo.cap.map(|cap| {
        Ligne::new("Cap", texte_cap(cap, photo.cap_precis))
            .avec_voyant(voyant(photo.cap_precis.is_some()))
    });
    let altitude = photo.altitude_ellipsoidale.map(|altitude| {
        Ligne::new("Altitude GPS", format!("{} m", nombre(altitude, 1))).avec_voyant(Color32::GRAY)
    });
    [precision, cap, altitude].into_iter().flatten().collect()
}

/// Texte du presse-papiers ; `None` s'il est vide ou illisible.
pub fn texte_du_presse_papiers() -> Option<String> {
    arboard::Clipboard::new()
        .ok()?
        .get_text()
        .ok()
        .filter(|texte| !texte.is_empty())
}

/// Premier identifiant de photo dans le texte : un UUID (8-4-4-4-12 caractères hexadécimaux), en minuscules.
/// Accepte un identifiant collé seul ou un lien Panoramax qui le contient.
pub fn identifiant_photo(texte: &str) -> Option<String> {
    let minuscules = texte.to_lowercase();
    let octets = minuscules.as_bytes();
    (0..octets.len().saturating_sub(35))
        .find(|&debut| est_un_identifiant(&octets[debut..debut + 36]))
        .map(|debut| minuscules[debut..debut + 36].to_owned())
}

/// Les 36 octets ont-ils la forme d'un identifiant de photo ?
fn est_un_identifiant(octets: &[u8]) -> bool {
    for (position, &octet) in octets.iter().enumerate() {
        if matches!(position, 8 | 13 | 18 | 23) {
            if octet != b'-' {
                return false;
            }
        } else if !octet.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Réglages de la vue du dessus, puis ses informations : terrain, relief, hauteur et inclinaison de la caméra.
fn onglet_dessus(
    ui: &mut Ui,
    (dessus, export): (&mut VueDuDessus, &mut ExportDessus),
    preparations: &Preparations,
    photo: Option<&PhotoOuverte>,
    limite_texture: u32,
) {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    if !dessus.allumee {
        fiche_vide(
            ui,
            Icone::Dessus,
            "Vue du dessus éteinte",
            "Le bouton « Vue du dessus » de la photo l'allume.",
        );
        return;
    }
    fiche(ui, |ui| {
        options_du_dessus(ui, dessus, preparations, limite_texture);
    });
    if let Some(photo) = photo {
        reglettes(ui, dessus, &photo.fiche);
    }
    intertitre(ui, "Calcul");
    match photo.and_then(|photo| dessus.lignes(preparations, &photo.fiche)) {
        Some(calcul) => {
            let calcul = [
                Ligne::new("Terrain", calcul.terrain),
                Ligne::new("Relief", calcul.relief),
                Ligne::new("Hauteur", calcul.hauteur),
                Ligne::new("Inclinaison", calcul.inclinaison),
                Ligne::new("Part du dévers", calcul.part_du_devers),
                Ligne::new("Raccords", calcul.raccords).avec_aide(RACCORDS),
            ];
            fiche(ui, |ui| lignes(ui, &calcul));
        }
        None => texte_grise(ui, "Aucune photo à 360° munie de son cap."),
    }
    bouton_export(ui, export, dessus.sur_la_carte().is_some());
}

/// Ce que montre la vue du dessus.
fn options_du_dessus(
    ui: &mut Ui,
    dessus: &mut VueDuDessus,
    preparations: &Preparations,
    limite_texture: u32,
) {
    let largeur = ui.available_width();
    vehicule_masque(ui, dessus);
    ui.add(interrupteur(
        largeur,
        &mut dessus.image_complete,
        "Image complète",
    ))
    .on_hover_text("±15 m dans les deux sens, sans la découpe à ±8 m de l'axe de la route");
    ui.add_enabled(
        limite_texture >= TEXTURE_HAUTE_RESOLUTION,
        interrupteur(largeur, &mut dessus.haute_resolution, "Haute résolution"),
    )
    .on_hover_text("4 096 px pour 30 m au lieu de 2 048")
    .on_disabled_hover_text("La carte graphique n'accepte pas les images de 4 096 px");
    // « Sur un pont » impose le sol plat : l'interrupteur est alors allumé et grisé.
    let sur_un_pont = preparations.sur_un_pont();
    let mut sol_plat = dessus.sol_plat || sur_un_pont;
    let reponse = ui
        .add_enabled(
            !sur_un_pont,
            interrupteur(largeur, &mut sol_plat, "Sol plat"),
        )
        .on_hover_text("Suppose le sol plat, à la hauteur de la caméra, sans lire le LiDAR HD")
        .on_disabled_hover_text(
            "La photo est détectée posée sur un tablier : le sol plat s'impose tant qu'on y reste",
        );
    if reponse.changed() {
        dessus.sol_plat = sol_plat;
    }
}

/// Infobulle du bouton « Exporter en GeoTIFF… » quand il peut servir.
const EXPORT_GEOTIFF: &str = "Enregistre la vue affichée sur la carte en GeoTIFF, en Lambert 93 (EPSG:2154), pour l'ouvrir dans un SIG comme QGIS";

/// Bouton d'export de la vue affichée sur la carte, grisé sans vue ou pendant un export, et message du dernier export.
fn bouton_export(ui: &mut Ui, export: &mut ExportDessus, vue_sur_la_carte: bool) {
    let raison = export.raison_de_l_interdiction(vue_sur_la_carte);
    let reponse = ui.add_enabled(raison.is_none(), Button::new("Exporter en GeoTIFF…"));
    let reponse = match raison {
        Some(raison) => reponse.on_disabled_hover_text(raison),
        None => reponse.on_hover_text(EXPORT_GEOTIFF),
    };
    if reponse.clicked() {
        export.demander();
    }
    if let Some(message) = export.message() {
        ui.add(Label::new(message).wrap());
    }
}

/// Infobulle de la ligne « Raccords ».
const RACCORDS: &str = "Les photos voisines servent à lire l'inclinaison du véhicule et à ajuster les raccords entre photos. En cas de refus, la vue garde les positions d'origine.";

/// Infobulle de l'interrupteur « Véhicule masqué » quand il peut servir.
const VEHICULE_MASQUE: &str =
    "Le sol que cache le véhicule vient des photos précédente et suivante, à 15 m au plus";
/// Pourquoi l'interrupteur « Véhicule masqué » est grisé.
const VEHICULE_MASQUE_GRISE: &str = "Aucune photo voisine ne peut servir : pas de photo précédente ni suivante, ou toutes à plus de 15 m, sans cap ou pas à 360°";

/// Interrupteur « Véhicule masqué », grisé quand aucune voisine ne peut servir, et sa ligne d'état une fois allumé.
fn vehicule_masque(ui: &mut Ui, dessus: &mut VueDuDessus) {
    let possible = dessus.vehicule_masque_possible();
    let largeur = ui.available_width();
    ui.add_enabled(
        possible,
        interrupteur(largeur, &mut dessus.vehicule_masque, "Véhicule masqué"),
    )
    .on_hover_text(VEHICULE_MASQUE)
    .on_disabled_hover_text(VEHICULE_MASQUE_GRISE);
    if let Some(ligne) = dessus.ligne_voisines() {
        texte_grise(ui, &ligne);
    }
}

/// Infobulle des réglettes.
const REGLETTES: &str = "Correction à la main, ajoutée à l'inclinaison trouvée (verticales, route ou raccords) et retenue pour toute la séquence";

/// Réglettes de tangage et de roulis, retenues pour la séquence : la vue est refaite à chaque changement.
fn reglettes(ui: &mut Ui, dessus: &mut VueDuDessus, photo: &Photo) {
    let Some(actuel) = dessus.reglage(photo) else {
        return;
    };
    let mut nouveau = actuel;
    intertitre(ui, "Correction à la main");
    fiche(ui, |ui| {
        ligne_de_reglette(ui, "Tangage", &mut nouveau.tangage);
        ligne_de_reglette(ui, "Roulis", &mut nouveau.roulis);
    });
    if nouveau != actuel {
        dessus.regler(photo, nouveau);
        ui.ctx().request_repaint();
    }
}

/// Place de la valeur à droite d'une réglette, « +0,45° ».
const LARGEUR_DEGRES: f32 = 64.0;

/// Place de « Tangage » et de « Roulis ».
const LARGEUR_AXE: f32 = 62.0;

/// Libellé, réglette sur la place restante et remise à zéro, grisée sans correction.
fn ligne_de_reglette(ui: &mut Ui, libelle: &str, valeur: &mut f64) {
    reglage_au_libelle_de(ui, LARGEUR_AXE, libelle, |ui| {
        // Un point de plus : à l'arrondi près, la remise à zéro tient sur la ligne.
        let espaces = 2.0 * ui.spacing().item_spacing.x + 1.0;
        let place = LARGEUR_DEGRES + ui.spacing().interact_size.y + espaces;
        ui.spacing_mut().interact_size.x = LARGEUR_DEGRES;
        ui.spacing_mut().slider_width = (ui.available_width() - place).max(40.0);
        reglette(ui, valeur);
        let sans_correction = (*valeur == 0.0).then_some("Aucune correction sur cet axe");
        let infobulle = "Revenir à l'inclinaison trouvée";
        if bouton_icone_ou_raison(ui, Icone::Remettre, infobulle, sans_correction).clicked() {
            *valeur = 0.0;
        }
    })
    .response
    .on_hover_text(REGLETTES);
}

/// Une réglette de −3 à +3°, au pas de 0,05° ; la molette la change d'un pas par cran sans faire défiler la boîte.
fn reglette(ui: &mut Ui, valeur: &mut f64) {
    let curseur = Slider::new(valeur, REGLETTE_MIN..=REGLETTE_MAX)
        .step_by(REGLETTE_PAS)
        .custom_formatter(|v, _| format!("{}°", nombre_signe(v, 2)))
        .custom_parser(lire_les_degres);
    if !ui.add(curseur).on_hover_text(REGLETTES).hovered() {
        return;
    }
    let crans = ui.input_mut(|entree| {
        let crans = crans_de_molette(&entree.events);
        entree
            .events
            .retain(|evenement| !matches!(evenement, Event::MouseWheel { .. }));
        // Même sans cran : le défilement fluide qui suit un cran ne doit pas faire glisser la boîte.
        entree.smooth_scroll_delta = Vec2::ZERO;
        crans
    });
    if crans != 0 {
        *valeur = regler_par_crans(*valeur, crans);
    }
}

/// Valeur saisie dans une réglette : « −1,25 », « 1.25° » ou « +0,5 ».
fn lire_les_degres(texte: &str) -> Option<f64> {
    texte
        .replace(',', ".")
        .replace('−', "-")
        .trim()
        .trim_end_matches('°')
        .trim()
        .parse()
        .ok()
}

/// « 03/11/2023 16:52 » d'une date ISO 8601 (`2023-11-03T16:52:10+01:00`), à l'heure locale de la prise de vue que donne
/// la fiche ; « (UTC) » si l'heure est en temps universel (fiche sans heure locale). Rendue telle quelle si elle n'a
/// pas la forme attendue.
fn texte_date(iso: &str) -> String {
    let morceau = |debut: usize, fin: usize| {
        iso.get(debut..fin)
            .filter(|texte| texte.bytes().all(|octet| octet.is_ascii_digit()))
    };
    let (Some(an), Some(mois), Some(jour), Some(heure), Some(minute)) = (
        morceau(0, 4),
        morceau(5, 7),
        morceau(8, 10),
        morceau(11, 13),
        morceau(14, 16),
    ) else {
        return iso.to_owned();
    };
    let universel = iso.ends_with('Z') || iso.ends_with("+00:00");
    let suffixe = if universel { " (UTC)" } else { "" };
    format!("{jour}/{mois}/{an} {heure}:{minute}{suffixe}")
}

/// « Producteur (licence) », selon ce que la fiche donne.
fn texte_producteur(fiche: &Photo) -> Option<String> {
    match (&fiche.producteur, &fiche.licence) {
        (Some(producteur), Some(licence)) => Some(format!("{producteur} ({licence})")),
        (Some(texte), None) | (None, Some(texte)) => Some(texte.clone()),
        (None, None) => None,
    }
}

/// « ± 2,5 m (déclarée par l'appareil, corrigée (DGPS ou RTK)) » ; `None` si la fiche ne dit rien de la précision.
fn texte_precision(fiche: &Photo) -> Option<String> {
    let valeur = fiche.precision_horizontale.or(fiche.precision_declaree);
    let mut precisions = Vec::new();
    if fiche.precision_declaree.is_some() {
        precisions.push("déclarée par l'appareil");
    }
    if fiche.correction_differentielle {
        precisions.push("corrigée (DGPS ou RTK)");
    }
    let precisions = precisions.join(", ");
    match (valeur, precisions.is_empty()) {
        (Some(metres), true) => Some(format!("± {} m", nombre(metres, 1))),
        (Some(metres), false) => Some(format!("± {} m ({precisions})", nombre(metres, 1))),
        (None, false) => Some(precisions),
        (None, true) => None,
    }
}

/// « 123,45° (précis) » si le cap est connu au centième, sinon « 123° ».
fn texte_cap(cap: f64, cap_precis: Option<f64>) -> String {
    match cap_precis {
        Some(precis) => format!("{}° (précis)", nombre(precis, 2)),
        None => format!("{}°", nombre(cap, 0)),
    }
}

/// « 5376 × 2688 px ».
fn texte_dimensions(largeur: u32, hauteur: u32) -> String {
    format!("{largeur} × {hauteur} px")
}

/// État d'accès aux services web et vidage du cache disque.
fn onglet_services(
    ui: &mut Ui,
    services: &VerificationServices,
    vidage_cache_en_cours: bool,
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    reponse.verifier_services = fiche_titree(
        ui,
        Icone::Services,
        &services.resume(),
        "Vérifiés depuis ce poste, proxy et pare-feu compris",
        |ui| {
            ui.add_enabled(!services.en_cours(), Button::new("Vérifier"))
                .on_hover_text("Vérifier à nouveau tous les services")
                .on_disabled_hover_text("Vérification en cours")
                .clicked()
        },
    );
    fiche(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (nom, etat) in services.lignes() {
            ligne_de_service(ui, nom, etat);
        }
    });
    reponse.vider_cache = fiche_titree(
        ui,
        Icone::Cache,
        "Cache des données et tuiles",
        "Tuiles, routes, PR, ponts, communes et altitudes déjà demandés",
        |ui| {
            ui.add_enabled(!vidage_cache_en_cours, Button::new("Vider"))
                .on_hover_text(
                    "Le cache rend l'affichage plus rapide, et possible même si un service ne répond pas",
                )
                .on_disabled_hover_text("Vidage en cours")
                .clicked()
        },
    );
    reponse
}

/// Voyant, nom et état d'un service.
fn ligne_de_service(ui: &mut Ui, nom: &str, etat: &EtatService) {
    ui.horizontal(|ui| {
        let (rect_voyant, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
        let couleur_voyant = match etat {
            EtatService::Accessible => theme::COULEUR_CONFORT,
            EtatService::Echec(_) => theme::COULEUR_DANGER,
            EtatService::EnAttente | EtatService::NouvelEssai(_) => theme::COULEUR_VIGILANCE,
        };
        ui.painter()
            .circle_filled(rect_voyant.center(), 4.0, couleur_voyant);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let libelle = RichText::new(etat.libelle()).small();
            ui.label(if matches!(etat, EtatService::Echec(_)) {
                libelle.color(theme::COULEUR_DANGER)
            } else {
                libelle.weak()
            });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(nom).truncate());
            });
        });
    });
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
    use eframe::egui::{CentralPanel, Context, Event, Pos2, RawInput, Rect};

    use super::essais::{centre_du_texte, clic};
    use super::*;
    use crate::photo::essais::fiche_a_360;

    #[test]
    fn la_mesure_qui_demarre_ouvre_informations_et_deplie() {
        let mut boite = Boite::new(Onglet::Photo, true);
        boite.suivre_la_mesure(true, true);
        assert_eq!(boite.onglet, Onglet::Informations);
        assert!(!boite.repliee);
    }

    #[test]
    fn la_mesure_qui_s_arrete_ouvre_les_mesures_si_la_liste_n_est_pas_vide() {
        let mut boite = Boite::new(Onglet::Informations, false);
        boite.suivre_la_mesure(true, false);
        boite.suivre_la_mesure(false, false);
        assert_eq!(boite.onglet, Onglet::Mesures);
    }

    #[test]
    fn la_mesure_qui_s_arrete_sans_mesure_laisse_l_onglet() {
        let mut boite = Boite::new(Onglet::Informations, false);
        boite.suivre_la_mesure(true, true);
        boite.onglet = Onglet::Photo;
        boite.suivre_la_mesure(false, true);
        assert_eq!(boite.onglet, Onglet::Photo);
    }

    #[test]
    fn sans_changement_d_etat_l_onglet_choisi_reste() {
        let mut boite = Boite::new(Onglet::Informations, false);
        boite.suivre_la_mesure(true, false);
        boite.onglet = Onglet::Photo;
        boite.suivre_la_mesure(true, false);
        assert_eq!(boite.onglet, Onglet::Photo);
        boite.onglet = Onglet::Informations;
        boite.suivre_la_mesure(false, false);
        boite.onglet = Onglet::Photo;
        boite.suivre_la_mesure(false, false);
        assert_eq!(boite.onglet, Onglet::Photo);
    }

    #[test]
    fn l_onglet_fait_l_aller_retour_par_sa_chaine() {
        for onglet in Onglet::HAUT.into_iter().chain(Onglet::BAS) {
            assert_eq!(Onglet::depuis_chaine(onglet.en_chaine()), onglet);
        }
        assert_eq!(Onglet::depuis_chaine("inconnu"), Onglet::Informations);
        // Chaîne enregistrée par l'application pour cet onglet
        assert_eq!(Onglet::Dessus.en_chaine(), "dessus");
        assert_eq!(Onglet::depuis_chaine("dessus"), Onglet::Dessus);
        assert_eq!(Onglet::Filtres.en_chaine(), "filtres");
        assert_eq!(Onglet::depuis_chaine("filtres"), Onglet::Filtres);
        assert_eq!(Onglet::Services.en_chaine(), "services");
        assert_eq!(Onglet::depuis_chaine("services"), Onglet::Services);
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
    fn le_lieu_se_coupe_avant_la_commune() {
        assert_eq!(
            route_et_commune("D981 – PR 28 +1619 – Pouilly-en-Auxois"),
            ("D981 – PR 28 +1619", "Pouilly-en-Auxois")
        );
        assert_eq!(route_et_commune("Vandenesse"), ("Vandenesse", ""));
    }

    #[test]
    fn les_degres_saisis_se_lisent_avec_la_virgule_et_le_signe_moins() {
        assert_eq!(lire_les_degres("−1,25°"), Some(-1.25));
        assert_eq!(lire_les_degres(" +0.5 "), Some(0.5));
        assert_eq!(lire_les_degres("abc"), None);
    }

    #[test]
    fn l_identifiant_de_photo_est_extrait_du_texte_colle() {
        let id = "333ff0ba-b1e5-4038-983f-5cff95b45f6b";
        assert_eq!(identifiant_photo(id).as_deref(), Some(id));
        // Identifiant collé au milieu d'un lien Panoramax, avec majuscules
        assert_eq!(
            identifiant_photo(
                "https://api.panoramax.xyz/#focus=0FBAE307-19E2-492C-A6F0-194FE476B3FE&map=17/47/5"
            )
            .as_deref(),
            Some("0fbae307-19e2-492c-a6f0-194fe476b3fe")
        );
        // Premier identifiant retenu s'il y en a plusieurs
        assert_eq!(
            identifiant_photo(&format!("{id} puis 00000000-0000-0000-0000-000000000000"))
                .as_deref(),
            Some(id)
        );
        assert_eq!(identifiant_photo(""), None);
        assert_eq!(identifiant_photo("pas d'identifiant ici"), None);
        // Trop court, ou caractères hors hexadécimal
        assert_eq!(
            identifiant_photo("333ff0ba-b1e5-4038-983f-5cff95b45f6"),
            None
        );
        assert_eq!(
            identifiant_photo("333ff0ba-b1e5-4038-983f-5cff95b45f6g"),
            None
        );
    }

    #[test]
    fn la_date_donne_le_jour_et_l_heure_locale() {
        assert_eq!(texte_date("2023-11-03T16:52:10+01:00"), "03/11/2023 16:52");
        assert_eq!(
            texte_date("2023-11-03T15:52:10+00:00"),
            "03/11/2023 15:52 (UTC)"
        );
        assert_eq!(texte_date("2023-11"), "2023-11");
    }

    #[test]
    fn la_precision_a_une_virgule_et_dit_son_origine() {
        let mut fiche = fiche_a_360(Some(0.0));
        fiche.precision_horizontale = Some(2.5);
        fiche.precision_declaree = None;
        fiche.correction_differentielle = false;
        assert_eq!(texte_precision(&fiche).as_deref(), Some("± 2,5 m"));
        fiche.precision_declaree = Some(2.5);
        fiche.correction_differentielle = true;
        assert_eq!(
            texte_precision(&fiche).as_deref(),
            Some("± 2,5 m (déclarée par l'appareil, corrigée (DGPS ou RTK))")
        );
        fiche.precision_horizontale = None;
        fiche.precision_declaree = None;
        fiche.correction_differentielle = false;
        assert_eq!(texte_precision(&fiche), None);
    }

    #[test]
    fn le_cap_precis_a_deux_decimales() {
        assert_eq!(texte_cap(123.4, Some(123.45)), "123,45° (précis)");
        assert_eq!(texte_cap(123.4, None), "123°");
    }

    #[test]
    fn les_dimensions_et_le_producteur_se_lisent() {
        assert_eq!(texte_dimensions(5376, 2688), "5376 × 2688 px");
        let mut fiche = fiche_a_360(Some(0.0));
        fiche.producteur = Some("Département".to_owned());
        fiche.licence = Some("etalab-2.0".to_owned());
        assert_eq!(
            texte_producteur(&fiche).as_deref(),
            Some("Département (etalab-2.0)")
        );
    }

    fn image_services(
        contexte: &Context,
        services: &VerificationServices,
        vidage_cache_en_cours: bool,
        evenements: Vec<Event>,
    ) -> (ReponseBoite, Vec<eframe::egui::epaint::ClippedShape>) {
        let mut reponse = ReponseBoite::default();
        let entree = RawInput {
            events: evenements,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 500.0))),
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            CentralPanel::default().show(ui, |ui| {
                reponse = onglet_services(ui, services, vidage_cache_en_cours);
            });
        });
        sortie.textures_delta.clear();
        (reponse, sortie.shapes)
    }

    #[test]
    fn onglet_services_demande_verification_et_vidage_cache() {
        let contexte = Context::default();
        let services_en_cours = VerificationServices::new();
        let (_, shapes) = image_services(&contexte, &services_en_cours, true, Vec::new());
        let btn_verif = centre_du_texte(&shapes, "Vérifier");
        let btn_cache = centre_du_texte(&shapes, "Vider");

        // Boutons désactivés tant que la vérification ou le vidage est en cours.
        image_services(
            &contexte,
            &services_en_cours,
            true,
            vec![Event::PointerMoved(btn_verif), clic(btn_verif, true)],
        );
        let (rep_desactive, _) = image_services(
            &contexte,
            &services_en_cours,
            true,
            vec![clic(btn_verif, false)],
        );
        assert!(!rep_desactive.verifier_services);
        image_services(
            &contexte,
            &services_en_cours,
            true,
            vec![Event::PointerMoved(btn_cache), clic(btn_cache, true)],
        );
        let (rep_desactive_cache, _) = image_services(
            &contexte,
            &services_en_cours,
            true,
            vec![clic(btn_cache, false)],
        );
        assert!(!rep_desactive_cache.vider_cache);

        // Une fois la vérification terminée et le cache libre, les deux actions se déclenchent.
        let services_prets = VerificationServices::avec_etats_pour_essai();
        let (_, shapes) = image_services(&contexte, &services_prets, false, Vec::new());
        let btn_verif = centre_du_texte(&shapes, "Vérifier");
        let btn_cache = centre_du_texte(&shapes, "Vider");

        image_services(
            &contexte,
            &services_prets,
            false,
            vec![Event::PointerMoved(btn_verif), clic(btn_verif, true)],
        );
        let (rep_verif, _) = image_services(
            &contexte,
            &services_prets,
            false,
            vec![clic(btn_verif, false)],
        );
        assert!(rep_verif.verifier_services);

        image_services(
            &contexte,
            &services_prets,
            false,
            vec![Event::PointerMoved(btn_cache), clic(btn_cache, true)],
        );
        let (rep_cache, _) = image_services(
            &contexte,
            &services_prets,
            false,
            vec![clic(btn_cache, false)],
        );
        assert!(rep_cache.vider_cache);
    }

    #[test]
    fn onglet_informations_ouvre_a_propos() {
        let contexte = Context::default();
        let mut mesures = Mesures::default();
        let mut preparations = Preparations::default();
        let mut image_info =
            |evenements: Vec<Event>| -> (ReponseBoite, Vec<eframe::egui::epaint::ClippedShape>) {
                let mut reponse = ReponseBoite::default();
                let entree = RawInput {
                    events: evenements,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 300.0))),
                    ..RawInput::default()
                };
                let mut sortie = contexte.run_ui(entree, |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        reponse = informations(ui, &mut mesures, &mut preparations, None, None);
                    });
                });
                sortie.textures_delta.clear();
                (reponse, sortie.shapes)
            };

        let (_, shapes) = image_info(Vec::new());
        let btn = centre_du_texte(&shapes, "À propos");
        image_info(vec![Event::PointerMoved(btn), clic(btn, true)]);
        let (rep, _) = image_info(vec![clic(btn, false)]);
        assert!(rep.ouvrir_a_propos);
    }
}
