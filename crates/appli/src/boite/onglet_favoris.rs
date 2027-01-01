// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Favoris » de la boîte d'informations : ajout, export, import et liste réorganisable.

use eframe::egui::{
    Align, CursorIcon, DragAndDrop, Id, Label, Layout, Rect, Response, RichText, Sense, Shape,
    TextEdit, TextStyle, Ui, UiBuilder, vec2,
};
use interface::theme::nombre;

use crate::boite::boite_infos::{ChoixPhoto, ReponseBoite, texte_grise};
use crate::boite::fiche::{
    ESPACE_FICHES, bouton_bleu, bouton_icone, bouton_icone_ou_raison, fiche, fiche_titree,
    fiche_vide, filet, fond_choisi,
};
use crate::favoris::{Favori, Favoris};
use crate::icones::{COTE, Icone};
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

impl Renommage {
    /// Le champ part de `titre` et prend la main.
    pub fn nouveau(id: &str, titre: &str) -> Self {
        Self {
            id: id.to_owned(),
            saisie: titre.to_owned(),
            focus_demande: true,
        }
    }

    pub fn appliquer(self, favoris: &mut Favoris) {
        favoris.renommer(&self.id, &self.saisie);
    }
}

/// Espace entre les boutons d'une ligne.
const ECART_BOUTONS: f32 = 2.0;

/// Infobulle du bouton « Ajouter ».
const AJOUTER_FAVORI: &str =
    "Ajoute la photo affichée aux favoris, nommée d'après son lieu (hameau, commune, voie, PR)";
/// Pourquoi le bouton d'ajout de favori est grisé pendant la recherche du lieu.
const AJOUT_FAVORI_EN_COURS: &str = "Recherche du lieu en cours";
/// Infobulle du bouton d'export.
const EXPORTER_FAVORIS: &str =
    "Enregistre les favoris dans un fichier JSON, à reprendre sur un autre poste";
/// Infobulle du bouton d'import.
const IMPORTER_FAVORIS: &str =
    "Ajoute les favoris d'un fichier JSON ; les photos déjà favorites restent une fois chacune";
/// Pourquoi les boutons d'export et d'import sont grisés pendant une opération de fichier.
const FICHIER_FAVORIS_EN_COURS: &str = "Opération de fichier en cours";
/// Infobulle de la saisie du titre d'un favori.
const TITRE_FAVORI: &str =
    "Titre du favori (vide : nom automatique du lieu). Entrée enregistre, Échap annule";
/// Infobulle de la poignée de réorganisation d'un favori.
const POIGNEE_FAVORI: &str = "Glisser pour changer l'ordre";

/// Onglet Favoris : ajout de la photo affichée, export et import, puis la liste, que l'on renomme et réorganise
/// au glisser-déposer.
pub fn onglet_favoris(
    ui: &mut Ui,
    favoris: &mut Favoris,
    photo: Option<&PhotoOuverte>,
    renommage: &mut Option<Renommage>,
    message: &mut Option<String>,
    (ajout_en_cours, fichier_en_cours): (bool, bool),
) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    let mut reponse = ReponseBoite::default();
    let id_photo = photo.map(|photo| photo.fiche.id.as_str());
    let nombre = match favoris.nombre() {
        0 => "Aucune photo".to_owned(),
        1 => "1 photo".to_owned(),
        n => format!("{n} photos"),
    };
    fiche_titree(ui, Icone::Favoris, "Favoris", &nombre, |ui| {
        ui.spacing_mut().item_spacing.x = ECART_BOUTONS;
        reponse.ajouter_favori = bouton_d_ajout(ui, favoris, photo, ajout_en_cours);
        (reponse.exporter_favoris, reponse.importer_favoris) =
            boutons_de_fichier(ui, favoris.vide(), fichier_en_cours);
    });
    if let Some(message) = message {
        texte_grise(ui, message);
    }
    if favoris.vide() {
        fiche_vide(
            ui,
            Icone::Favoris,
            "Aucun favori pour l'instant",
            "Le bouton « Ajouter » retient la photo affichée, pour y revenir d'un clic.",
        );
        return reponse;
    }
    for action in fiche(ui, |ui| liste(ui, favoris, id_photo, renommage)) {
        match action {
            ActionFavori::Ouvrir(choix) => reponse.a_ouvrir = Some(choix),
            ActionFavori::Retirer(id) => favoris.retirer(&id),
            ActionFavori::Renommer(id, titre) => favoris.renommer(&id, &titre),
            ActionFavori::Deplacer(id, index) => favoris.deplacer(&id, index),
        }
    }
    reponse
}

