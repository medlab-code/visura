// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fenêtre de configuration d'une fiche PDF SIG (champs, ordre, sélection des objets) et cadre de visée
//! interactif sur la photo et la mini-carte (« Vue actuelle » et « Cadrage type »).

use coeur::sig::projection::{
    HAUTEUR_CARTE_FICHE, HAUTEUR_PHOTO_FICHE, LARGEUR_CARTE_FICHE, LARGEUR_PHOTO_FICHE,
    boite_recadrage,
};
use eframe::egui::{
    Align, Align2, Area, Button, Color32, Context, CornerRadius, FontId, Frame, Grid, Id, Key,
    LayerId, Layout, Margin, Modal, Order, Rect, RichText, ScrollArea, Stroke, StrokeKind,
    TextEdit, Ui, pos2, vec2,
};
use interface::theme;

use crate::sig::CoucheChargee;

const LARGEUR_DIALOGUE: f32 = 460.0;
const MARGE_DIALOGUE: i8 = 20;

/// Action choisie dans la fenêtre de configuration d'une fiche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionDialogue {
    Annuler,
    CadrageAuto {
        ids: Vec<usize>,
        champs: Vec<String>,
        titre: String,
    },
    VueActuelle {
        index_objet: usize,
        champs: Vec<String>,
        titre: String,
    },
    CadrageType {
        ids: Vec<usize>,
        champs: Vec<String>,
        titre: String,
    },
}

/// Mode du dialogue : un seul objet ou plusieurs objets de la couche.
#[derive(Clone)]
pub enum ModeDialogue {
    Unique {
        index_objet: usize,
        nom_objet: String,
    },
    Plusieurs {
        objets: Vec<(usize, String, bool)>,
        plage_de: String,
        plage_a: String,
    },
}

/// État de la fenêtre de configuration des fiches PDF.
#[derive(Clone)]
pub struct DialogueFiche {
    pub mode: ModeDialogue,
    pub titre: String,
    pub champs: Vec<(String, bool)>,
}

impl DialogueFiche {
    /// Initialise la liste ordonnée des champs à partir des préférences gardées sur la couche et des colonnes courantes.
    fn champs_initiaux(couche: &CoucheChargee) -> Vec<(String, bool)> {
        let mut res = Vec::new();
        for (col, on) in &couche.champs_fiche {
            if couche.couche.colonnes.iter().any(|c| c == col) {
                res.push((col.clone(), *on));
            }
        }
        for col in &couche.couche.colonnes {
            if !res.iter().any(|(c, _)| c == col) {
                res.push((col.clone(), true));
            }
        }
        res
    }

    pub fn unique(couche: &CoucheChargee, index_objet: usize) -> Self {
        let nom_objet = couche.couche.objets.get(index_objet).map_or_else(
            || (index_objet + 1).to_string(),
            |o| o.nom_affichage(index_objet),
        );
        Self {
            titre: format!("{}, objet {nom_objet}", couche.nom),
            champs: Self::champs_initiaux(couche),
            mode: ModeDialogue::Unique {
                index_objet,
                nom_objet,
            },
        }
    }

