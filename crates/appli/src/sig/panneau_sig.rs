// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contenu de l'onglet « SIG » : import/export (GeoJSON, Shapefile, CSV), filtre par attribut, parcours et
//! modification des objets, couleur par colonne (légende interactive) et étiquettes carte/photo.

use std::path::Path;

use coeur::sig::Valeur;
use coeur::sig::style::{CHOIX_PALETTE, FiltreAttribut, OperateurFiltre, ReglageEtiquette};
use eframe::egui::{
    Align, Button, Checkbox, Color32, ComboBox, CursorIcon, Key, Label, Layout, Popup, Response,
    RichText, Role, ScrollArea, Sense, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, vec2,
};
use interface::theme;

use crate::boite::fiche::{
    ESPACE_FICHES, Ligne, bouton_bleu, bouton_de_champ, bouton_icone, bouton_icone_ou_raison,
    fiche, fiche_repliable, fiche_vide, fond_choisi, gras, intertitre, largeur_de_champ, lignes,
    reglage, voyant,
};
use crate::icones::Icone;
use crate::sig::{CoucheChargee, SessionSig};

/// Actions demandées à l'application depuis l'onglet « SIG ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionSig {
    Importer,
    Enregistrer,
    ExporterGeoJson,
    ExporterCsv,
    Retirer,
    AllerObjet(usize),
    FicheObjet(usize),
    FichesTous,
    Supprimer(usize),
}

/// Espace entre deux boutons réduits à leur icône.
const ECART_BOUTONS: f32 = 2.0;
/// Largeur à partir de laquelle les actions de la couche tiennent à droite de son nom.
const LARGEUR_ACTIONS_A_DROITE: f32 = 340.0;
/// Place du bouton « Effacer » à droite de la valeur du filtre.
const PLACE_EFFACER: f32 = 80.0;
/// Place du bouton « Ajouter un objet » à droite de la recherche.
const PLACE_AJOUTER: f32 = 150.0;
/// Place du bouton des valeurs déjà saisies, à droite d'un champ.
const PLACE_VALEURS: f32 = 34.0;
const HAUTEUR_VALEURS: f32 = 240.0;
/// Nombre de valeurs proposées au plus : une liste plus longue ne se parcourt pas.
const VALEURS_MAX: usize = 50;
const FICHE_EN_COURS: &str = "Fiche PDF en cours";

const STATUTS_VERIF: [&str; 4] = ["", "vérifié", "à revoir", "absent"];

fn libelle_statut(s: &str) -> &str {
    if s.is_empty() { "non vérifié" } else { s }
}

fn couleur_statut(statut: &str) -> Color32 {
    match statut {
        "vérifié" => theme::COULEUR_CONFORT,
        "à revoir" => theme::COULEUR_VIGILANCE,
        "absent" => theme::COULEUR_DANGER,
        _ => Color32::GRAY,
    }
}

/// Affiche l'onglet « SIG » et retourne l'action éventuelle demandée à l'application.
pub fn afficher(
    ui: &mut Ui,
    sig: &mut SessionSig,
    fiche_en_cours: bool,
    fiche_info: Option<(&str, Option<&Path>)>,
) -> Option<ActionSig> {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    let en_cours = sig.en_cours_fichier();

    if let Some((message, dossier)) = fiche_info {
        let couleur = theme::bleu_texte(ui);
        ui.add(Label::new(RichText::new(message).color(couleur)).wrap());
        if let Some(dossier) = dossier {
            crate::enregistrer_sous::lien_ouvrir_dossier(ui, dossier);
        }
    }
    if let Some(message) = sig.message() {
        let couleur = theme::bleu_texte(ui);
        ui.add(Label::new(RichText::new(message).color(couleur)).wrap());
    }
    let Some(couche) = sig.couche_mut() else {
        return accueil(ui, en_cours);
    };
    couche.terminer_saisie_ailleurs();

    let action_couche = fiche(ui, |ui| {
        en_tete_de_la_couche(ui, couche, en_cours, fiche_en_cours)
    });
    let visibles = couche.indices_visibles();
    let action_objet = fiche(ui, |ui| objet_choisi(ui, couche, &visibles, fiche_en_cours));
    recherche_et_ajout(ui, couche);
    let action_liste = fiche(ui, |ui| liste_des_objets(ui, couche, &visibles));
    if reglages_de_la_couche(ui, couche) {
        couche.recalculer();
    }
    note(
        ui,
        "Recaler un objet : hors mesure, cliquez-le dans la photo, puis sa vraie place : il y reste. \
         Flèches pour ajuster, Entrée pour valider, Échap pour annuler, \
         Suppr pour supprimer l'objet.",
    );
    action_liste.or(action_objet).or(action_couche)
}