/// Ce que demande un geste dans la liste ; les favoris y sont désignés par leur identifiant.
enum ActionFavori {
    Ouvrir(ChoixPhoto),
    Retirer(String),
    Renommer(String, String),
    /// Nouveau rang du favori glissé.
    Deplacer(String, usize),
}

/// Une ligne par favori, réorganisable au glisser-déposer (sauf pendant la saisie d'un titre).
fn liste(
    ui: &mut Ui,
    favoris: &Favoris,
    id_photo: Option<&str>,
    renommage: &mut Option<Renommage>,
) -> Vec<ActionFavori> {
    let mut actions = Vec::new();
    let mut suivant = None;
    let mut lignes: Vec<Rect> = Vec::new();
    for favori in favoris.liste() {
        if let Some(precedente) = lignes.last() {
            let y = precedente.bottom() + ui.spacing().item_spacing.y / 2.0;
            let trait_fin = filet(ui.visuals());
            ui.painter().hline(ui.max_rect().x_range(), y, trait_fin);
        }
        let ligne = if renommage.as_ref().is_some_and(|etat| etat.id == favori.id) {
            ui.horizontal(|ui| {
                if let Some(titre) = saisie_du_titre(ui, &favori.nom, renommage) {
                    actions.push(ActionFavori::Renommer(favori.id.clone(), titre));
                }
            })
            .response
        } else {
            let actuelle = id_photo == Some(favori.id.as_str());
            let (ligne, demande) = ligne_du_favori(ui, favori, actuelle, &mut suivant);
            actions.extend(demande);
            ligne
        };
        lignes.push(ligne.rect);
    }
    let depot = depot_du_glisser(ui, favoris, &lignes);
    actions.extend(depot.map(|(id, index)| ActionFavori::Deplacer(id, index)));
    if suivant.is_some()
        && let Some(en_cours) = std::mem::replace(renommage, suivant)
    {
        actions.push(ActionFavori::Renommer(en_cours.id, en_cours.saisie));
    }
    actions
}

/// Poignée, titre, crayon et croix d'un favori ; un clic ailleurs que sur les boutons ouvre sa photo. `suivant` :
/// renommage demandé par le crayon.
fn ligne_du_favori(
    ui: &mut Ui,
    favori: &Favori,
    actuelle: bool,
    suivant: &mut Option<Renommage>,
) -> (Response, Option<ActionFavori>) {
    let mut action = None;
    let fond = ui.painter().add(Shape::Noop);
    let zone = UiBuilder::new()
        .id_salt(("favori", &favori.id))
        .sense(Sense::click());
    let ligne = ui.scope_builder(zone, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = ECART_BOUTONS;
            poignee(ui, favori);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if bouton_icone(ui, Icone::Croix, "Retirer ce favori").clicked() {
                    action = Some(ActionFavori::Retirer(favori.id.clone()));
                }
                if bouton_icone(ui, Icone::Crayon, "Renommer ce favori").clicked() {
                    *suivant = Some(Renommage::nouveau(
                        &favori.id,
                        favori.titre.as_deref().unwrap_or_default(),
                    ));
                }
                ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                    titre_du_favori(ui, favori);
                });
            });
        });
    });
    let ligne = ligne
        .response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(infobulle_du_favori(favori, actuelle));
    if actuelle {
        let zone = ligne.rect.expand2(vec2(4.0, 2.0));
        ui.painter()
            .set(fond, Shape::rect_filled(zone, 5, fond_choisi()));
    }
    if ligne.clicked() {
        action = Some(ActionFavori::Ouvrir(ChoixPhoto {
            id: favori.id.clone(),
            cap: favori.cap,
        }));
    }
    (ligne, action)
}