    pub fn plusieurs(couche: &CoucheChargee) -> Self {
        let objets: Vec<(usize, String, bool)> = couche
            .couche
            .objets
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let visible = couche.cache_style.objets.get(i).is_none_or(|s| s.visible);
                (i, o.nom_affichage(i), visible)
            })
            .collect();
        let n = objets.len();
        Self {
            titre: couche.nom.clone(),
            champs: Self::champs_initiaux(couche),
            mode: ModeDialogue::Plusieurs {
                objets,
                plage_de: "1".to_owned(),
                plage_a: n.max(1).to_string(),
            },
        }
    }

    fn champs_actifs(&self) -> Vec<String> {
        self.champs
            .iter()
            .filter(|(_, on)| *on)
            .map(|(c, _)| c.clone())
            .collect()
    }

    /// Affiche la fenêtre modale et retourne l'action éventuelle.
    pub fn afficher(&mut self, ctx: &Context, avec_photo: bool) -> Option<ActionDialogue> {
        let (entete, sous_entete, plusieurs) = match &self.mode {
            ModeDialogue::Unique { nom_objet, .. } => (
                format!("Fiche PDF de l'objet {nom_objet}"),
                "Choisissez le titre, les champs à inclure et le cadrage de la photo.",
                false,
            ),
            ModeDialogue::Plusieurs { objets, .. } => {
                let n = objets.len();
                (
                    format!(
                        "Fiches PDF des {n} objet{} de la couche",
                        if n > 1 { "s" } else { "" }
                    ),
                    "Un seul document PDF regroupera une fiche par objet retenu.",
                    true,
                )
            }
        };

        let hauteur_fenetre = ctx.content_rect().height();
        let hauteur_champs = if plusieurs {
            (hauteur_fenetre * 0.17).clamp(85.0, 130.0)
        } else {
            (hauteur_fenetre * 0.28).clamp(110.0, 200.0)
        };
        let hauteur_objets = (hauteur_fenetre * 0.20).clamp(100.0, 175.0);

        let mut action = None;
        let cadre = Frame::window(&ctx.global_style()).inner_margin(Margin::same(MARGE_DIALOGUE));
        let modal = Modal::new(Id::unique("dialogue_fiche_sig"))
            .frame(cadre)
            .show(ctx, |ui| {
                ui.set_width(LARGEUR_DIALOGUE);

                ui.heading(entete);
                theme::note(ui, sous_entete);
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label("Titre :");
                    ui.add(
                        TextEdit::singleline(&mut self.titre)
                            .desired_width(ui.available_width())
                            .hint_text("Titre de la fiche"),
                    );
                });

                ui.add_space(10.0);
                theme::encadre(ui, |ui| {
                    ui.strong("Champs à afficher");
                    ui.add_space(4.0);
                    if self.champs.is_empty() {
                        ui.label(RichText::new("Aucun champ attributaire dans cette couche.").weak());
                        return;
                    }
                    let nb_champs = self.champs.len();
                    let mut deplacer: Option<(usize, isize)> = None;
                    ScrollArea::vertical()
                        .id_salt("fiche_champs_scroll")
                        .auto_shrink([false, true])
                        .max_height(hauteur_champs)
                        .show(ui, |ui| {
                            let largeur_nom = (ui.available_width() - 68.0).max(160.0);
                            Grid::new("fiche_champs_grille")
                                .num_columns(3)
                                .spacing([6.0, 4.0])
                                .show(ui, |ui| {
                                    for (i, (nom, coche)) in self.champs.iter_mut().enumerate() {
                                        ui.allocate_ui_with_layout(
                                            vec2(largeur_nom, 22.0),
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                ui.checkbox(coche, nom.as_str());
                                            },
                                        );
                                        if ui
                                            .add_enabled(
                                                i > 0,
                                                Button::new("↑").min_size(vec2(24.0, 20.0)),
                                            )
                                            .on_hover_text("Monter")
                                            .clicked()
                                        {
                                            deplacer = Some((i, -1));
                                        }
                                        if ui
                                            .add_enabled(
                                                i + 1 < nb_champs,
                                                Button::new("↓").min_size(vec2(24.0, 20.0)),
                                            )
                                            .on_hover_text("Descendre")
                                            .clicked()
                                        {
                                            deplacer = Some((i, 1));
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    if let Some((i, delta)) = deplacer {
                        let cible = (i as isize + delta) as usize;
                        self.champs.swap(i, cible);
                    }
                });

                if let ModeDialogue::Plusieurs {
                    objets,
                    plage_de,
                    plage_a,
                } = &mut self.mode
                {
                    ui.add_space(10.0);
                    theme::encadre(ui, |ui| {
                        let total = objets.len();
                        let nb_coches = objets.iter().filter(|(_, _, on)| *on).count();
                        ui.horizontal(|ui| {
                            ui.strong(format!("Objets retenus ({nb_coches} / {total})"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add_enabled(nb_coches > 0, Button::new("Aucun")).clicked() {
                                    for (_, _, on) in objets.iter_mut() {
                                        *on = false;
                                    }
                                }
                                if ui
                                    .add_enabled(nb_coches < total, Button::new("Tous"))
                                    .clicked()
                                {
                                    for (_, _, on) in objets.iter_mut() {
                                        *on = true;
                                    }
                                }
                            });
                        });

                        let de_num = plage_de.trim().parse::<usize>().ok();
                        let a_num = plage_a.trim().parse::<usize>().ok();
                        let plage_valide = match (de_num, a_num) {
                            (Some(a), Some(b)) => a >= 1 && a <= b && b <= total,
                            _ => false,
                        };
                        ui.horizontal(|ui| {
                            ui.label("Plage : du");
                            ui.add(TextEdit::singleline(plage_de).desired_width(48.0));
                            ui.label("au");
                            ui.add(TextEdit::singleline(plage_a).desired_width(48.0));
                            if ui
                                .add_enabled(plage_valide, Button::new("Appliquer"))
                                .clicked()
                                && let (Some(a), Some(b)) = (de_num, a_num)
                            {
                                for (rang, (_, _, on)) in objets.iter_mut().enumerate() {
                                    let num = rang + 1;
                                    *on = num >= a && num <= b;
                                }
                            }
                        });

                        ui.add_space(4.0);
                        ScrollArea::vertical()
                            .id_salt("fiche_objets_scroll")
                            .auto_shrink([false, true])
                            .max_height(hauteur_objets)
                            .show(ui, |ui| {
                                for (idx, nom, on) in objets.iter_mut() {
                                    let libelle = if *nom == (*idx + 1).to_string() {
                                        format!("Objet {nom}")
                                    } else {
                                        format!("{}. Objet {nom}", *idx + 1)
                                    };
                                    ui.checkbox(on, libelle);
                                }
                            });
                    });
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.set_width(LARGEUR_DIALOGUE);
                    if ui.button("Annuler").clicked() {
                        action = Some(ActionDialogue::Annuler);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let titre = self.titre.trim().to_owned();
                        let champs = self.champs_actifs();
                        match &self.mode {
                            ModeDialogue::Unique { index_objet, .. } => {
                                if bouton_accent(ui, true, "Cadrage automatique").clicked() {
                                    action = Some(ActionDialogue::CadrageAuto {
                                        ids: vec![*index_objet],
                                        champs: champs.clone(),
                                        titre: titre.clone(),
                                    });
                                }
                                if ui
                                    .add_enabled(avec_photo, Button::new("Vue actuelle"))
                                    .on_hover_text("Utiliser la vue actuellement affichée et la recadrer")
                                    .clicked()
                                {
                                    action = Some(ActionDialogue::VueActuelle {
                                        index_objet: *index_objet,
                                        champs,
                                        titre,
                                    });
                                }
                            }
                            ModeDialogue::Plusieurs { objets, .. } => {
                                let ids: Vec<usize> = objets
                                    .iter()
                                    .filter_map(|(i, _, on)| on.then_some(*i))
                                    .collect();
                                let actif = !ids.is_empty();
                                if bouton_accent(ui, actif, "Cadrage automatique").clicked() {
                                    action = Some(ActionDialogue::CadrageAuto {
                                        ids: ids.clone(),
                                        champs: champs.clone(),
                                        titre: titre.clone(),
                                    });
                                }
                                if ui
                                    .add_enabled(actif, Button::new("Cadrage type"))
                                    .on_hover_text(
                                        "Régler le cadrage sur le premier objet et l'appliquer aux suivants",
                                    )
                                    .clicked()
                                {
                                    action = Some(ActionDialogue::CadrageType {
                                        ids,
                                        champs,
                                        titre,
                                    });
                                }
                            }
                        }
                    });
                });
            });

        if action.is_none() && modal.should_close() {
            action = Some(ActionDialogue::Annuler);
        }
        action
    }
}