fn note(ui: &mut Ui, texte: &str) {
    ui.add(Label::new(RichText::new(texte).small().weak()).wrap());
}

/// Onglet sans couche : import et formats acceptés.
fn accueil(ui: &mut Ui, en_cours: bool) -> Option<ActionSig> {
    fiche_vide(
        ui,
        Icone::Sig,
        "Vos objets sur les photos",
        "Bornes, panneaux, réseaux… dessinés sur la carte et posés au sol dans la photo, à moins de 100 m.",
    );
    let importer = bouton_bleu("Importer un fichier…").min_size(vec2(ui.available_width(), 0.0));
    let clic = ui
        .vertical_centered(|ui| {
            let clic = ui.add_enabled(!en_cours, importer).clicked();
            note(ui, "ou glissez-le dans la fenêtre");
            clic
        })
        .inner;
    intertitre(ui, "Formats acceptés");
    fiche(ui, |ui| {
        lignes(
            ui,
            &[
                Ligne::new("GeoJSON", ".geojson, .json"),
                Ligne::new("Shapefile", ".zip, ou .shp avec .dbf et .prj"),
                Ligne::new(
                    "CSV",
                    ".csv, .txt : colonnes X et Y (ou lon et lat), ou wkt",
                ),
            ],
        );
    });
    note(
        ui,
        "En WGS 84 ou Lambert 93. Altitude du fichier si elle existe, sinon le sol LiDAR HD.",
    );
    clic.then_some(ActionSig::Importer)
}

/// Visibilité, nom et résumé de la couche, puis ses actions : à droite, ou dessous si la place manque.
fn en_tete_de_la_couche(
    ui: &mut Ui,
    couche: &mut CoucheChargee,
    en_cours: bool,
    fiche_en_cours: bool,
) -> Option<ActionSig> {
    let resume = resume_de_la_couche(couche);
    let sur_une_ligne = ui.available_width() >= LARGEUR_ACTIONS_A_DROITE;
    let mut action = None;
    ui.horizontal(|ui| {
        let (oeil, infobulle) = if couche.visible {
            (Icone::Oeil, "Masquer la couche (carte et photo)")
        } else {
            (Icone::OeilFerme, "Afficher la couche (carte et photo)")
        };
        if bouton_icone(ui, oeil, infobulle).clicked() {
            couche.visible = !couche.visible;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if sur_une_ligne {
                action = actions_de_la_couche(ui, couche, en_cours, fiche_en_cours);
            }
            titre_et_sous_titre(ui, &couche.nom, &resume);
        });
    });
    if !sur_une_ligne {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                action = actions_de_la_couche(ui, couche, en_cours, fiche_en_cours);
            });
        });
    }
    action
}

/// Nombre et genre des objets, système de coordonnées du fichier.
fn resume_de_la_couche(couche: &CoucheChargee) -> String {
    let total = couche.couche.objets.len();
    let visibles = couche.cache_style.visibles;
    let nombre = if visibles == total {
        format!("{total} objet{}", if total > 1 { "s" } else { "" })
    } else {
        format!("{visibles} / {total} visibles")
    };
    format!(
        "{nombre} · {} · {}",
        couche.couche.resume_geometries(),
        couche.couche.crs_origine.nom()
    )
}

