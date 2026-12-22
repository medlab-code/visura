// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Favoris » de la boîte d'informations : ajout, export, import et liste réorganisable.

use eframe::egui::{Align, Button, DragAndDrop, Id, Label, Layout, Rect, RichText, TextEdit, Ui};
use interface::theme::nombre;

use crate::boite_infos::{ChoixPhoto, ReponseBoite, texte_grise};
use crate::favoris::{Favori, Favoris};
use crate::photo::PhotoOuverte;

/// Ce que porte le glisser-déposer de la liste des favoris : l'identifiant du favori glissé.
#[derive(Clone)]
struct GlisseFavori(String);

/// Favori en cours de renommage : son identifiant, le titre saisi et si le focus reste à donner au champ.
pub struct Renommage {
    id: String,
    saisie: String,
    focus_demande: bool,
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
pub fn onglet_favoris(
    ui: &mut Ui,
    favoris: &mut Favoris,
    photo: Option<&PhotoOuverte>,
    renommage: &mut Option<Renommage>,
    message: &mut Option<String>,
    (ajout_en_cours, fichier_en_cours): (bool, bool),
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    let id_photo = photo.map(|photo| photo.fiche.id.as_str());
    reponse.ajouter_favori = bouton_d_ajout(ui, favoris, id_photo, ajout_en_cours);
    (reponse.exporter_favoris, reponse.importer_favoris) =
        boutons_de_fichier(ui, favoris.vide(), fichier_en_cours);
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
    for favori in favoris.liste() {
        let actuelle = id_photo == Some(favori.id.as_str());
        if renommage.as_ref().is_some_and(|etat| etat.id == favori.id) {
            let ligne = ui.horizontal(|ui| {
                if let Some(titre) = saisie_du_titre(ui, &favori.nom, renommage) {
                    a_renommer = Some((favori.id.clone(), titre));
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
                    if bouton_du_favori(ui, favori, actuelle) {
                        a_ouvrir = Some(ChoixPhoto {
                            id: favori.id.clone(),
                            cap: favori.cap,
                        });
                    }
                });
            });
        });
        lignes.push(ligne.response.rect);
    }
    if let Some((id, index)) = depot_du_glisser(ui, favoris, &lignes) {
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

/// Bouton « Ajouter la photo affichée », grisé tant qu'il ne peut pas avoir d'effet ; vrai s'il est cliqué.
fn bouton_d_ajout(
    ui: &mut Ui,
    favoris: &Favoris,
    id_photo: Option<&str>,
    ajout_en_cours: bool,
) -> bool {
    let deja_favorite = id_photo.is_some_and(|id| favoris.contient(id));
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
    bouton.clicked()
}

/// Boutons « Exporter… » et « Importer… » ; vrai pour celui qui est cliqué.
fn boutons_de_fichier(ui: &mut Ui, liste_vide: bool, fichier_en_cours: bool) -> (bool, bool) {
    ui.horizontal(|ui| {
        let export = ui.add_enabled(!liste_vide && !fichier_en_cours, Button::new("Exporter…"));
        let export = if liste_vide {
            export.on_disabled_hover_text("Aucun favori à enregistrer")
        } else if fichier_en_cours {
            export.on_disabled_hover_text(FICHIER_FAVORIS_EN_COURS)
        } else {
            export.on_hover_text(EXPORTER_FAVORIS)
        };
        let import = ui.add_enabled(!fichier_en_cours, Button::new("Importer…"));
        let import = if fichier_en_cours {
            import.on_disabled_hover_text(FICHIER_FAVORIS_EN_COURS)
        } else {
            import.on_hover_text(IMPORTER_FAVORIS)
        };
        (export.clicked(), import.clicked())
    })
    .inner
}

/// Champ de saisie du titre ; rend le titre validé. La fin de la saisie efface `renommage`.
fn saisie_du_titre(ui: &mut Ui, nom: &str, renommage: &mut Option<Renommage>) -> Option<String> {
    let etat = renommage.as_mut()?;
    let champ = ui.add(
        TextEdit::singleline(&mut etat.saisie)
            .desired_width(ui.available_width())
            .hint_text(nom),
    );
    if etat.focus_demande {
        champ.request_focus();
        etat.focus_demande = false;
    }
    let champ = champ.on_hover_text(TITRE_FAVORI);
    if !champ.lost_focus() {
        return None;
    }
    let annule = ui.input(|entree| entree.key_pressed(eframe::egui::Key::Escape));
    let titre = renommage.take()?.saisie;
    (!annule).then_some(titre)
}

/// Titre du favori (et son lieu, s'il a été renommé) ; vrai s'il est cliqué.
fn bouton_du_favori(ui: &mut Ui, favori: &Favori, actuelle: bool) -> bool {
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
    if favori.titre.is_some() {
        ui.add(Label::new(RichText::new(&favori.nom).weak().small()).wrap());
    }
    bouton.clicked()
}

/// Repère d'insertion pendant le glisser ; au relâchement, rend l'identifiant du favori glissé et son nouvel index.
fn depot_du_glisser(ui: &Ui, favoris: &Favoris, lignes: &[Rect]) -> Option<(String, usize)> {
    if let Some(glisse) = DragAndDrop::payload::<GlisseFavori>(ui.ctx())
        && let Some(depart) = favoris
            .liste()
            .iter()
            .position(|favori| favori.id == glisse.0)
        && let Some(position) = ui.input(|entree| entree.pointer.interact_pos())
        && ui.max_rect().x_range().contains(position.x)
    {
        let index = indice_d_insertion(lignes, position.y);
        // Juste avant ou juste après la ligne glissée : rien ne changerait, pas de repère.
        if index != depart && index != depart + 1 {
            let demi_espace = ui.spacing().item_spacing.y / 2.0;
            let y = y_du_repere(lignes, index, demi_espace);
            ui.painter()
                .hline(ui.max_rect().x_range(), y, ui.visuals().selection.stroke);
        }
        if ui.input(|entree| entree.pointer.primary_released()) {
            return Some((glisse.0.clone(), index));
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Context, Event, Key, Modifiers, Pos2, RawInput, pos2, vec2};

    use super::*;
    use crate::boite_infos::essais::{centre_du_texte, clic};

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
}
