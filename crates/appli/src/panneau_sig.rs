// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contenu de l'onglet « SIG » : import/export (GeoJSON, Shapefile, CSV), filtre par attribut, parcours et
//! modification des objets, couleur par colonne (légende interactive) et étiquettes carte/photo.

use coeur::sig::Valeur;
use coeur::sig::style::{CHOIX_PALETTE, OperateurFiltre, ReglageEtiquette};
use eframe::egui::{
    Button, Checkbox, CollapsingHeader, Color32, ComboBox, Grid, RichText, ScrollArea, TextEdit,
    Ui, vec2,
};
use interface::theme;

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

const STATUTS_VERIF: [&str; 4] = ["", "vérifié", "à revoir", "absent"];

fn libelle_statut(s: &str) -> &str {
    if s.is_empty() { "non vérifié" } else { s }
}

/// Affiche l'onglet « SIG » et retourne l'action éventuelle demandée à l'application.
pub fn afficher(
    ui: &mut Ui,
    sig: &mut SessionSig,
    fiche_en_cours: bool,
    message_fiche: Option<&str>,
) -> Option<ActionSig> {
    let mut action = None;
    let en_cours = sig.en_cours_fichier();

    if let Some(msg) = message_fiche.or_else(|| sig.message()) {
        ui.add(eframe::egui::Label::new(RichText::new(msg).color(theme::COULEUR_ACCENT)).wrap());
        ui.add_space(4.0);
    }

    if sig.couche().is_none() {
        ui.heading("Afficher vos objets sur les photos");
        ui.add_space(4.0);
        ui.label(
            "Bornes, panneaux, réseaux… dessinés sur la carte et posés au sol dans la photo, à moins de 100 m.",
        );
        ui.add_space(8.0);
        if ui
            .add_enabled(!en_cours, Button::new("Importer un fichier…"))
            .clicked()
        {
            action = Some(ActionSig::Importer);
        }
        ui.label(RichText::new("ou glissez-le dans la fenêtre").weak());
        ui.add_space(8.0);
        Grid::new("sig_formats").num_columns(2).show(ui, |ui| {
            ui.strong("GeoJSON");
            ui.label(".geojson, .json");
            ui.end_row();
            ui.strong("Shapefile");
            ui.label(".zip, ou .shp avec .dbf et .prj");
            ui.end_row();
            ui.strong("CSV");
            ui.label(".csv, .txt : colonnes X et Y (ou lon et lat), ou wkt");
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "En WGS 84 ou Lambert 93. Altitude du fichier si elle existe, sinon le sol LiDAR HD.",
            )
            .weak()
            .small(),
        );
        return action;
    }

    let couche = sig.couche_mut()?;
    couche.terminer_saisie_ailleurs();

    // --- Fiche de la couche et barre d'actions ---
    ui.horizontal(|ui| {
        ui.checkbox(&mut couche.visible, "Afficher")
            .on_hover_text("Afficher ou masquer la couche (carte et photo)");
        ui.strong(&couche.nom);
    });
    let nb_total = couche.couche.objets.len();
    let nb_visibles = couche.cache_style.visibles;
    let resume_geom = couche.couche.resume_geometries();
    let resume = if nb_visibles == nb_total {
        format!(
            "{nb_total} objet{} · {resume_geom} · {}",
            if nb_total > 1 { "s" } else { "" },
            couche.couche.crs_origine.nom()
        )
    } else {
        format!(
            "{nb_visibles} / {nb_total} visibles · {resume_geom} · {}",
            couche.couche.crs_origine.nom()
        )
    };
    ui.label(RichText::new(resume).weak().small());
    ui.add_space(4.0);

    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(couche.modifiee && !en_cours, Button::new("Enregistrer"))
            .on_hover_text("Enregistrer les modifications et recalages (GeoJSON)")
            .clicked()
        {
            action = Some(ActionSig::Enregistrer);
        }
        if ui
            .add_enabled(!en_cours, Button::new("GeoJSON"))
            .on_hover_text("Exporter en GeoJSON avec les objets recalés")
            .clicked()
        {
            action = Some(ActionSig::ExporterGeoJson);
        }
        if ui
            .add_enabled(!en_cours, Button::new("CSV"))
            .on_hover_text("Exporter en CSV (tableur français)")
            .clicked()
        {
            action = Some(ActionSig::ExporterCsv);
        }
        if ui
            .add_enabled(
                nb_total > 0 && !en_cours && !fiche_en_cours,
                Button::new("Fiches PDF"),
            )
            .on_hover_text("Générer les fiches PDF des objets de la couche")
            .clicked()
        {
            action = Some(ActionSig::FichesTous);
        }
        if ui
            .add_enabled(!en_cours && !fiche_en_cours, Button::new("Remplacer"))
            .on_hover_text("Importer un autre fichier")
            .clicked()
        {
            action = Some(ActionSig::Importer);
        }
        if ui
            .add_enabled(
                !en_cours && !fiche_en_cours,
                Button::new(RichText::new("Retirer").color(theme::COULEUR_DANGER)),
            )
            .on_hover_text("Retirer la couche")
            .clicked()
        {
            action = Some(ActionSig::Retirer);
        }
    });

    ui.separator();

    let mut style_a_recalculer = false;

    // --- Filtre par attribut ---
    ui.strong("Filtre");
    let mut filtre_change = false;
    ui.horizontal(|ui| {
        ui.label("Colonne");
        let texte_col = if couche.filtre.colonne.is_empty() {
            "Aucun"
        } else {
            &couche.filtre.colonne
        };
        ComboBox::from_id_salt("sig_filtre_col")
            .selected_text(texte_col)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_value(&mut couche.filtre.colonne, String::new(), "Aucun")
                    .changed()
                {
                    filtre_change = true;
                }
                for col in &couche.couche.colonnes {
                    if ui
                        .selectable_value(&mut couche.filtre.colonne, col.clone(), col)
                        .changed()
                    {
                        filtre_change = true;
                    }
                }
            });
    });

    let a_colonne_filtre = !couche.filtre.colonne.is_empty();
    let besoin_valeur = a_colonne_filtre
        && !matches!(
            couche.filtre.operateur,
            OperateurFiltre::Vide | OperateurFiltre::NonVide
        );
    ui.horizontal(|ui| {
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
                            filtre_change = true;
                        }
                    }
                });
        });
        ui.add_enabled_ui(besoin_valeur, |ui| {
            if ui
                .add(
                    TextEdit::singleline(&mut couche.filtre.valeur)
                        .desired_width(110.0)
                        .hint_text("valeur"),
                )
                .changed()
            {
                filtre_change = true;
            }
        });
        if ui
            .add_enabled(a_colonne_filtre, Button::new("Effacer"))
            .clicked()
        {
            couche.filtre = Default::default();
            filtre_change = true;
        }
    });
    if filtre_change {
        style_a_recalculer = true;
    }

    ui.separator();

    // --- Parcours et modification des objets ---
    CollapsingHeader::new("Parcours et modification des objets")
        .default_open(true)
        .show(ui, |ui| {
            let visibles = couche.indices_visibles();
            let pos_courante = couche
                .objet_selectionne
                .and_then(|sel| visibles.iter().position(|&idx| idx == sel));

            ui.horizontal(|ui| {
                let peut_naviguer = !visibles.is_empty();
                if ui
                    .add_enabled(peut_naviguer, Button::new("◀"))
                    .on_hover_text("Objet précédent : photo la plus proche, tournée vers lui")
                    .clicked()
                {
                    let cible = match pos_courante {
                        Some(p) if p > 0 => visibles[p - 1],
                        _ => *visibles.last().expect("non vide"),
                    };
                    couche.objet_selectionne = Some(cible);
                    action = Some(ActionSig::AllerObjet(cible));
                }

                let libelle_rang = match pos_courante {
                    Some(p) => format!("{} / {}", p + 1, visibles.len()),
                    None if visibles.is_empty() => "Aucun objet".to_owned(),
                    None => format!("— / {}", visibles.len()),
                };
                ui.label(libelle_rang);

                if ui
                    .add_enabled(peut_naviguer, Button::new("▶"))
                    .on_hover_text("Objet suivant : photo la plus proche, tournée vers lui")
                    .clicked()
                {
                    let cible = match pos_courante {
                        Some(p) if p + 1 < visibles.len() => visibles[p + 1],
                        _ => visibles[0],
                    };
                    couche.objet_selectionne = Some(cible);
                    action = Some(ActionSig::AllerObjet(cible));
                }
            });

            // Statut et commentaire (colonnes verif et verif_note) + attributs
            let sel_idx = couche.objet_selectionne;
            ui.add_enabled_ui(sel_idx.is_some(), |ui| {
                let mut statut_courant = sel_idx
                    .and_then(|i| couche.couche.objets.get(i))
                    .and_then(|o| o.attributs.get("verif"))
                    .map(Valeur::formater)
                    .unwrap_or_default();
                let mut statut_modifie = false;
                ui.horizontal(|ui| {
                    ComboBox::from_id_salt("sig_objet_statut")
                        .width(105.0)
                        .selected_text(libelle_statut(&statut_courant))
                        .show_ui(ui, |ui| {
                            for s in STATUTS_VERIF {
                                if ui
                                    .selectable_value(
                                        &mut statut_courant,
                                        s.to_owned(),
                                        libelle_statut(s),
                                    )
                                    .changed()
                                {
                                    statut_modifie = true;
                                }
                            }
                        });
                    champ_attribut(ui, couche, sel_idx, "verif_note", 140.0, "Commentaire");
                });
                if statut_modifie && let Some(idx) = sel_idx {
                    couche.poser_attribut(
                        idx,
                        "verif",
                        Valeur::depuis_texte_saisi(&statut_courant),
                    );
                }
            });

            if let Some(idx) = sel_idx
                && !couche.couche.colonnes.is_empty()
            {
                ScrollArea::vertical()
                    .id_salt("sig_attributs_objet")
                    .max_height(140.0)
                    .show(ui, |ui| {
                        Grid::new("sig_grid_attrs").num_columns(2).show(ui, |ui| {
                            let colonnes = couche.couche.colonnes.clone();
                            for col in colonnes {
                                if col == "verif" || col == "verif_note" {
                                    continue;
                                }
                                ui.label(&col);
                                champ_attribut(ui, couche, Some(idx), &col, 150.0, "");
                                ui.end_row();
                            }
                        });
                    });
            }

            // À la ligne si la colonne est étroite : « Supprimer » reste visible.
            ui.horizontal_wrapped(|ui| {
                let libelle_ajout = if couche.ajout_sur_carte {
                    "Annuler l'ajout"
                } else {
                    "+ Ajouter un objet"
                };
                if ui
                    .selectable_label(couche.ajout_sur_carte, libelle_ajout)
                    .on_hover_text("Cliquer sur la carte pour poser un nouveau point")
                    .clicked()
                {
                    couche.ajout_sur_carte = !couche.ajout_sur_carte;
                }
                if ui
                    .add_enabled(
                        sel_idx.is_some() && !fiche_en_cours,
                        Button::new("Fiche PDF"),
                    )
                    .on_hover_text("Générer la fiche PDF de l'objet sélectionné")
                    .clicked()
                    && let Some(idx) = sel_idx
                {
                    action = Some(ActionSig::FicheObjet(idx));
                }
                if ui
                    .add_enabled(
                        sel_idx.is_some() && !fiche_en_cours,
                        Button::new(RichText::new("Supprimer").color(theme::COULEUR_DANGER)),
                    )
                    .on_hover_text("Supprimer l'objet sélectionné (touche Suppr)")
                    .on_disabled_hover_text(
                        "Choisissez d'abord un objet dans la liste, sur la carte ou sur la photo",
                    )
                    .clicked()
                    && let Some(idx) = sel_idx
                {
                    action = Some(ActionSig::Supprimer(idx));
                }
            });
            if couche.ajout_sur_carte {
                ui.label(
                    RichText::new("Cliquez sur la carte pour poser le point.")
                        .color(theme::COULEUR_ACCENT)
                        .small(),
                );
            }

            ui.add_space(4.0);
            ui.add(
                TextEdit::singleline(&mut couche.recherche)
                    .desired_width(f32::INFINITY)
                    .hint_text("Rechercher (identifiant, attribut)"),
            );
            let hauteur_ligne = ui.spacing().interact_size.y;
            ScrollArea::vertical()
                .id_salt("sig_liste_objets")
                .max_height(150.0)
                .show_rows(ui, hauteur_ligne, visibles.len(), |ui, lignes| {
                    for &idx in &visibles[lignes] {
                        let titre = couche.titre_objet(idx);
                        let choisi = couche.objet_selectionne == Some(idx);
                        // Sur une seule ligne : `show_rows` attend des lignes de même hauteur.
                        if ui
                            .add(Button::selectable(choisi, titre).truncate())
                            .clicked()
                        {
                            couche.objet_selectionne = Some(idx);
                            action = Some(ActionSig::AllerObjet(idx));
                        }
                    }
                });
        });

    ui.separator();

    // --- Couleur et légende ---
    ui.horizontal(|ui| {
        ui.label("Couleur");
        let texte_coul = if couche.style.colonne_couleur.is_empty() {
            "Couleur unique"
        } else {
            &couche.style.colonne_couleur
        };
        ComboBox::from_id_salt("sig_col_couleur")
            .selected_text(texte_coul)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_value(
                        &mut couche.style.colonne_couleur,
                        String::new(),
                        "Couleur unique",
                    )
                    .changed()
                {
                    style_a_recalculer = true;
                }
                for col in &couche.couche.colonnes {
                    if ui
                        .selectable_value(&mut couche.style.colonne_couleur, col.clone(), col)
                        .changed()
                    {
                        style_a_recalculer = true;
                    }
                }
            });
    });

    if afficher_legende(ui, couche) {
        style_a_recalculer = true;
    }

    ui.separator();

    // --- Étiquettes ---
    if afficher_etiquette_reglage(
        ui,
        "Étiquette",
        "sig_etq1",
        &couche.couche.colonnes,
        &mut couche.style.etiquette1,
    ) {
        style_a_recalculer = true;
    }
    if afficher_etiquette_reglage(
        ui,
        "Étiquette 2",
        "sig_etq2",
        &couche.couche.colonnes,
        &mut couche.style.etiquette2,
    ) {
        style_a_recalculer = true;
    }

    ui.horizontal(|ui| {
        ui.label("Carte").on_hover_text(
            "Colonne affichée près de chaque objet sur la carte (à partir du zoom 16)",
        );
        let texte_carte = if couche.style.etiquette_carte.is_empty() {
            "Aucune"
        } else {
            &couche.style.etiquette_carte
        };
        ComboBox::from_id_salt("sig_etq_carte")
            .selected_text(texte_carte)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_value(&mut couche.style.etiquette_carte, String::new(), "Aucune")
                    .changed()
                {
                    style_a_recalculer = true;
                }
                for col in &couche.couche.colonnes {
                    if ui
                        .selectable_value(&mut couche.style.etiquette_carte, col.clone(), col)
                        .changed()
                    {
                        style_a_recalculer = true;
                    }
                }
            });
    });

    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Recaler un objet : hors mesure, cliquez-le dans la photo, puis sa vraie place : il y reste. \
             Flèches pour ajuster, Entrée pour valider, Échap pour annuler, \
             Suppr pour supprimer l'objet.",
        )
        .weak()
        .small(),
    );

    if style_a_recalculer {
        couche.recalculer();
    }

    action
}