/// Boutons de la couche, de droite à gauche.
fn actions_de_la_couche(
    ui: &mut Ui,
    couche: &CoucheChargee,
    en_cours: bool,
    fiche_en_cours: bool,
) -> Option<ActionSig> {
    ui.spacing_mut().item_spacing.x = ECART_BOUTONS;
    let mut action = None;
    let fichier = en_cours.then_some("Opération de fichier en cours");
    let occupe = fichier.or(fiche_en_cours.then_some(FICHE_EN_COURS));
    let sans_objet = couche
        .couche
        .objets
        .is_empty()
        .then_some("La couche n'a pas d'objet");
    let rien_a_enregistrer = (!couche.modifiee).then_some("Aucune modification à enregistrer");
    for (icone, infobulle, raison, demande) in [
        (
            Icone::Supprimer,
            "Retirer la couche",
            occupe,
            ActionSig::Retirer,
        ),
        (
            Icone::Importer,
            "Remplacer par un autre fichier",
            occupe,
            ActionSig::Importer,
        ),
        (
            Icone::Pdf,
            "Générer les fiches PDF des objets de la couche",
            sans_objet.or(occupe),
            ActionSig::FichesTous,
        ),
    ] {
        if bouton_icone_ou_raison(ui, icone, infobulle, raison).clicked() {
            action = Some(demande);
        }
    }
    let exporter = bouton_icone_ou_raison(ui, Icone::Exporter, "Exporter la couche", fichier);
    Popup::menu(&exporter).show(|ui| {
        if ui.button("GeoJSON, avec les objets recalés").clicked() {
            action = Some(ActionSig::ExporterGeoJson);
        }
        if ui.button("CSV (tableur français)").clicked() {
            action = Some(ActionSig::ExporterCsv);
        }
    });
    let enregistrer = bouton_icone_ou_raison(
        ui,
        Icone::Enregistrer,
        "Enregistrer les modifications et recalages (GeoJSON)",
        fichier.or(rien_a_enregistrer),
    );
    if enregistrer.clicked() {
        action = Some(ActionSig::Enregistrer);
    }
    action
}

/// Filtre, couleurs et étiquettes, repliés ; vrai si l'un a changé.
fn reglages_de_la_couche(ui: &mut Ui, couche: &mut CoucheChargee) -> bool {
    let filtre = resume_du_filtre(&couche.filtre);
    let couleur = ou_defaut(&couche.style.colonne_couleur, "couleur unique").to_owned();
    let etiquettes = format!(
        "photo : {} · carte : {}",
        ou_defaut(&couche.style.etiquette1.colonne, "aucune"),
        ou_defaut(&couche.style.etiquette_carte, "aucune")
    );
    let change = [
        fiche_repliable(ui, "Filtre", &filtre, |ui| reglage_du_filtre(ui, couche)),
        fiche_repliable(ui, "Couleurs et légende", &couleur, |ui| {
            reglage_de_la_couleur(ui, couche)
        }),
        fiche_repliable(ui, "Étiquettes", &etiquettes, |ui| {
            reglage_des_etiquettes(ui, couche)
        }),
    ];
    change.contains(&Some(true))
}

fn ou_defaut<'a>(texte: &'a str, defaut: &'a str) -> &'a str {
    if texte.is_empty() { defaut } else { texte }
}

/// « diametre ≥ 100 », ou « aucun ».
fn resume_du_filtre(filtre: &FiltreAttribut) -> String {
    if filtre.colonne.is_empty() {
        return "aucun".to_owned();
    }
    let operateur = filtre.operateur.libelle();
    if filtre.operateur.sans_valeur() {
        format!("{} {operateur}", filtre.colonne)
    } else {
        format!("{} {operateur} {}", filtre.colonne, filtre.valeur)
    }
}

/// Liste déroulante des colonnes, précédée de `aucune` (colonne vide). Vrai si le choix a changé.
fn choix_de_colonne(
    ui: &mut Ui,
    id_salt: &str,
    aucune: &str,
    colonnes: &[String],
    choisie: &mut String,
) -> bool {
    let mut change = false;
    let texte = if choisie.is_empty() {
        aucune
    } else {
        choisie.as_str()
    };
    ComboBox::from_id_salt(id_salt)
        .width(ui.available_width())
        .truncate()
        .selected_text(texte)
        .show_ui(ui, |ui| {
            change |= ui
                .selectable_value(choisie, String::new(), aucune)
                .changed();
            for colonne in colonnes {
                change |= ui
                    .selectable_value(choisie, colonne.clone(), colonne)
                    .changed();
            }
        });
    change
}

