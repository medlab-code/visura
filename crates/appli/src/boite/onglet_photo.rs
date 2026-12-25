// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Photo » : lieu, date et producteur de la photo ouverte, ce que valent sa position et son cap, sa séquence, et
//! l'ouverture d'une autre photo.

use std::time::Duration;

use eframe::egui::{Button, Id, RichText, TextEdit, Ui, vec2};
use interface::theme::{self, nombre};
use services::panoramax::Photo;

use crate::boite::boite_infos::{ChoixPhoto, ReponseBoite};
use crate::boite::fiche::{
    ESPACE_FICHES, Ligne, bouton_icone, en_tete, fiche, fiche_repliable, fiche_titree, fiche_vide,
    intertitre, lignes,
};
use crate::filtres::Filtres;
use crate::icones::Icone;
use crate::photo::PhotoOuverte;
use crate::photo::carte_dates::Legende;
use crate::ponts::{Chute, Pont};

/// Titre des détails repliés.
pub const DETAILS: &str = "Détails de la photo";
/// Durée (s) de la confirmation d'une copie.
const DUREE_COPIE: f64 = 2.0;

pub fn onglet_photo(
    ui: &mut Ui,
    id_saisi: &mut String,
    photo: Option<&PhotoOuverte>,
    legende: Legende,
    filtres: &Filtres,
) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    let mut reponse = ReponseBoite::default();
    if let Some(photo) = photo {
        let photo = &photo.fiche;
        lieu_et_date(ui, photo, legende);
        fiche(ui, |ui| lignes(ui, &lignes_de_la_position(photo)));
        sequence_seule(ui, photo, filtres, &mut reponse);
        let appareil = photo.appareil.as_deref().unwrap_or_default();
        fiche_repliable(ui, DETAILS, appareil, |ui| {
            lignes(ui, &lignes_des_details(photo));
        });
    } else {
        fiche_vide(
            ui,
            Icone::Photo,
            "Aucune photo ouverte",
            "Son lieu, sa date et sa précision s'afficheront ici.",
        );
    }
    if let Some(identifiant) = aller_a_une_photo(ui, id_saisi) {
        id_saisi.clear();
        reponse.a_ouvrir = Some(ChoixPhoto::seule(identifiant));
    }
    reponse
}

/// Nom du pont, ce qu'il franchit et sa hauteur de chute.
fn fiche_du_pont(ui: &mut Ui, pont: &Pont) {
    let chute = pont.chute();
    fiche(ui, |ui| {
        let franchi = pont.franchi().unwrap_or_default();
        en_tete(ui, Icone::Pont, pont.nom(), franchi, |_| {});
        let aide = chute.explication();
        let mut contenu = vec![Ligne::new("Hauteur de chute", chute.texte()).avec_aide(&aide)];
        if let Chute::Mesuree { methode, .. } = chute {
            contenu.push(Ligne::new("Source", methode).avec_aide(&aide));
        }
        lignes(ui, &contenu);
    });
}

/// Pont, lieu, puis date et producteur.
fn lieu_et_date(ui: &mut Ui, photo: &Photo, legende: Legende) {
    if let Some(pont) = legende.pont {
        fiche_du_pont(ui, pont);
    }
    let (route, commune) = route_et_commune(legende.lieu.unwrap_or("Recherche du lieu…"));
    fiche_titree(ui, Icone::Lieu, route, commune, |_| {});
    let date = photo.date.as_deref().map(texte_date);
    let producteur = texte_producteur(photo);
    fiche_titree(
        ui,
        Icone::Photo,
        date.as_deref().unwrap_or("Date inconnue"),
        producteur.as_deref().unwrap_or("Producteur inconnu"),
        |ui| {
            bouton_copier_l_identifiant(ui, &photo.id);
        },
    );
}

