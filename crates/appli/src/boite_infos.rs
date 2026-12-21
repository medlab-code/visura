// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Boîte d'informations sous la carte : huit onglets (« Informations », « Mesures », « Photo », « Favoris »,
//! « Vue du dessus », « SIG », « Filtres », « Services »), repliable. Elle suit la mesure de hauteur : l'onglet
//! change tout seul quand la mesure démarre ou s'arrête.

use coeur::dessus::pose::{REGLETTE_MAX, REGLETTE_MIN, REGLETTE_PAS};
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Button, Checkbox, Color32, ComboBox, DragAndDrop, Event, Grid, Id, Label, Layout, Rect,
    RichText, ScrollArea, Sense, Slider, TextEdit, TextFormat, TextStyle, Ui, Vec2, vec2,
};
use interface::theme::{self, nombre, nombre_signe};
use services::panoramax::{Photo, SITE_IGN};

use crate::export_dessus::ExportDessus;
use crate::favoris::Favoris;
use crate::filtres::{Filtres, TypePhoto, formater_date_fr, valider_date};
use crate::mesure_hauteur::Mesures;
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
    const TOUS: [Onglet; 8] = [
        Onglet::Informations,
        Onglet::Mesures,
        Onglet::Photo,
        Onglet::Favoris,
        Onglet::Dessus,
        Onglet::Sig,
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

    /// Titre de l'onglet ; « Mesures », « Favoris » et « SIG » portent leur nombre, s'il y en a.
    fn titre(
        self,
        nombre_de_mesures: usize,
        nombre_de_favoris: usize,
        nombre_sig: usize,
    ) -> String {
        match self {
            Onglet::Informations => "Informations".to_owned(),
            Onglet::Mesures if nombre_de_mesures > 0 => format!("Mesures {nombre_de_mesures}"),
            Onglet::Mesures => "Mesures".to_owned(),
            Onglet::Photo => "Photo".to_owned(),
            Onglet::Favoris if nombre_de_favoris > 0 => format!("Favoris {nombre_de_favoris}"),
            Onglet::Favoris => "Favoris".to_owned(),
            Onglet::Dessus => "Vue du dessus".to_owned(),
            Onglet::Sig if nombre_sig > 0 => format!("SIG {nombre_sig}"),
            Onglet::Sig => "SIG".to_owned(),
            Onglet::Filtres => "Filtres".to_owned(),
            Onglet::Services => "Services".to_owned(),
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

/// Ce que porte le glisser-déposer de la liste des favoris : l'identifiant du favori glissé.
#[derive(Clone)]
struct GlisseFavori(String);

/// Favori en cours de renommage : son identifiant, le titre saisi et si le focus reste à donner au champ.
struct Renommage {
    id: String,
    saisie: String,
    focus_demande: bool,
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

    /// Barre d'onglets puis contenu de l'onglet (rien si la boîte est repliée). `favoris` : la liste, que l'onglet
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
        self.barre(
            ui,
            mesures.nombre_total(),
            favoris.nombre(),
            sig.nombre_objets(),
            services.a_un_echec(),
            resume_filtres.as_deref(),
        );
        if self.repliee || self.onglet != Onglet::Favoris {
            self.renommage = None;
        }
        if self.repliee {
            return ReponseBoite::default();
        }
        ui.separator();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.onglet {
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
            })
            .inner
    }

    /// Onglets à gauche (en retour à la ligne si la colonne est étroite), bouton replier/déplier à droite ; un clic
    /// sur un onglet déplie la boîte.
    fn barre(
        &mut self,
        ui: &mut Ui,
        nombre_de_mesures: usize,
        nombre_de_favoris: usize,
        nombre_sig: usize,
        alerte_services: bool,
        resume_filtres: Option<&str>,
    ) {
        ui.horizontal_top(|ui| {
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                let (fleche, infobulle) = if self.repliee {
                    ("⏶", "Déplier la boîte")
                } else {
                    ("⏷", "Replier la boîte")
                };
                if ui.small_button(fleche).on_hover_text(infobulle).clicked() {
                    self.repliee = !self.repliee;
                }
                ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for onglet in Onglet::TOUS {
                            let choisi = !self.repliee && self.onglet == onglet;
                            let reponse = if onglet == Onglet::Services && alerte_services {
                                let texte =
                                    texte_avec_pastille(ui, "Services ", theme::COULEUR_DANGER);
                                ui.add(Button::selectable(choisi, texte))
                                    .on_hover_text("Un service ne répond pas")
                            } else if let Some(resume) =
                                resume_filtres.filter(|_| onglet == Onglet::Filtres)
                            {
                                let texte =
                                    texte_avec_pastille(ui, "Filtres ", theme::COULEUR_ACCENT);
                                ui.add(Button::selectable(choisi, texte))
                                    .on_hover_text(resume)
                            } else {
                                let titre =
                                    onglet.titre(nombre_de_mesures, nombre_de_favoris, nombre_sig);
                                ui.add(Button::selectable(choisi, titre))
                            };
                            if reponse.clicked() {
                                self.onglet = onglet;
                                self.repliee = false;
                            }
                        }
                    });
                });
            });
        });
    }
}