/// Filtre par attribut ; vrai s'il a changé.
fn reglage_du_filtre(ui: &mut Ui, couche: &mut CoucheChargee) -> bool {
    let mut change = reglage(ui, "Colonne", |ui| {
        choix_de_colonne(
            ui,
            "sig_filtre_col",
            "Aucune",
            &couche.couche.colonnes,
            &mut couche.filtre.colonne,
        )
    })
    .inner;
    let a_colonne_filtre = !couche.filtre.colonne.is_empty();
    let besoin_valeur = a_colonne_filtre && !couche.filtre.operateur.sans_valeur();
    reglage(ui, "Condition", |ui| {
        ui.add_enabled_ui(a_colonne_filtre, |ui| {
            ComboBox::from_id_salt("sig_filtre_op")
                .width(80.0)
                .selected_text(couche.filtre.operateur.libelle())
                .show_ui(ui, |ui| {
                    for op in OperateurFiltre::TOUS {
                        if ui
                            .selectable_value(&mut couche.filtre.operateur, op, op.libelle())
                            .changed()
                        {
                            change = true;
                        }
                    }
                });
        });
        let largeur = largeur_de_champ(ui, PLACE_EFFACER);
        change |= ui
            .add_enabled(
                besoin_valeur,
                TextEdit::singleline(&mut couche.filtre.valeur)
                    .desired_width(largeur)
                    .hint_text("valeur"),
            )
            .changed();
        if ui
            .add_enabled(
                a_colonne_filtre,
                bouton_de_champ(ui, "Effacer", PLACE_EFFACER),
            )
            .clicked()
        {
            couche.filtre = Default::default();
            change = true;
        }
    });
    change
}

/// Objet choisi : son titre, son rang et ses actions, puis son statut, son commentaire et ses autres attributs.
fn objet_choisi(
    ui: &mut Ui,
    couche: &mut CoucheChargee,
    visibles: &[usize],
    fiche_en_cours: bool,
) -> Option<ActionSig> {
    let rang = couche
        .objet_selectionne
        .and_then(|choisi| visibles.iter().position(|&index| index == choisi));
    let titre = match couche.objet_selectionne {
        Some(index) => couche.titre_objet(index),
        None => "Aucun objet choisi".to_owned(),
    };
    let sous_titre = match rang {
        Some(rang) => format!("{} / {}", rang + 1, visibles.len()),
        None if visibles.is_empty() => "Aucun objet à parcourir".to_owned(),
        None => format!("— / {}", visibles.len()),
    };
    let action = ui
        .horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let action = actions_de_l_objet(ui, couche, (visibles, rang), fiche_en_cours);
                titre_et_sous_titre(ui, &titre, &sous_titre);
                action
            })
            .inner
        })
        .inner;
    statut_et_commentaire(ui, couche);
    if let Some(index) = couche.objet_selectionne
        && !couche.couche.colonnes.is_empty()
    {
        attributs_de_l_objet(ui, couche, index);
    }
    action
}

/// Titre en gras et sous-titre atténué, sur la place qui reste à gauche des boutons.
fn titre_et_sous_titre(ui: &mut Ui, titre: &str, sous_titre: &str) {
    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(Label::new(gras(titre)).truncate());
        ui.add(Label::new(RichText::new(sous_titre).small().weak()).truncate());
    });
}