/// Bouton qui copie l'identifiant de la photo : une coche et « Copié » le confirment pendant [`DUREE_COPIE`] secondes.
fn bouton_copier_l_identifiant(ui: &mut Ui, identifiant: &str) {
    let cle = Id::unique("identifiant_copie");
    let maintenant = ui.input(|entree| entree.time);
    // Photo copiée en dernier, et heure de la copie : une autre photo garde son bouton ordinaire.
    let copie: Option<(String, f64)> = ui.data(|donnees| donnees.get_temp(cle));
    let reste = copie
        .filter(|(copiee, _)| copiee == identifiant)
        .map(|(_, heure)| heure + DUREE_COPIE - maintenant)
        .filter(|&reste| reste > 0.0);
    let (icone, infobulle) = match reste {
        Some(_) => (Icone::Copie, "Identifiant copié"),
        None => (Icone::Copier, "Copier l'identifiant de la photo"),
    };
    if bouton_icone(ui, icone, infobulle).clicked() {
        ui.ctx().copy_text(identifiant.to_owned());
        ui.data_mut(|donnees| donnees.insert_temp(cle, (identifiant.to_owned(), maintenant)));
        ui.ctx().request_repaint();
    }
    if let Some(reste) = reste {
        ui.label(RichText::new("Copié").small().color(theme::COULEUR_CONFORT));
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(reste));
    }
}

/// Le lieu coupé avant la commune, son dernier élément : « D981 – PR 28 +1619 » et « Pouilly-en-Auxois ».
fn route_et_commune(lieu: &str) -> (&str, &str) {
    lieu.rsplit_once(" – ").unwrap_or((lieu, ""))
}

/// Ce que valent la position et le cap, dont dépendent les mesures : voyant vert s'ils sont précis.
fn lignes_de_la_position(photo: &Photo) -> Vec<Ligne<'static>> {
    let voyant = |sur: bool| {
        if sur {
            theme::COULEUR_CONFORT
        } else {
            theme::COULEUR_VIGILANCE
        }
    };
    let precision = texte_precision(photo).unwrap_or_else(|| "précision inconnue".to_owned());
    let cap = match (photo.cap, photo.cap_precis) {
        (None, _) => "inconnu : ni hauteur ni largeur à mesurer",
        (Some(_), Some(_)) => "précis",
        (Some(_), None) => "au degré près",
    };
    vec![
        Ligne::new("Position", precision).avec_voyant(voyant(photo.correction_differentielle)),
        Ligne::new("Cap", cap).avec_voyant(voyant(photo.cap_precis.is_some())),
    ]
}

/// Bouton qui réduit la carte à la séquence de la photo, ou qui lève ce filtre.
fn sequence_seule(ui: &mut Ui, photo: &Photo, filtres: &Filtres, reponse: &mut ReponseBoite) {
    // Taille imposée : le texte se centre dans le bouton.
    let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
    if photo.sequence.is_some() && photo.sequence == filtres.criteres.sequence {
        reponse.retirer_sequence = ui
            .add_sized(taille, Button::new("Voir toutes les séquences"))
            .on_hover_text("Retirer le filtre par séquence de la carte")
            .clicked();
        return;
    }
    let possible = photo.sequence.is_some() && !filtres.resolution_en_cours();
    let clic = ui
        .add_enabled_ui(possible, |ui| {
            ui.add_sized(taille, Button::new("Voir seulement cette séquence"))
        })
        .inner
        .on_hover_text("N'afficher sur la carte que les photos prises à la suite de celle-ci")
        .on_disabled_hover_text(if photo.sequence.is_none() {
            "La séquence de cette photo est inconnue"
        } else {
            "Recherche de la séquence en cours"
        })
        .clicked();
    if clic {
        reponse.appliquer_sequence.clone_from(&photo.sequence);
    }
}

/// Infobulle de l'altitude.
const ALTITUDE_ELLIPSOIDALE: &str = "Hauteur au-dessus de l'ellipsoïde du GPS, et non l'altitude des cartes de l'IGN : elle la dépasse de près de 50 m en Côte-d'Or";

/// Valeurs techniques ; une valeur inconnue n'a pas de ligne.
fn lignes_des_details(photo: &Photo) -> Vec<Ligne<'static>> {
    let altitude = photo
        .altitude_ellipsoidale
        .map(|altitude| format!("{} m (ellipsoïde)", nombre(altitude, 1)));
    [
        Some(("Cap", photo.cap.map(|cap| texte_cap(cap, photo.cap_precis)))),
        Some(("Altitude GPS", altitude)),
        Some(("Appareil", photo.appareil.clone())),
        Some((
            "Dimensions",
            photo.dimensions.map(|(l, h)| texte_dimensions(l, h)),
        )),
        Some(("Séquence", photo.sequence.clone())),
        Some(("Identifiant", Some(photo.id.clone()))),
    ]
    .into_iter()
    .flatten()
    .filter_map(|(libelle, valeur)| {
        let ligne = Ligne::new(libelle, valeur?);
        Some(if libelle == "Altitude GPS" {
            ligne.avec_aide(ALTITUDE_ELLIPSOIDALE)
        } else {
            ligne
        })
    })
    .collect()
}