/// Libellé d'onglet suivi d'une pastille colorée (`●`).
fn texte_avec_pastille(ui: &Ui, libelle: &str, couleur: Color32) -> LayoutJob {
    let fonte = TextStyle::Button.resolve(ui.style());
    let couleur_texte = ui.visuals().text_color();
    let mut job = LayoutJob::default();
    job.append(
        libelle,
        0.0,
        TextFormat::simple(fonte.clone(), couleur_texte),
    );
    job.append("●", 0.0, TextFormat::simple(fonte, couleur));
    job
}

/// Texte grisé qui renvoie à l'action utile.
fn texte_grise(ui: &mut Ui, texte: &str) {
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
    let mut reponse = ReponseBoite::default();
    if let Some(photo) = photo {
        if mesures.visible() {
            panneau_hauteur::commandes_et_alertes(ui, mesures, preparations, photo);
            ui.separator();
        }
        if mesures.largeur_visible() {
            panneau_largeur::commandes_et_bilan(ui, mesures);
            ui.separator();
        }
        Grid::new("informations_photo")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Lieu");
                ui.add(Label::new(lieu.unwrap_or("recherche…")).wrap());
                ui.end_row();
                if let Some(producteur) = texte_producteur(&photo.fiche) {
                    ui.label("Producteur");
                    ui.add(Label::new(producteur).wrap());
                    ui.end_row();
                }
            });
    } else {
        texte_grise(
            ui,
            "Aucune photo ouverte : cliquez sur une ligne orange de la carte.",
        );
    }
    ui.separator();
    if ui
        .button("À propos")
        .on_hover_text("Version, licence, sources de données et bibliothèques externes")
        .clicked()
    {
        reponse.ouvrir_a_propos = true;
    }
    reponse
}