fn bouton_accent(ui: &mut Ui, actif: bool, libelle: &str) -> eframe::egui::Response {
    if actif {
        ui.add(
            Button::new(RichText::new(libelle).color(Color32::WHITE)).fill(theme::COULEUR_ACCENT),
        )
    } else {
        ui.add_enabled(false, Button::new(libelle))
    }
}

/// Réponse de la barre de validation du recadrage interactif.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReponseCadrage {
    Valider,
    Annuler,
}

/// Dessine les masques de cadrage non interactifs sur la photo (`698:356`) et sur la carte (`230:300`),
/// ainsi que le bandeau « Valider le cadrage / Annuler ».
pub fn dessiner_cadre_cadrage(
    ctx: &Context,
    zone_photo: Option<Rect>,
    zone_carte: Option<Rect>,
    libelle_photo: &str,
    consigne: &str,
) -> Option<ReponseCadrage> {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        return Some(ReponseCadrage::Annuler);
    }
    let painter = ctx.layer_painter(LayerId::new(
        Order::Middle,
        Id::unique("cadre_fiche_calque"),
    ));
    let mut ancre_barre = None;

    if let Some(zone) = zone_photo
        && let Some(cadre) =
            rectangle_cadre_centre(zone, LARGEUR_PHOTO_FICHE / HAUTEUR_PHOTO_FICHE, None)
    {
        dessiner_masque_et_cadre(&painter, zone, cadre, libelle_photo);
        ancre_barre = Some(pos2(
            cadre.center().x,
            if zone.bottom() - cadre.bottom() >= 56.0 {
                cadre.bottom() + 10.0
            } else {
                cadre.bottom() - 52.0
            },
        ));
    }

    if let Some(zone) = zone_carte
        && let Some(cadre) = rectangle_cadre_centre(
            zone,
            LARGEUR_CARTE_FICHE / HAUTEUR_CARTE_FICHE,
            Some(LARGEUR_CARTE_FICHE),
        )
    {
        dessiner_masque_et_cadre(&painter, zone, cadre, "Fiche");
    }

    let pos = ancre_barre.unwrap_or_else(|| {
        let r = ctx.content_rect();
        pos2(r.center().x, r.bottom() - 60.0)
    });
    let mut reponse = None;
    Area::new(Id::unique("cadre_fiche_boutons"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::window(ui.style()).show(ui, |ui| {
                ui.set_max_width(520.0);
                ui.label(RichText::new(consigne).small());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() {
                        reponse = Some(ReponseCadrage::Annuler);
                    }
                    if ui
                        .button(
                            RichText::new("✔ Valider le cadrage")
                                .color(theme::COULEUR_ACCENT)
                                .strong(),
                        )
                        .clicked()
                    {
                        reponse = Some(ReponseCadrage::Valider);
                    }
                });
            });
        });
    reponse
}