/// Suppression, fiche, objet suivant et précédent, de droite à gauche. `rang` : celui de l'objet choisi dans
/// `visibles`.
fn actions_de_l_objet(
    ui: &mut Ui,
    couche: &mut CoucheChargee,
    (visibles, rang): (&[usize], Option<usize>),
    fiche_en_cours: bool,
) -> Option<ActionSig> {
    ui.spacing_mut().item_spacing.x = ECART_BOUTONS;
    let mut action = None;
    let raison = if couche.objet_selectionne.is_none() {
        Some("Choisissez d'abord un objet dans la liste, sur la carte ou sur la photo")
    } else {
        fiche_en_cours.then_some(FICHE_EN_COURS)
    };
    let supprimer = "Supprimer l'objet sélectionné (touche Suppr)";
    if bouton_icone_ou_raison(ui, Icone::Supprimer, supprimer, raison).clicked() {
        action = couche.objet_selectionne.map(ActionSig::Supprimer);
    }
    let fiche_pdf = "Générer la fiche PDF de l'objet sélectionné";
    if bouton_icone_ou_raison(ui, Icone::Pdf, fiche_pdf, raison).clicked() {
        action = couche.objet_selectionne.map(ActionSig::FicheObjet);
    }
    let (Some(&premier), Some(&dernier)) = (visibles.first(), visibles.last()) else {
        for icone in [Icone::Suivant, Icone::Precedent] {
            bouton_icone_ou_raison(ui, icone, "", Some("Aucun objet à parcourir"));
        }
        return action;
    };
    let suivant = rang.and_then(|rang| visibles.get(rang + 1));
    let precedent = rang.and_then(|rang| visibles.get(rang.checked_sub(1)?));
    for (icone, infobulle, cible) in [
        (
            Icone::Suivant,
            "Objet suivant : photo la plus proche, tournée vers lui",
            suivant.copied().unwrap_or(premier),
        ),
        (
            Icone::Precedent,
            "Objet précédent : photo la plus proche, tournée vers lui",
            precedent.copied().unwrap_or(dernier),
        ),
    ] {
        if bouton_icone(ui, icone, infobulle).clicked() {
            couche.objet_selectionne = Some(cible);
            action = Some(ActionSig::AllerObjet(cible));
        }
    }
    action
}

/// Champ de recherche, puis ajout d'un objet par un clic sur la carte.
fn recherche_et_ajout(ui: &mut Ui, couche: &mut CoucheChargee) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            TextEdit::singleline(&mut couche.recherche)
                .desired_width(largeur_de_champ(ui, PLACE_AJOUTER))
                .hint_text("Rechercher"),
        )
        .on_hover_text("Par identifiant ou par attribut");
        let texte = if couche.ajout_sur_carte {
            "Annuler l'ajout"
        } else {
            "Ajouter un objet"
        };
        if ui
            .add(bouton_de_champ(ui, texte, PLACE_AJOUTER))
            .on_hover_text("Cliquer sur la carte pour poser un nouveau point")
            .clicked()
        {
            couche.ajout_sur_carte = !couche.ajout_sur_carte;
        }
    });
    if couche.ajout_sur_carte {
        let consigne = RichText::new("Cliquez sur la carte pour poser le point.");
        ui.label(consigne.color(theme::bleu_texte(ui)).small());
    }
}

/// Statut et commentaire de l'objet choisi (colonnes `verif` et `verif_note`).
fn statut_et_commentaire(ui: &mut Ui, couche: &mut CoucheChargee) {
    let sel_idx = couche.objet_selectionne;
    ui.add_enabled_ui(sel_idx.is_some(), |ui| {
        let mut statut_courant = sel_idx
            .map(|index| statut_de_l_objet(couche, index))
            .unwrap_or_default();
        let mut statut_modifie = false;
        reglage(ui, "Statut", |ui| {
            voyant(ui, couleur_statut(&statut_courant));
            ComboBox::from_id_salt("sig_objet_statut")
                .width(ui.available_size_before_wrap().x)
                .selected_text(libelle_statut(&statut_courant))
                .show_ui(ui, |ui| {
                    for s in STATUTS_VERIF {
                        if ui
                            .selectable_value(&mut statut_courant, s.to_owned(), libelle_statut(s))
                            .changed()
                        {
                            statut_modifie = true;
                        }
                    }
                });
        });
        reglage(ui, "Commentaire", |ui| {
            champ_attribut(ui, couche, sel_idx, "verif_note", None);
        });
        if statut_modifie && let Some(idx) = sel_idx {
            couche.poser_attribut(idx, "verif", Valeur::depuis_texte_saisi(&statut_courant));
        }
    });
}

/// Champs des autres colonnes de l'objet `index`.
fn attributs_de_l_objet(ui: &mut Ui, couche: &mut CoucheChargee, index: usize) {
    ScrollArea::vertical()
        .id_salt("sig_attributs_objet")
        .max_height(140.0)
        .show(ui, |ui| {
            let colonnes = couche.couche.colonnes.clone();
            for colonne in &colonnes {
                if colonne != "verif" && colonne != "verif_note" {
                    reglage(ui, colonne, |ui| {
                        champ_attribut(ui, couche, Some(index), colonne, None);
                    })
                    .response
                    .on_hover_text(colonne);
                }
            }
        });
}