fn onglet_mesures(ui: &mut Ui, mesures: &mut Mesures) -> ReponseBoite {
    if mesures.nombre_total() == 0 {
        texte_grise(
            ui,
            "Aucune mesure. Les boutons « Hauteur » et « ↔ » de la photo lancent une mesure de hauteur ou de largeur ; les boutons « Longueur » et « Surface » de la carte, une mesure au sol.",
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

/// Première ligne de l'onglet : un identifiant de photo (ou un lien qui en contient un) à ouvrir, comme dans
/// web-measures. Utile pour déboguer, même sans photo ouverte ; retourne l'identifiant à ouvrir.
fn aller_a_une_photo(ui: &mut Ui, id_saisi: &mut String) -> Option<String> {
    let identifiant = identifiant_photo(id_saisi);
    ui.horizontal(|ui| {
        ui.label("Aller à la photo");
        let reponse_champ = TextEdit::singleline(id_saisi)
            .desired_width(280.0)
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

/// Fiche de la photo ouverte, une ligne par valeur connue.
fn onglet_photo(ui: &mut Ui, id_saisi: &mut String, photo: Option<&PhotoOuverte>) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    if let Some(identifiant) = aller_a_une_photo(ui, id_saisi) {
        id_saisi.clear();
        reponse.a_ouvrir = Some(ChoixPhoto::seule(identifiant));
        return reponse;
    }
    ui.separator();
    let Some(photo) = photo else {
        texte_grise(
            ui,
            "Aucune photo ouverte : cliquez sur une ligne orange de la carte.",
        );
        return reponse;
    };
    let fiche = &photo.fiche;
    let lignes = [
        ("Date", fiche.date.as_deref().map(texte_date)),
        ("Appareil", fiche.appareil.clone()),
        ("Précision GPS", texte_precision(fiche)),
        ("Cap", fiche.cap.map(|cap| texte_cap(cap, fiche.cap_precis))),
        (
            "Altitude GPS",
            fiche
                .altitude_ellipsoidale
                .map(|altitude| format!("{} m", nombre(altitude, 1))),
        ),
        (
            "Dimensions",
            fiche.dimensions.map(|(l, h)| texte_dimensions(l, h)),
        ),
        ("Séquence", fiche.sequence.clone()),
        ("Licence", fiche.licence.clone()),
    ];
    Grid::new("fiche_photo").num_columns(2).show(ui, |ui| {
        for (libelle, valeur) in lignes {
            let Some(valeur) = valeur else { continue };
            ui.label(libelle);
            // Libellé sélectionnable : l'identifiant et la séquence peuvent être copiés.
            ui.add(Label::new(valeur).wrap().selectable(true));
            ui.end_row();
        }
        // Identifiant avec bouton copier.
        ui.label("Identifiant");
        ui.horizontal(|ui| {
            ui.add(Label::new(fiche.id.clone()).wrap().selectable(true));
            if ui
                .small_button("Copier")
                .on_hover_text("Copier l'identifiant de la photo")
                .clicked()
            {
                ui.ctx().copy_text(fiche.id.clone());
            }
        });
        ui.end_row();
    });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Photo : contributeurs ");
        ui.hyperlink_to("Panoramax", "https://panoramax.fr");
    });
    reponse
}

/// Infobulle du bouton « Ajouter la photo affichée ».
const AJOUTER_FAVORI: &str =
    "Ajoute la photo affichée aux favoris, nommée d'après son lieu (hameau, commune, voie, PR)";
/// Pourquoi le bouton d'ajout de favori est grisé pendant la recherche du lieu.
const AJOUT_FAVORI_EN_COURS: &str = "Recherche du lieu en cours";
/// Infobulle du bouton « Exporter… ».
const EXPORTER_FAVORIS: &str = "Enregistre les favoris dans un fichier JSON, à reprendre sur un autre poste ou dans web-measures";
/// Infobulle du bouton « Importer… ».
const IMPORTER_FAVORIS: &str = "Ajoute les favoris d'un fichier JSON (export de Visura ou de web-measures) ; les photos déjà favorites restent une fois chacune";
/// Pourquoi les boutons d'export et d'import sont grisés pendant une opération de fichier.
const FICHIER_FAVORIS_EN_COURS: &str = "Opération de fichier en cours";
/// Infobulle de la saisie du titre d'un favori.
const TITRE_FAVORI: &str =
    "Titre du favori (vide : nom automatique du lieu). Entrée enregistre, Échap annule";
/// Infobulle de la poignée de réorganisation d'un favori.
const POIGNEE_FAVORI: &str = "Glisser pour changer l'ordre";

/// Onglet Favoris : ajout de la photo affichée, export et import, puis la liste, que l'on renomme, réorganise
/// au glisser-déposer et ampute, comme dans web-measures.
fn onglet_favoris(
    ui: &mut Ui,
    favoris: &mut Favoris,
    photo: Option<&PhotoOuverte>,
    renommage: &mut Option<Renommage>,
    message: &mut Option<String>,
    (ajout_en_cours, fichier_en_cours): (bool, bool),
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    let id_photo = photo.map(|photo| photo.fiche.id.as_str());
    let deja_favorite = id_photo.is_some_and(|id| favoris.contient(id));
    // Bouton « Ajouter la photo affichée », grisée tant qu'il ne peut pas avoir d'effet.
    let (actif, raison) = match (id_photo, deja_favorite) {
        (None, _) => (false, "Aucune photo affichée"),
        (Some(_), true) => (
            false,
            "Photo déjà en favori (la croix de sa ligne, dans la liste, la retire)",
        ),
        (Some(_), false) if ajout_en_cours => (false, AJOUT_FAVORI_EN_COURS),
        (Some(_), false) => (true, ""),
    };
    let bouton = ui.add_enabled(actif, Button::new("Ajouter la photo affichée"));
    let bouton = if actif {
        bouton.on_hover_text(AJOUTER_FAVORI)
    } else {
        bouton.on_disabled_hover_text(raison)
    };
    if bouton.clicked() {
        reponse.ajouter_favori = true;
    }
    // Export et import.
    ui.horizontal(|ui| {
        let export = ui.add_enabled(
            !favoris.vide() && !fichier_en_cours,
            Button::new("Exporter…"),
        );
        let export = if favoris.vide() {
            export.on_disabled_hover_text("Aucun favori à enregistrer")
        } else if fichier_en_cours {
            export.on_disabled_hover_text(FICHIER_FAVORIS_EN_COURS)
        } else {
            export.on_hover_text(EXPORTER_FAVORIS)
        };
        if export.clicked() {
            reponse.exporter_favoris = true;
        }
        let import = ui.add_enabled(!fichier_en_cours, Button::new("Importer…"));
        let import = if fichier_en_cours {
            import.on_disabled_hover_text(FICHIER_FAVORIS_EN_COURS)
        } else {
            import.on_hover_text(IMPORTER_FAVORIS)
        };
        if import.clicked() {
            reponse.importer_favoris = true;
        }
    });
    if let Some(message) = message {
        texte_grise(ui, message);
    }
    ui.separator();
    if favoris.vide() {
        texte_grise(
            ui,
            "Aucun favori. Le bouton « Ajouter la photo affichée » retient la photo ouverte.",
        );
        return reponse;
    }
    // Liste : une ligne par favori, réorganisable au glisser-déposer (sauf pendant la saisie d'un titre).
    let mut lignes: Vec<Rect> = Vec::new();
    let mut a_ouvrir: Option<ChoixPhoto> = None;
    let mut a_retirer: Option<String> = None;
    let mut a_renommer: Option<(String, String)> = None;
    let mut a_deplacer: Option<(String, usize)> = None;
    for favori in favoris.liste() {
        let actuelle = id_photo == Some(favori.id.as_str());
        if renommage.as_ref().is_some_and(|etat| etat.id == favori.id) {
            let ligne = ui.horizontal(|ui| {
                let Some(etat) = renommage.as_mut() else {
                    return;
                };
                let champ = ui.add(
                    TextEdit::singleline(&mut etat.saisie)
                        .desired_width(ui.available_width())
                        .hint_text(&favori.nom),
                );
                if etat.focus_demande {
                    champ.request_focus();
                    etat.focus_demande = false;
                }
                let champ = champ.on_hover_text(TITRE_FAVORI);
                if champ.lost_focus() {
                    let annule = ui.input(|entree| entree.key_pressed(eframe::egui::Key::Escape));
                    if !annule {
                        a_renommer = Some((favori.id.clone(), etat.saisie.clone()));
                    }
                    *renommage = None;
                }
            });
            lignes.push(ligne.response.rect);
            continue;
        }
        let ligne = ui.horizontal(|ui| {
            ui.dnd_drag_source(
                Id::unique(("glisser_favori", &favori.id)),
                GlisseFavori(favori.id.clone()),
                |ui| {
                    ui.label(RichText::new("↕").weak());
                },
            )
            .response
            .on_hover_text(POIGNEE_FAVORI);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Retirer ce favori")
                    .clicked()
                {
                    a_retirer = Some(favori.id.clone());
                }
                if ui
                    .small_button("✎")
                    .on_hover_text("Renommer ce favori")
                    .clicked()
                {
                    *renommage = Some(Renommage {
                        id: favori.id.clone(),
                        saisie: favori.titre.clone().unwrap_or_default(),
                        focus_demande: true,
                    });
                }
                ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                    let texte = match &favori.titre {
                        Some(titre) => titre.clone(),
                        None => favori.nom.clone(),
                    };
                    let bouton = ui
                        .add(Button::selectable(actuelle, texte).wrap())
                        .on_hover_ui(|ui| {
                            if actuelle {
                                ui.label("Photo affichée");
                            } else if let Some(cap) = favori.cap {
                                ui.label(format!(
                                    "Aller à la photo {} · Cap : {}°",
                                    favori.id,
                                    nombre(cap, 1)
                                ));
                            } else {
                                ui.label(format!("Aller à la photo {}", favori.id));
                            }
                        });
                    if bouton.clicked() {
                        a_ouvrir = Some(ChoixPhoto {
                            id: favori.id.clone(),
                            cap: favori.cap,
                        });
                    }
                    if favori.titre.is_some() {
                        ui.add(Label::new(RichText::new(&favori.nom).weak().small()).wrap());
                    }
                });
            });
        });
        lignes.push(ligne.response.rect);
    }
    // Repère d'insertion pendant le glisser, et dépôt au relâchement.
    if let Some(glisse) = DragAndDrop::payload::<GlisseFavori>(ui.ctx())
        && let Some(depart) = favoris
            .liste()
            .iter()
            .position(|favori| favori.id == glisse.0)
        && let Some(position) = ui.input(|entree| entree.pointer.interact_pos())
        && ui.max_rect().x_range().contains(position.x)
    {
        let index = indice_d_insertion(&lignes, position.y);
        // Juste avant ou juste après la ligne glissée : rien ne changerait, pas de repère.
        if index != depart && index != depart + 1 {
            let demi_espace = ui.spacing().item_spacing.y / 2.0;
            let y = y_du_repere(&lignes, index, demi_espace);
            ui.painter()
                .hline(ui.max_rect().x_range(), y, ui.visuals().selection.stroke);
        }
        if ui.input(|entree| entree.pointer.primary_released()) {
            a_deplacer = Some((glisse.0.clone(), index));
        }
    }
    if let Some((id, index)) = a_deplacer {
        favoris.deplacer(&id, index);
    }
    if let Some(id) = a_retirer {
        favoris.retirer(&id);
    }
    if let Some((id, titre)) = a_renommer {
        favoris.renommer(&id, &titre);
    }
    let n = favoris.nombre();
    let pluriel = if n > 1 { "s" } else { "" };
    texte_grise(
        ui,
        &format!("{n} photo{pluriel} · gardée{pluriel} dans Visura"),
    );
    reponse.a_ouvrir = a_ouvrir;
    reponse
}