fn rectangle_cadre_centre(zone: Rect, rapport: f64, largeur_max: Option<f64>) -> Option<Rect> {
    let w_src = zone.width().round().max(1.0) as u32;
    let h_src = zone.height().round().max(1.0) as u32;
    let (gx, gy, w, h) = boite_recadrage(w_src, h_src, rapport, largeur_max, None)?;
    Some(Rect::from_min_size(
        pos2(zone.left() + gx as f32, zone.top() + gy as f32),
        vec2(w as f32, h as f32),
    ))
}

fn dessiner_masque_et_cadre(painter: &eframe::egui::Painter, zone: Rect, cadre: Rect, titre: &str) {
    let ombre = Color32::from_rgba_unmultiplied(0, 0, 0, 135);
    if cadre.top() > zone.top() {
        painter.rect_filled(
            Rect::from_min_max(zone.min, pos2(zone.right(), cadre.top())),
            CornerRadius::ZERO,
            ombre,
        );
    }
    if cadre.bottom() < zone.bottom() {
        painter.rect_filled(
            Rect::from_min_max(pos2(zone.left(), cadre.bottom()), zone.max),
            CornerRadius::ZERO,
            ombre,
        );
    }
    if cadre.left() > zone.left() {
        painter.rect_filled(
            Rect::from_min_max(
                pos2(zone.left(), cadre.top()),
                pos2(cadre.left(), cadre.bottom()),
            ),
            CornerRadius::ZERO,
            ombre,
        );
    }
    if cadre.right() < zone.right() {
        painter.rect_filled(
            Rect::from_min_max(
                pos2(cadre.right(), cadre.top()),
                pos2(zone.right(), cadre.bottom()),
            ),
            CornerRadius::ZERO,
            ombre,
        );
    }
    painter.rect_stroke(
        cadre,
        CornerRadius::ZERO,
        Stroke::new(2.0, Color32::WHITE),
        StrokeKind::Inside,
    );
    let galley =
        painter.layout_no_wrap(titre.to_owned(), FontId::proportional(12.0), Color32::WHITE);
    let etiquette =
        Rect::from_min_size(cadre.min + vec2(8.0, 6.0), galley.size() + vec2(10.0, 4.0));
    painter.rect_filled(etiquette, 3.0, Color32::from_black_alpha(180));
    painter.galley(etiquette.min + vec2(5.0, 2.0), galley, Color32::WHITE);
}