/// Objets visibles ; un clic choisit l'objet et va à sa photo.
fn liste_des_objets(
    ui: &mut Ui,
    couche: &mut CoucheChargee,
    visibles: &[usize],
) -> Option<ActionSig> {
    let mut action = None;
    if visibles.is_empty() {
        note(ui, "Aucun objet ne correspond au filtre et à la recherche.");
        return None;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let hauteur_ligne = ui.spacing().interact_size.y;
    ScrollArea::vertical()
        .id_salt("sig_liste_objets")
        .max_height(6.0 * hauteur_ligne)
        .show_rows(ui, hauteur_ligne, visibles.len(), |ui, lignes| {
            for &idx in &visibles[lignes] {
                if ligne_de_l_objet(ui, couche, idx).clicked() {
                    couche.objet_selectionne = Some(idx);
                    action = Some(ActionSig::AllerObjet(idx));
                }
            }
        });
    action
}

/// Pastille de la couleur de l'objet, titre et, à droite, statut de vérification.
fn ligne_de_l_objet(ui: &mut Ui, couche: &CoucheChargee, index: usize) -> Response {
    // Sur une seule ligne : `show_rows` attend des lignes de même hauteur.
    let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (zone, _) = ui.allocate_exact_size(taille, Sense::hover());
    let reponse = ui
        .interact(zone, ui.scope_id().with(("objet", index)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let titre = couche.titre_objet(index);
    let choisi = couche.objet_selectionne == Some(index);
    reponse.widget_info(|| WidgetInfo::selected(Role::Button, true, choisi, &titre));
    if choisi {
        ui.painter().rect_filled(zone, 5, fond_choisi());
    } else if reponse.hovered() || reponse.has_focus() {
        let fond = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(zone, 5, fond);
    }
    let [r, v, b] = couche
        .cache_style
        .objets
        .get(index)
        .map_or([128; 3], |style| style.couleur);
    let ligne = UiBuilder::new()
        .max_rect(zone.shrink2(vec2(4.0, 0.0)))
        .layout(Layout::left_to_right(Align::Center));
    let mut ligne = ui.new_child(ligne);
    let (pastille, _) = ligne.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ligne
        .painter()
        .rect_filled(pastille, 2, Color32::from_rgb(r, v, b));
    ligne.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let statut = statut_de_l_objet(couche, index);
        let statut = RichText::new(libelle_statut(&statut)).small().weak();
        ui.add(Label::new(statut).selectable(false));
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(Label::new(titre).selectable(false).truncate());
        });
    });
    reponse
}

/// Statut de vérification saisi (colonne `verif`) ; vide s'il n'y en a pas.
fn statut_de_l_objet(couche: &CoucheChargee, index: usize) -> String {
    couche
        .couche
        .objets
        .get(index)
        .and_then(|objet| objet.attributs.get("verif"))
        .map(Valeur::formater)
        .unwrap_or_default()
}

/// Colonne de couleur et légende ; vrai si l'une a changé.
fn reglage_de_la_couleur(ui: &mut Ui, couche: &mut CoucheChargee) -> bool {
    let change = reglage(ui, "Colonne", |ui| {
        choix_de_colonne(
            ui,
            "sig_col_couleur",
            "Couleur unique",
            &couche.couche.colonnes,
            &mut couche.style.colonne_couleur,
        )
    })
    .inner;
    afficher_legende(ui, couche) || change
}

/// Étiquettes dans la photo et sur la carte ; vrai si l'une a changé.
fn reglage_des_etiquettes(ui: &mut Ui, couche: &mut CoucheChargee) -> bool {
    let colonnes = &couche.couche.colonnes;
    let style = &mut couche.style;
    let mut change =
        afficher_etiquette_reglage(ui, "Photo", "sig_etq1", colonnes, &mut style.etiquette1);
    change |= afficher_etiquette_reglage(
        ui,
        "Photo, ligne 2",
        "sig_etq2",
        colonnes,
        &mut style.etiquette2,
    );
    let carte = reglage(ui, "Carte", |ui| {
        choix_de_colonne(
            ui,
            "sig_etq_carte",
            "Aucune",
            colonnes,
            &mut style.etiquette_carte,
        )
    });
    carte
        .response
        .on_hover_text("Colonne affichée près de chaque objet sur la carte (à partir du zoom 16)");
    change | carte.inner
}