/// Index d'insertion (0 à n) sous le pointeur, comme `insertionIndex` de favoris.js : avant la première ligne
/// dont le milieu est au-dessous du pointeur.
fn indice_d_insertion(lignes: &[Rect], y: f32) -> usize {
    lignes
        .iter()
        .position(|ligne| y < ligne.center().y)
        .unwrap_or(lignes.len())
}

/// Ordonnée du repère d'insertion : au milieu de l'intervalle entre deux lignes, une demi-marge au-dessus de la
/// première ou au-dessous de la dernière, comme `showMarker` de favoris.js.
fn y_du_repere(lignes: &[Rect], index: usize, demi_espace: f32) -> f32 {
    match index {
        0 => lignes[0].top() - demi_espace,
        index if index >= lignes.len() => lignes[lignes.len() - 1].bottom() + demi_espace,
        index => (lignes[index - 1].bottom() + lignes[index].top()) / 2.0,
    }
}

/// Texte du presse-papiers ; `None` s'il est vide ou illisible.
fn texte_du_presse_papiers() -> Option<String> {
    arboard::Clipboard::new()
        .ok()?
        .get_text()
        .ok()
        .filter(|texte| !texte.is_empty())
}

/// Premier identifiant de photo dans le texte : un UUID (8-4-4-4-12 caractères hexadécimaux), en minuscules.
/// Accepte un identifiant collé seul ou un lien Panoramax qui le contient.
fn identifiant_photo(texte: &str) -> Option<String> {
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
    if !dessus.allumee {
        texte_grise(
            ui,
            "Vue du dessus éteinte : le bouton « Vue du dessus » de la photo l'allume.",
        );
        return;
    }
    let sur_un_pont = preparations.sur_un_pont();
    // « Sur un pont » impose le sol plat : la case est alors cochée et grisée.
    let mut sol_plat = dessus.sol_plat || sur_un_pont;
    let reponse = ui
        .add_enabled(!sur_un_pont, Checkbox::new(&mut sol_plat, "Sol plat"))
        .on_hover_text("Suppose le sol plat, à la hauteur de la caméra, sans lire le LiDAR HD");
    let reponse = if sur_un_pont {
        reponse.on_disabled_hover_text(
            "La photo est détectée posée sur un tablier : le sol plat s'impose tant qu'on y reste",
        )
    } else {
        reponse
    };
    if reponse.changed() {
        dessus.sol_plat = sol_plat;
    }
    ui.checkbox(&mut dessus.image_complete, "Image complète")
        .on_hover_text("±15 m dans les deux sens, sans la découpe à ±8 m de l'axe de la route");
    ui.add_enabled(
        limite_texture >= TEXTURE_HAUTE_RESOLUTION,
        Checkbox::new(&mut dessus.haute_resolution, "Haute résolution"),
    )
    .on_hover_text(if limite_texture >= TEXTURE_HAUTE_RESOLUTION {
        "4 096 px pour 30 m au lieu de 2 048"
    } else {
        "La carte graphique n'accepte pas les images de 4 096 px"
    });
    vehicule_masque(ui, dessus);
    bouton_export(ui, export, dessus.sur_la_carte().is_some());
    ui.separator();
    let lignes = photo.and_then(|photo| dessus.lignes(preparations, &photo.fiche));
    let Some(lignes) = lignes else {
        texte_grise(ui, "Aucune photo à 360° munie de son cap.");
        return;
    };
    Grid::new("informations_dessus")
        .num_columns(2)
        .show(ui, |ui| {
            for (libelle, valeur, aide) in [
                ("Terrain", lignes.terrain, None),
                ("Relief", lignes.relief, None),
                ("Hauteur", lignes.hauteur, None),
                ("Inclinaison", lignes.inclinaison, None),
                ("Part du dévers", lignes.part_du_devers, None),
                ("Raccords", lignes.raccords, Some(RACCORDS)),
            ] {
                let etiquette = ui.label(libelle);
                let valeur = ui.add(Label::new(valeur).wrap());
                if let Some(aide) = aide {
                    etiquette.on_hover_text(aide);
                    valeur.on_hover_text(aide);
                }
                ui.end_row();
            }
        });
    if let Some(photo) = photo {
        ui.separator();
        reglettes(ui, dessus, &photo.fiche);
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

/// Infobulle de la case « Véhicule masqué » quand elle peut servir.
const VEHICULE_MASQUE: &str =
    "Le sol que cache le véhicule vient des photos précédente et suivante, à 15 m au plus";
/// Pourquoi la case « Véhicule masqué » est grisée.
const VEHICULE_MASQUE_GRISE: &str = "Aucune photo voisine ne peut servir : pas de photo précédente ni suivante, ou toutes à plus de 15 m, sans cap ou pas à 360°";

/// Case « Véhicule masqué », grisée quand aucune voisine ne peut servir, et sa ligne d'état une fois cochée.
fn vehicule_masque(ui: &mut Ui, dessus: &mut VueDuDessus) {
    let possible = dessus.vehicule_masque_possible();
    ui.add_enabled(
        possible,
        Checkbox::new(&mut dessus.vehicule_masque, "Véhicule masqué"),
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
fn reglettes(ui: &mut Ui, dessus: &mut VueDuDessus, fiche: &Photo) {
    let Some(reglage) = dessus.reglage(fiche) else {
        return;
    };
    let mut nouveau = reglage;
    Grid::new("reglettes_dessus").num_columns(3).show(ui, |ui| {
        for (libelle, valeur) in [
            ("Tangage", &mut nouveau.tangage),
            ("Roulis", &mut nouveau.roulis),
        ] {
            ui.label(libelle).on_hover_text(REGLETTES);
            reglette(ui, valeur);
            let remise = ui
                .add_enabled(*valeur != 0.0, Button::new("Remettre"))
                .on_hover_text("Revenir à l'inclinaison trouvée")
                .on_disabled_hover_text("Aucune correction sur cet axe");
            if remise.clicked() {
                *valeur = 0.0;
            }
            ui.end_row();
        }
    });
    if nouveau != reglage {
        dessus.regler(fiche, nouveau);
        ui.ctx().request_repaint();
    }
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

/// Onglet « Filtres » : instance Panoramax, critères sur les photos et filtre par séquence.
fn onglet_filtres(
    ui: &mut Ui,
    filtres: &mut Filtres,
    date_saisie: &mut String,
    sequence_saisie: &mut String,
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Filtres appliqués").strong());
            ui.add(Label::new(RichText::new(filtres.criteres.resume()).weak()).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(!filtres.est_par_defaut(), Button::new("Réinitialiser"))
                .on_hover_text(
                    "Rétablir les filtres par défaut (IGN, Conseil départemental de la Côte-d'Or)",
                )
                .clicked()
            {
                filtres.reinitialiser();
                date_saisie.clear();
                sequence_saisie.clear();
                reponse.instance_modifiee = true;
                reponse.filtres_modifies = true;
            }
        });
    });

    ui.add_space(4.0);
    let instance_avant = filtres.instance.clone();
    ui.horizontal(|ui| {
        ui.label("Instance Panoramax");
        ComboBox::from_id_salt("filtre_instance")
            .selected_text(filtres.nom_instance_courante())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut filtres.instance,
                    None,
                    "Toutes les instances (méta-catalogue)",
                );
                if filtres.instances_connues.is_empty() {
                    ui.selectable_value(
                        &mut filtres.instance,
                        Some(SITE_IGN.to_owned()),
                        "IGN (panoramax.ign.fr)",
                    );
                    if let Some(url) = instance_avant.as_ref().filter(|u| u.as_str() != SITE_IGN) {
                        ui.selectable_value(&mut filtres.instance, Some(url.clone()), url);
                    }
                } else {
                    for instance in &filtres.instances_connues {
                        ui.selectable_value(
                            &mut filtres.instance,
                            Some(instance.url.clone()),
                            &instance.nom,
                        );
                    }
                }
            });
    });
    if filtres.instance != instance_avant {
        reponse.instance_modifiee = true;
    }
    texte_grise(
        ui,
        "Par défaut : l'IGN, qui sert les photos du conseil départemental (plus rapide que le méta-catalogue).",
    );

    ui.separator();
    ui.label(RichText::new("Photos").strong());

    Grid::new("grille_filtres").num_columns(2).show(ui, |ui| {
        ui.label("Producteur");
        let producteur_avant = filtres.criteres.producteur.clone();
        let nom_producteur = filtres
            .criteres
            .producteur
            .as_ref()
            .map_or("Tous", |p| p.nom.as_str());
        ComboBox::from_id_salt("filtre_producteur")
            .selected_text(nom_producteur)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut filtres.criteres.producteur, None, "Tous");
                for producteur in &filtres.producteurs_connus {
                    ui.selectable_value(
                        &mut filtres.criteres.producteur,
                        Some(producteur.clone()),
                        &producteur.nom,
                    );
                }
            });
        if filtres.criteres.producteur != producteur_avant {
            reponse.filtres_modifies = true;
        }
        ui.end_row();

        ui.label("Précision GPS");
        let gps_avant = filtres.criteres.precision_gps_max;
        let nom_gps = match filtres.criteres.precision_gps_max {
            None => "Toute précision GPS",
            Some(v) if (v - 2.0).abs() < 1e-6 => "GPS ≤ 2 m (relevé)",
            Some(v) if (v - 4.0).abs() < 1e-6 => "GPS ≤ 4 m",
            Some(_) => "Personnalisée",
        };
        ComboBox::from_id_salt("filtre_gps")
            .selected_text(nom_gps)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut filtres.criteres.precision_gps_max,
                    None,
                    "Toute précision GPS",
                );
                ui.selectable_value(
                    &mut filtres.criteres.precision_gps_max,
                    Some(2.0),
                    "GPS ≤ 2 m (relevé)",
                );
                ui.selectable_value(
                    &mut filtres.criteres.precision_gps_max,
                    Some(4.0),
                    "GPS ≤ 4 m",
                );
            });
        if filtres.criteres.precision_gps_max != gps_avant {
            reponse.filtres_modifies = true;
        }
        ui.end_row();

        ui.label("Type");
        let type_avant = filtres.criteres.type_photo;
        let nom_type = filtres
            .criteres
            .type_photo
            .map_or("Tous types", TypePhoto::libelle);
        ComboBox::from_id_salt("filtre_type")
            .selected_text(nom_type)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut filtres.criteres.type_photo, None, "Tous types");
                ui.selectable_value(
                    &mut filtres.criteres.type_photo,
                    Some(TypePhoto::Panoramique),
                    TypePhoto::Panoramique.libelle(),
                );
                ui.selectable_value(
                    &mut filtres.criteres.type_photo,
                    Some(TypePhoto::Classique),
                    TypePhoto::Classique.libelle(),
                );
            });
        if filtres.criteres.type_photo != type_avant {
            reponse.filtres_modifies = true;
        }
        ui.end_row();

        ui.label("Depuis le");
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                let edit = TextEdit::singleline(date_saisie)
                    .desired_width(110.0)
                    .hint_text("JJ/MM/AAAA")
                    .show(ui)
                    .response;
                if edit.changed() {
                    if date_saisie.trim().is_empty() {
                        if filtres.criteres.depuis.is_some() {
                            filtres.criteres.depuis = None;
                            reponse.filtres_modifies = true;
                        }
                    } else if let Some(iso) = valider_date(date_saisie)
                        && filtres.criteres.depuis.as_deref() != Some(iso.as_str())
                    {
                        filtres.criteres.depuis = Some(iso);
                        reponse.filtres_modifies = true;
                    }
                }
                let peut_effacer = !date_saisie.is_empty() || filtres.criteres.depuis.is_some();
                if ui
                    .add_enabled(peut_effacer, Button::new("Effacer"))
                    .clicked()
                {
                    date_saisie.clear();
                    if filtres.criteres.depuis.is_some() {
                        filtres.criteres.depuis = None;
                        reponse.filtres_modifies = true;
                    }
                }
            });
            if !date_saisie.trim().is_empty() && valider_date(date_saisie).is_none() {
                ui.label(
                    RichText::new("Format : JJ/MM/AAAA")
                        .small()
                        .color(theme::COULEUR_DANGER),
                );
            }
        });
        ui.end_row();
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Séquence");
        let identifiant = identifiant_photo(sequence_saisie);
        let champ = TextEdit::singleline(sequence_saisie)
            .desired_width(210.0)
            .hint_text("UUID de la séquence ou de la photo")
            .show(ui)
            .response;
        let mut colle = None;
        champ.context_menu(|ui| {
            if ui.button("Coller").clicked() {
                colle = texte_du_presse_papiers();
                ui.close();
            }
        });
        if let Some(texte) = colle {
            *sequence_saisie = texte;
        }
        let entree = champ.lost_focus()
            && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));
        let peut_appliquer = identifiant.is_some() && !filtres.resolution_en_cours();
        if (entree && peut_appliquer)
            || ui
                .add_enabled(peut_appliquer, Button::new("Afficher"))
                .on_hover_text("Afficher cette séquence seule sur la carte")
                .on_disabled_hover_text(
                    "Collez l'identifiant (UUID) d'une séquence ou d'une photo, ou un lien Panoramax",
                )
                .clicked()
        {
            reponse.appliquer_sequence = identifiant;
        }
        if ui
            .add_enabled(filtres.criteres.sequence.is_some(), Button::new("Retirer"))
            .on_hover_text("Retirer le filtre par séquence : tout le filaire est de nouveau affiché")
            .clicked()
        {
            sequence_saisie.clear();
            reponse.retirer_sequence = true;
        }
    });
    if let Some((message, est_erreur)) = &filtres.message_sequence {
        if *est_erreur {
            ui.add(Label::new(RichText::new(message).color(theme::COULEUR_DANGER)).wrap());
        } else {
            texte_grise(ui, message);
        }
    }

    ui.separator();
    texte_grise(
        ui,
        "S'applique au filaire et aux photos ouvertes par un clic sur la carte. Par défaut : photos RTK du conseil départemental de la Côte-d'Or, ce que demandent les calculs (autres producteurs : mesures peu fiables).",
    );
    reponse
}