/// Poignée du glisser-déposer.
fn poignee(ui: &mut Ui, favori: &Favori) {
    ui.dnd_drag_source(
        Id::unique(("glisser_favori", &favori.id)),
        GlisseFavori(favori.id.clone()),
        |ui| {
            let cote = ui.spacing().interact_size.y;
            let (zone, _) = ui.allocate_exact_size(vec2(COTE, cote), Sense::hover());
            Icone::Poignee.dessiner(ui, zone, ui.visuals().weak_text_color());
        },
    )
    .response
    .on_hover_text(POIGNEE_FAVORI);
}

/// Bouton « Ajouter » (la photo affichée), grisé tant qu'il ne peut pas avoir d'effet ; vrai s'il est cliqué.
fn bouton_d_ajout(
    ui: &mut Ui,
    favoris: &Favoris,
    photo: Option<&PhotoOuverte>,
    ajout_en_cours: bool,
) -> bool {
    let refus = match photo {
        None => Some("Aucune photo affichée"),
        Some(photo) if favoris.contient(&photo.fiche.id) => {
            Some("Photo déjà en favori (la croix de sa ligne, dans la liste, la retire)")
        }
        Some(_) if ajout_en_cours => Some(AJOUT_FAVORI_EN_COURS),
        Some(photo) if photo.en_chargement() => Some("Photo en cours de chargement"),
        Some(_) => None,
    };
    ui.add_enabled(refus.is_none(), bouton_bleu("Ajouter"))
        .on_hover_text(AJOUTER_FAVORI)
        .on_disabled_hover_text(refus.unwrap_or_default())
        .clicked()
}

/// Boutons d'export et d'import ; vrai pour celui qui est cliqué.
fn boutons_de_fichier(ui: &mut Ui, liste_vide: bool, fichier_en_cours: bool) -> (bool, bool) {
    let en_cours = fichier_en_cours.then_some(FICHIER_FAVORIS_EN_COURS);
    let sans_export = if liste_vide {
        Some("Aucun favori à enregistrer")
    } else {
        en_cours
    };
    let export = bouton_icone_ou_raison(ui, Icone::Exporter, EXPORTER_FAVORIS, sans_export);
    let import = bouton_icone_ou_raison(ui, Icone::Importer, IMPORTER_FAVORIS, en_cours);
    (export.clicked(), import.clicked())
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

/// Titre du favori et, s'il a été renommé, son lieu. Le clic va à la ligne.
fn titre_du_favori(ui: &mut Ui, favori: &Favori) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let titre = favori.titre.as_ref().unwrap_or(&favori.nom);
    if favori.titre.is_none() {
        // Une seule ligne : à mi-hauteur des boutons.
        let vide = ui.spacing().interact_size.y - ui.text_style_height(&TextStyle::Body);
        ui.add_space((vide / 2.0).max(0.0));
    }
    ui.add(Label::new(titre).selectable(false).wrap());
    if favori.titre.is_some() {
        let lieu = RichText::new(&favori.nom).weak().small();
        ui.add(Label::new(lieu).selectable(false).wrap());
    }
}