/// Champ de saisie d'un attribut : la valeur n'est interprétée qu'à la sortie du champ, jamais à chaque frappe.
fn champ_attribut(
    ui: &mut Ui,
    couche: &mut CoucheChargee,
    index_objet: Option<usize>,
    colonne: &str,
    largeur: f32,
    indication: &str,
) {
    let mut texte = index_objet.map_or_else(String::new, |i| couche.texte_attribut(i, colonne));
    // Un champ par objet et par colonne : le curseur ne passe pas d'un objet à l'autre.
    let reponse = ui.add(
        TextEdit::singleline(&mut texte)
            .id_salt(("sig_attribut", index_objet, colonne))
            .desired_width(largeur)
            .hint_text(indication),
    );
    if reponse.changed()
        && let Some(index) = index_objet
    {
        couche.saisir_attribut(index, colonne, texte);
    }
    if reponse.lost_focus() {
        couche.terminer_saisie();
    }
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
        ui.strong("Légende");
        if ui
            .add_enabled(a_perso, Button::new("Couleurs par défaut"))
            .clicked()
        {
            couche.style.couleurs_perso.remove(&col);
            modifie = true;
        }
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
    reglage: &mut ReglageEtiquette,
) -> bool {
    let mut modifie = false;
    ui.horizontal(|ui| {
        ui.label(titre);
        let texte = if reglage.colonne.is_empty() {
            "Aucune"
        } else {
            &reglage.colonne
        };
        ComboBox::from_id_salt(id_salt)
            .selected_text(texte)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_value(&mut reglage.colonne, String::new(), "Aucune")
                    .changed()
                {
                    modifie = true;
                }
                for col in colonnes {
                    if ui
                        .selectable_value(&mut reglage.colonne, col.clone(), col)
                        .changed()
                    {
                        modifie = true;
                    }
                }
            });
    });
    let actif = !reglage.colonne.is_empty();
    ui.add_enabled_ui(actif, |ui| {
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut reglage.avec_intitule, "Avec l'intitulé")
                .changed()
            {
                modifie = true;
            }
            ui.label("Suffixe");
            if ui
                .add(
                    TextEdit::singleline(&mut reglage.suffixe)
                        .desired_width(60.0)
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
                        champ_attribut(ui, couche, Some(0), "verif_note", 140.0, "");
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