/// Infobulle du champ « Aller à une photo ».
const ALLER_A_UNE_PHOTO: &str = "Ouvre la photo par son identifiant (l'identifiant de la photo ouverte peut être copié plus haut)";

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

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Context, Event, OutputCommand, Pos2, RawInput, Rect};

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};
    use crate::photo::essais::{fiche_a_360, photo_pour_essai};

    #[test]
    fn le_lieu_se_coupe_avant_la_commune() {
        assert_eq!(
            route_et_commune("D981 – PR 28 +1619 – Pouilly-en-Auxois"),
            ("D981 – PR 28 +1619", "Pouilly-en-Auxois")
        );
        assert_eq!(route_et_commune("Vandenesse"), ("Vandenesse", ""));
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

    /// Clic sur le bouton `texte` de l'onglet, photo de la séquence « s » ouverte ; rend la réponse.
    fn cliquer(filtres: &Filtres, texte: &str) -> ReponseBoite {
        let contexte = Context::default();
        let mut photo = photo_pour_essai(Some(0.0));
        photo.fiche.sequence = Some("s".to_owned());
        let image = |evenements: Vec<Event>| {
            let mut reponse = ReponseBoite::default();
            let entree = RawInput {
                events: evenements,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 700.0))),
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    reponse = onglet_photo(
                        ui,
                        &mut String::new(),
                        Some(&photo),
                        Legende::default(),
                        filtres,
                    );
                });
            });
            sortie.textures_delta.clear();
            (reponse, sortie.shapes)
        };
        let bouton = centre_du_texte(&image(Vec::new()).1, texte);
        image(vec![Event::PointerMoved(bouton), clic(bouton, true)]);
        image(vec![clic(bouton, false)]).0
    }

    #[test]
    fn la_copie_de_l_identifiant_se_confirme_deux_secondes_pour_cette_photo() {
        let contexte = Context::default();
        // Rend les textes copiés et si « Copié » se voit
        let image = |photo: &str, heure: f64, evenements: Vec<Event>| {
            let entree = RawInput {
                time: Some(heure),
                events: evenements,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 100.0))),
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| bouton_copier_l_identifiant(ui, photo));
            sortie.textures_delta.clear();
            let confirmee = format!("{:?}", sortie.shapes).contains("Copié");
            let copies = sortie.platform_output.commands.iter().filter(
                |commande| matches!(commande, OutputCommand::CopyText(texte) if texte == photo),
            );
            (copies.count(), confirmee)
        };
        let bouton = Pos2::new(8.0, 8.0);
        assert_eq!(
            image("a", 0.0, vec![Event::PointerMoved(bouton)]),
            (0, false)
        );
        image("a", 0.1, vec![clic(bouton, true)]);
        assert_eq!(image("a", 0.2, vec![clic(bouton, false)]).0, 1);
        assert_eq!(image("a", 0.3, Vec::new()), (0, true));
        assert_eq!(image("b", 0.4, Vec::new()), (0, false), "autre photo");
        assert_eq!(image("a", 2.1, Vec::new()), (0, true));
        assert_eq!(image("a", 2.3, Vec::new()), (0, false));
    }

    #[test]
    fn la_sequence_de_la_photo_filtre_la_carte_puis_se_retire() {
        let mut filtres = Filtres::par_defaut();
        let reponse = cliquer(&filtres, "Voir seulement cette séquence");
        assert_eq!(reponse.appliquer_sequence.as_deref(), Some("s"));
        filtres.criteres.sequence = Some("s".to_owned());
        let reponse = cliquer(&filtres, "Voir toutes les séquences");
        assert!(reponse.retirer_sequence);
        assert_eq!(reponse.appliquer_sequence, None);
    }

    #[test]
    fn un_cap_inconnu_est_dit() {
        let textes = |cap| {
            let mut fiche = fiche_a_360(cap);
            fiche.cap_precis = None;
            lignes_de_la_position(&fiche).pop().unwrap().valeur
        };
        assert!(textes(None).starts_with("inconnu"));
        assert_eq!(textes(Some(12.0)), "au degré près");
    }
}