/// Champ de saisie d'un attribut, avec la liste des valeurs déjà saisies dans sa colonne. La valeur n'est interprétée qu'à
/// la sortie du champ, jamais à chaque frappe. Vrai si l'utilisateur en sort par la touche Entrée.
/// `repris` : le champ revient-il dans les prochaines couches de relevé, réglable sous la liste.
pub fn champ_attribut(
    ui: &mut Ui,
    couche: &mut CoucheChargee,
    index_objet: Option<usize>,
    colonne: &str,
    repris: Option<&mut bool>,
) -> bool {
    let mut texte = index_objet.map_or_else(String::new, |i| couche.texte_attribut(i, colonne));
    // Un champ par objet et par colonne : le curseur ne passe pas d'un objet à l'autre.
    let reponse = ui.add(
        TextEdit::singleline(&mut texte)
            .id_salt(("sig_attribut", index_objet, colonne))
            .desired_width(largeur_de_champ(ui, PLACE_VALEURS)),
    );
    if reponse.changed()
        && let Some(index) = index_objet
    {
        couche.saisir_attribut(index, colonne, texte);
    }
    if reponse.lost_focus() {
        couche.terminer_saisie();
    }
    if let Some(index) = index_objet
        && let Some(valeur) = choix_d_une_valeur(ui, couche, colonne, repris)
    {
        couche.terminer_saisie();
        couche.poser_attribut(index, colonne, valeur);
    }
    reponse.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// Bouton qui déroule les valeurs déjà saisies dans la colonne ; rend celle que l'utilisateur choisit.
fn choix_d_une_valeur(
    ui: &mut Ui,
    couche: &CoucheChargee,
    colonne: &str,
    repris: Option<&mut bool>,
) -> Option<Valeur> {
    let bouton = bouton_icone(ui, Icone::Replier, "Valeurs déjà saisies");
    let menu = Popup::menu(&bouton)
        .id(bouton.id.with(("valeurs", colonne)))
        .show(|ui| {
            let valeurs = couche.couche.valeurs_saisies(colonne);
            if valeurs.is_empty() {
                ui.weak("Aucune valeur saisie dans cette colonne");
            }
            let defilement = ScrollArea::vertical().max_height(HAUTEUR_VALEURS);
            let choisir = |ui: &mut Ui| {
                valeurs
                    .into_iter()
                    .take(VALEURS_MAX)
                    .find(|valeur| ui.button(valeur.texte_saisie()).clicked())
            };
            let choix = defilement.show(ui, choisir).inner;
            if let Some(repris) = repris {
                ui.separator();
                ui.checkbox(repris, "Reprendre ce champ dans les prochaines couches");
            }
            choix
        });
    menu.and_then(|menu| menu.inner)
}

fn afficher_legende(ui: &mut Ui, couche: &mut CoucheChargee) -> bool {
    let mut modifie = false;
    let col = couche.style.colonne_couleur.clone();
    let a_perso = couche
        .style
        .couleurs_perso
        .get(&col)
        .is_some_and(|m| !m.is_empty());

    ui.horizontal(|ui| {
        ui.label(gras("Légende"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(a_perso, Button::new("Couleurs par défaut"))
                .clicked()
            {
                couche.style.couleurs_perso.remove(&col);
                modifie = true;
            }
        });
    });

    let legende = couche.cache_style.legende.clone();
    let est_degrade = couche.cache_style.est_degrade;
    for entree in legende {
        ui.horizontal(|ui| {
            let peut_masquer = !(est_degrade && (entree.cle == "min" || entree.cle == "max"));
            if peut_masquer {
                let mut visible = !entree.masquee;
                if ui
                    .add(Checkbox::without_text(&mut visible))
                    .on_hover_text("Afficher ou masquer cette catégorie")
                    .changed()
                {
                    let ensemble = couche.style.masques.entry(col.clone()).or_default();
                    if visible {
                        ensemble.remove(&entree.cle);
                    } else {
                        ensemble.insert(entree.cle.clone());
                    }
                    modifie = true;
                }
            }
            let couleur =
                Color32::from_rgb(entree.couleur[0], entree.couleur[1], entree.couleur[2]);
            ui.menu_button(RichText::new("■").color(couleur).size(16.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(180.0);
                    for c in CHOIX_PALETTE {
                        let col32 = Color32::from_rgb(c[0], c[1], c[2]);
                        let btn = Button::new("").fill(col32).min_size(vec2(20.0, 20.0));
                        if ui.add(btn).clicked() {
                            couche
                                .style
                                .couleurs_perso
                                .entry(col.clone())
                                .or_default()
                                .insert(entree.cle.clone(), c);
                            modifie = true;
                            ui.close();
                        }
                    }
                });
            })
            .response
            .on_hover_text("Changer la couleur");
            ui.label(&entree.texte);
        });
    }
    modifie
}