/// État d'accès aux services web et vidage du cache disque.
fn onglet_services(
    ui: &mut Ui,
    services: &VerificationServices,
    vidage_cache_en_cours: bool,
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Accès aux services").strong());
            ui.label(RichText::new(services.resume()).weak());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(!services.en_cours(), Button::new("Vérifier à nouveau"))
                .clicked()
            {
                reponse.verifier_services = true;
            }
        });
    });
    texte_grise(ui, "Vérifiés depuis ce poste, proxy et pare-feu compris.");
    ui.add_space(4.0);

    for (nom, etat) in services.lignes() {
        ui.horizontal(|ui| {
            let (rect_voyant, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
            let couleur_voyant = match etat {
                EtatService::Accessible => theme::COULEUR_CONFORT,
                EtatService::Echec(_) => theme::COULEUR_DANGER,
                EtatService::EnAttente | EtatService::NouvelEssai(_) => theme::COULEUR_VIGILANCE,
            };
            ui.painter()
                .circle_filled(rect_voyant.center(), 4.0, couleur_voyant);
            ui.label(nom);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let libelle = RichText::new(etat.libelle());
                let texte = if matches!(etat, EtatService::Echec(_)) {
                    libelle.color(theme::COULEUR_DANGER)
                } else {
                    libelle.weak()
                };
                ui.label(texte);
            });
        });
    }

    ui.separator();
    ui.label(RichText::new("Cache des données et tuiles").strong());
    texte_grise(
        ui,
        "Tuiles, routes, PR, ponts, communes et altitudes déjà demandés : plus rapides, \
         et disponibles même si un service ne répond pas.",
    );
    if ui
        .add_enabled(!vidage_cache_en_cours, Button::new("Vider le cache"))
        .clicked()
    {
        reponse.vider_cache = true;
    }
    reponse
}