fn infobulle_du_favori(favori: &Favori, actuelle: bool) -> String {
    if actuelle {
        return "Photo affichée".to_owned();
    }
    let cap = favori
        .cap
        .map(|cap| format!(" · Cap : {}°", nombre(cap, 1)))
        .unwrap_or_default();
    format!("Aller à la photo {}{cap}", favori.id)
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
    use eframe::egui::{CentralPanel, Context, Event, Key, Modifiers, Pos2, RawInput, pos2};

    use eframe::egui::epaint::ClippedShape;

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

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
    ) -> (ReponseBoite, Vec<ClippedShape>) {
        let mut reponse = ReponseBoite::default();
        let mut message = None;
        let entree = RawInput {
            events: evenements,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(LARGEUR, 400.0))),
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

    const LARGEUR: f32 = 320.0;
    /// Marges du panneau (8) et de la fiche (10) dans les essais.
    const BORD: f32 = 18.0;

    fn poignee_du_premier(shapes: &[ClippedShape]) -> Pos2 {
        let titre = centre_du_texte(shapes, "Photo du 01/01/2026");
        pos2(BORD + COTE / 2.0, titre.y)
    }

    /// Le crayon est juste à gauche de la croix ; les boutons ont ici le côté par défaut d'egui, 18 points.
    fn crayon_du_premier(shapes: &[ClippedShape]) -> Pos2 {
        let titre = centre_du_texte(shapes, "Photo du 01/01/2026");
        pos2(LARGEUR - BORD - 18.0 - ECART_BOUTONS - 9.0, titre.y)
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
        let crayon = crayon_du_premier(&shapes);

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
        let crayon = crayon_du_premier(&shapes);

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

    /// Le second favori en cours de renommage en « Mon virage », et un clic en `cible` de la ligne du premier.
    fn cliquer_pendant_un_renommage(
        cible: impl Fn(&[ClippedShape]) -> Pos2,
    ) -> (Favoris, Option<Renommage>) {
        let contexte = Context::default();
        let mut favoris = deux_favoris();
        let mut renommage = Some(Renommage::nouveau(
            "00000000-0000-0000-0000-000000000002",
            "Mon virage",
        ));
        let mut image =
            |evenements| image_favoris(&contexte, &mut favoris, &mut renommage, evenements).1;
        image(Vec::new());
        let p = cible(&image(Vec::new()));
        image(vec![Event::PointerMoved(p)]);
        image(vec![clic(p, true)]);
        image(vec![clic(p, false)]);
        image(Vec::new());
        (favoris, renommage)
    }

    #[test]
    fn renommer_un_autre_favori_garde_le_titre_en_cours_de_saisie() {
        let (favoris, renommage) = cliquer_pendant_un_renommage(crayon_du_premier);
        assert_eq!(favoris.liste()[1].titre.as_deref(), Some("Mon virage"));
        assert_eq!(
            renommage.map(|r| r.id).as_deref(),
            Some("00000000-0000-0000-0000-000000000001")
        );
    }

    #[test]
    fn retirer_un_favori_pendant_un_renommage_fait_les_deux() {
        let croix = |shapes: &[ClippedShape]| {
            let titre = centre_du_texte(shapes, "Photo du 01/01/2026");
            pos2(LARGEUR - BORD - 9.0, titre.y)
        };
        let (favoris, _) = cliquer_pendant_un_renommage(croix);
        assert_eq!(favoris.liste().len(), 1);
        assert_eq!(favoris.liste()[0].titre.as_deref(), Some("Mon virage"));
    }

    #[test]
    fn glisser_la_poignee_reorganise_les_favoris() {
        let contexte = Context::default();
        let mut favoris = deux_favoris();
        let mut renommage = None;
        let (_, shapes) = image_favoris(&contexte, &mut favoris, &mut renommage, Vec::new());
        let poignee = poignee_du_premier(&shapes);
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

    #[test]
    fn le_bouton_ajouter_attend_que_la_photo_soit_chargee() {
        use crate::photo::essais::{photo_pour_essai, photo_prete_pour_essai};

        for (photo, attendu) in [
            (photo_pour_essai(None), false),
            (photo_prete_pour_essai(None), true),
        ] {
            let contexte = Context::default();
            let mut favoris = Favoris::default();
            let mut image = |events: Vec<Event>| {
                let entree = RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(LARGEUR, 400.0))),
                    ..RawInput::default()
                };
                let mut reponse = ReponseBoite::default();
                let mut sortie = contexte.run_ui(entree, |ui| {
                    let etat = (false, false);
                    reponse =
                        onglet_favoris(ui, &mut favoris, Some(&photo), &mut None, &mut None, etat);
                });
                sortie.textures_delta.clear();
                (reponse.ajouter_favori, sortie.shapes)
            };
            let bouton = centre_du_texte(&image(Vec::new()).1, "Ajouter");
            image(vec![Event::PointerMoved(bouton)]);
            image(vec![clic(bouton, true)]);
            assert_eq!(image(vec![clic(bouton, false)]).0, attendu);
        }
    }
}