fn afficher_etiquette_reglage(
    ui: &mut Ui,
    titre: &str,
    id_salt: &str,
    colonnes: &[String],
    etiquette: &mut ReglageEtiquette,
) -> bool {
    let mut modifie = false;
    reglage(ui, titre, |ui| {
        modifie = choix_de_colonne(ui, id_salt, "Aucune", colonnes, &mut etiquette.colonne);
    });
    let actif = !etiquette.colonne.is_empty();
    ui.add_enabled_ui(actif, |ui| {
        reglage(ui, "", |ui| {
            if ui
                .checkbox(&mut etiquette.avec_intitule, "Avec l'intitulé")
                .changed()
            {
                modifie = true;
            }
            ui.label("Suffixe");
            if ui
                .add(
                    TextEdit::singleline(&mut etiquette.suffixe)
                        .desired_width(largeur_de_champ(ui, 0.0))
                        .hint_text("ex. cm"),
                )
                .changed()
            {
                modifie = true;
            }
        });
    });
    modifie
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Context, Event, RawInput};

    use super::*;

    #[test]
    fn un_commentaire_se_tape_avec_ses_espaces_et_ses_decimales() {
        for (frappe, attendu) in [
            ("mur haut", Valeur::Texte("mur haut".to_owned())),
            ("1,05", Valeur::Nombre(1.05)),
        ] {
            let contexte = Context::default();
            let mut sig = crate::sig::essais::session(&[(4.8, 47.0)]);
            let mut image = |evenements: Vec<Event>| {
                let entree = RawInput {
                    events: evenements,
                    ..RawInput::default()
                };
                let mut sortie = contexte.run_ui(entree, |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        let couche = sig.couche_mut().unwrap();
                        champ_attribut(ui, couche, Some(0), "verif_note", None);
                    });
                });
                sortie.textures_delta.clear();
            };
            image(Vec::new());
            // Tabulation : le champ, seul, prend la main.
            image(tabulation());
            for lettre in frappe.chars() {
                image(vec![Event::Text(lettre.to_string())]);
            }
            image(tabulation());
            image(Vec::new());
            let objet = &sig.couche().unwrap().couche.objets[0];
            assert_eq!(objet.attributs.get("verif_note"), Some(&attendu));
        }
    }

    #[test]
    fn le_message_des_fiches_ne_cache_pas_celui_de_la_couche() {
        use crate::boite::boite_infos::essais::centre_du_texte;

        let mut sig = crate::sig::essais::session(&[(4.8, 47.0)]);
        sig.signaler("Enregistrement impossible");
        let mut sortie = Context::default().run_ui(RawInput::default(), |ui| {
            CentralPanel::default().show(ui, |ui| {
                afficher(ui, &mut sig, false, Some(("3 fiches enregistrées", None)));
            });
        });
        sortie.textures_delta.clear();
        let fiches = centre_du_texte(&sortie.shapes, "3 fiches enregistrées");
        let couche = centre_du_texte(&sortie.shapes, "Enregistrement impossible");
        assert!(couche.y > fiches.y);
    }

    fn tabulation() -> Vec<Event> {
        let touche = eframe::egui::Key::Tab;
        vec![Event::Key {
            key: touche,
            physical_key: Some(touche),
            pressed: true,
            repeat: false,
            modifiers: eframe::egui::Modifiers::NONE,
        }]
    }
}