#[cfg(test)]
mod tests {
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
        for onglet in Onglet::TOUS {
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
    fn le_titre_des_mesures_porte_leur_nombre() {
        assert_eq!(Onglet::Mesures.titre(0, 0, 0), "Mesures");
        assert_eq!(Onglet::Mesures.titre(3, 0, 0), "Mesures 3");
        assert_eq!(Onglet::Photo.titre(3, 0, 0), "Photo");
        assert_eq!(Onglet::Dessus.titre(3, 0, 0), "Vue du dessus");
        assert_eq!(Onglet::Sig.titre(0, 0, 0), "SIG");
        assert_eq!(Onglet::Sig.titre(0, 0, 5), "SIG 5");
        assert_eq!(Onglet::Filtres.titre(0, 0, 0), "Filtres");
        assert_eq!(Onglet::Favoris.titre(0, 0, 0), "Favoris");
        assert_eq!(Onglet::Favoris.titre(0, 2, 0), "Favoris 2");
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

    /// Quatre lignes empilées de 10 px de haut, espacées de 6 px (3 px de marge de chaque côté).
    fn lignes_pour_essai() -> Vec<Rect> {
        (0..4)
            .map(|index| {
                let top = index as f32 * 16.0 + 100.0;
                Rect::from_min_size(eframe::egui::pos2(0.0, top), eframe::egui::vec2(50.0, 10.0))
            })
            .collect()
    }

    #[test]
    fn l_index_d_insertion_suit_le_pointeur() {
        let lignes = lignes_pour_essai();
        // Au-dessus du milieu de la première ligne : avant elle
        assert_eq!(indice_d_insertion(&lignes, 104.0), 0);
        // Juste au-dessous de son milieu : après elle
        assert_eq!(indice_d_insertion(&lignes, 106.0), 1);
        // Dans l'intervalle entre deux lignes : avant la suivante
        assert_eq!(indice_d_insertion(&lignes, 112.0), 1);
        // Au-dessous de la dernière : après elle
        assert_eq!(indice_d_insertion(&lignes, 1000.0), 4);
        // Liste vide : après tout
        assert_eq!(indice_d_insertion(&[], 0.0), 0);
    }

    #[test]
    fn le_repere_d_insertion_est_entre_les_lignes() {
        let lignes = lignes_pour_essai();
        // Au-dessus de la première : une demi-marge au-dessus d'elle
        assert!((y_du_repere(&lignes, 0, 3.0) - 97.0).abs() < 1e-5);
        // Entre les lignes 0 et 1 : au milieu de l'intervalle
        assert!((y_du_repere(&lignes, 1, 3.0) - 113.0).abs() < 1e-5);
        // Après la dernière : une demi-marge au-dessous d'elle
        assert!((y_du_repere(&lignes, 4, 3.0) - 161.0).abs() < 1e-5);
    }

    use crate::favoris::Favori;
    use eframe::egui::{
        CentralPanel, Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Shape, pos2,
        vec2,
    };

    fn deux_favoris() -> Favoris {
        let mut favoris = Favoris::default();
        favoris.ajouter(Favori::de_la_photo(
            "00000000-0000-0000-0000-000000000001".to_owned(),
            None,
            Some("2026-01-01"),
            Some(90.0),
        ));
        favoris.ajouter(Favori::de_la_photo(
            "00000000-0000-0000-0000-000000000002".to_owned(),
            None,
            Some("2026-01-02"),
            None,
        ));
        favoris
    }

    fn image_favoris(
        contexte: &Context,
        favoris: &mut Favoris,
        renommage: &mut Option<Renommage>,
        evenements: Vec<Event>,
    ) -> (ReponseBoite, Vec<eframe::egui::epaint::ClippedShape>) {
        let mut reponse = ReponseBoite::default();
        let mut message = None;
        let entree = RawInput {
            events: evenements,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 400.0))),
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            CentralPanel::default().show(ui, |ui| {
                reponse =
                    onglet_favoris(ui, favoris, None, renommage, &mut message, (false, false));
            });
        });
        sortie.textures_delta.clear();
        (reponse, sortie.shapes)
    }

    fn centre_du_texte(shapes: &[eframe::egui::epaint::ClippedShape], cible: &str) -> Pos2 {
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

    fn clic(pos: Pos2, presse: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: presse,
            modifiers: Modifiers::NONE,
        }
    }

    fn touche(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn cliquer_un_favori_l_ouvre_sans_demarrer_de_glisser() {
        let contexte = Context::default();
        let mut favoris = deux_favoris();
        let mut renommage = None;
        let (_, shapes) = image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        let cible = centre_du_texte(&shapes, "Photo du 01/01/2026");

        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::PointerMoved(cible), clic(cible, true)],
        );
        let (reponse, _) = image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![clic(cible, false)],
        );

        let a_ouvrir = reponse.a_ouvrir.expect("le favori cliqué doit s'ouvrir");
        assert_eq!(a_ouvrir.id, "00000000-0000-0000-0000-000000000001");
        assert_eq!(a_ouvrir.cap, Some(90.0));
        assert!(DragAndDrop::payload::<GlisseFavori>(&contexte).is_none());
    }

    #[test]
    fn renommer_un_favori_avec_entree_enregistre_le_titre() {
        let contexte = Context::default();
        let mut favoris = deux_favoris();
        let mut renommage = None;
        let (_, shapes) = image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        let crayon = centre_du_texte(&shapes, "✎");

        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::PointerMoved(crayon), clic(crayon, true)],
        );
        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![clic(crayon, false)],
        );
        assert!(renommage.is_some());
        assert!(DragAndDrop::payload::<GlisseFavori>(&contexte).is_none());

        // Image suivante : le champ de saisie apparaît et prend le focus.
        image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        // Saisie du nouveau titre puis validation par Entrée.
        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::Text("Mon virage".to_owned()), touche(Key::Enter)],
        );

        assert!(renommage.is_none());
        assert_eq!(favoris.liste()[0].titre.as_deref(), Some("Mon virage"));
    }

    #[test]
    fn echap_annule_le_renommage_du_favori() {
        let contexte = Context::default();
        let mut favoris = deux_favoris();
        favoris.renommer("00000000-0000-0000-0000-000000000001", "Initial");
        let mut renommage = None;
        let (_, shapes) = image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        let crayon = centre_du_texte(&shapes, "✎");

        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::PointerMoved(crayon), clic(crayon, true)],
        );
        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![clic(crayon, false)],
        );
        image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::Text("Autre".to_owned()), touche(Key::Escape)],
        );

        assert!(renommage.is_none());
        assert_eq!(favoris.liste()[0].titre.as_deref(), Some("Initial"));
    }

    #[test]
    fn glisser_la_poignee_reorganise_les_favoris() {
        let contexte = Context::default();
        let mut favoris = deux_favoris();
        let mut renommage = None;
        let (_, shapes) = image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        let poignee = centre_du_texte(&shapes, "↕");
        let second = centre_du_texte(&shapes, "Photo du 02/01/2026");
        let sous_le_second = pos2(second.x, second.y + 20.0);

        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::PointerMoved(poignee), clic(poignee, true)],
        );
        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![Event::PointerMoved(sous_le_second)],
        );
        image_favoris(
            &contexte,
            &mut favoris,
            &mut renommage,
            vec![clic(sous_le_second, false)],
        );

        assert_eq!(
            favoris.liste()[0].id,
            "00000000-0000-0000-0000-000000000002"
        );
        assert_eq!(
            favoris.liste()[1].id,
            "00000000-0000-0000-0000-000000000001"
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
        let btn_verif = centre_du_texte(&shapes, "Vérifier à nouveau");
        let btn_cache = centre_du_texte(&shapes, "Vider le cache");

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
        let btn_verif = centre_du_texte(&shapes, "Vérifier à nouveau");
        let btn_cache = centre_du_texte(&shapes, "Vider le cache");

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
