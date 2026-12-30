// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Menu contextuel au clic droit sur la carte (hors outil de mesure actif) : coordonnées WGS 84 et Lambert 93,
//! photo la plus proche, recentrage et liens externes (Géoportail, Google Maps, Street View).

use eframe::egui::{Button, OpenUrl, Response, Ui};
use geo::geodesie::{LonLat, wgs84_vers_lambert93};

use crate::carte::ActionCarte;

/// Point cliqué en attente dans le menu contextuel de la carte.
#[derive(Clone, Copy, Debug)]
pub struct PointMenu {
    pub position: LonLat,
    pub rayon_m: f64,
    pub zoom: f64,
}

/// Demande issue du menu contextuel de la carte.
#[derive(Clone, Copy, Debug)]
pub enum ReponseMenu {
    Action(ActionCarte),
    CentrerIci(LonLat),
    CentrerSurPhoto(LonLat),
}

/// Formate les coordonnées WGS 84 (`47.321540, 5.041230`).
pub fn texte_wgs84(position: LonLat) -> String {
    format!("{:.6}, {:.6}", position.lat, position.lon)
}

/// Formate les coordonnées Lambert 93 (`854312.4, 6692841.2`).
pub fn texte_lambert93(position: LonLat) -> String {
    let p = wgs84_vers_lambert93(position);
    format!("{:.1}, {:.1}", p.x, p.y)
}

/// URL du Géoportail centrée sur `position` au zoom `zoom`.
pub fn url_geoportail(position: LonLat, zoom: f64) -> String {
    let z = (zoom.round() as i32).clamp(1, 21);
    format!(
        "https://www.geoportail.gouv.fr/carte?c={:.6},{:.6}&z={z}&l0=ORTHOIMAGERY.ORTHOPHOTOS::GEOPORTAIL:OGC:WMTS(1)&permalink=yes",
        position.lon, position.lat
    )
}

/// URL Google Maps centrée sur `position` au zoom `zoom`.
pub fn url_google_maps(position: LonLat, zoom: f64) -> String {
    let z = (zoom.round() as i32).clamp(1, 21);
    format!(
        "https://www.google.com/maps/@?api=1&map_action=map&center={:.6},{:.6}&zoom={z}",
        position.lat, position.lon
    )
}

/// URL Google Street View vers `position`.
pub fn url_street_view(position: LonLat) -> String {
    format!(
        "https://www.google.com/maps/@?api=1&map_action=pano&viewpoint={:.6},{:.6}",
        position.lat, position.lon
    )
}

/// Affiche le menu contextuel rattaché à `reponse` sur `point` ; rend l'action demandée s'il y en a une.
pub fn afficher(
    reponse: &Response,
    point: PointMenu,
    photo_ouverte: Option<LonLat>,
) -> Option<ReponseMenu> {
    let mut choix = None;
    reponse.context_menu(|ui| {
        choix = contenu(ui, point, photo_ouverte);
    });
    choix
}

fn contenu(ui: &mut Ui, point: PointMenu, photo_ouverte: Option<LonLat>) -> Option<ReponseMenu> {
    let wgs84 = texte_wgs84(point.position);
    let lambert = texte_lambert93(point.position);
    let mut choix = None;

    if ui
        .button(format!("Copier WGS 84 ({wgs84})"))
        .on_hover_text("Copie latitude, longitude dans le presse-papiers")
        .clicked()
    {
        ui.ctx().copy_text(wgs84);
        ui.close();
    }
    if ui
        .button(format!("Copier Lambert 93 ({lambert})"))
        .on_hover_text("Copie X, Y (EPSG:2154) dans le presse-papiers")
        .clicked()
    {
        ui.ctx().copy_text(lambert);
        ui.close();
    }

    ui.separator();

    if ui
        .button("Ouvrir la photo la plus proche")
        .on_hover_text("Chercher la photo Panoramax la plus proche de ce point")
        .clicked()
    {
        choix = Some(ReponseMenu::Action(ActionCarte::Cliquer {
            position: point.position,
            rayon_m: point.rayon_m,
        }));
        ui.close();
    }
    if ui.button("Centrer la carte ici").clicked() {
        choix = Some(ReponseMenu::CentrerIci(point.position));
        ui.close();
    }
    let centrer_photo = ui
        .add_enabled(
            photo_ouverte.is_some(),
            Button::new("Centrer sur la photo ouverte"),
        )
        .on_disabled_hover_text("Aucune photo ouverte");
    if centrer_photo.clicked()
        && let Some(pos) = photo_ouverte
    {
        choix = Some(ReponseMenu::CentrerSurPhoto(pos));
        ui.close();
    }

    ui.separator();

    for (libelle, url) in [
        (
            "Ouvrir dans Géoportail",
            url_geoportail(point.position, point.zoom),
        ),
        (
            "Ouvrir dans Google Maps",
            url_google_maps(point.position, point.zoom),
        ),
        ("Ouvrir dans Street View", url_street_view(point.position)),
    ] {
        if ui.button(libelle).clicked() {
            ui.ctx().open_url(OpenUrl::new_tab(url));
            ui.close();
        }
    }

    choix
}

#[cfg(test)]
mod tests {
    use eframe::egui::{
        CentralPanel, Context, Event, OutputCommand, PointerButton, Pos2, RawInput, Rect, Sense,
        pos2, vec2,
    };

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

    #[test]
    fn coordonnees_et_urls_sont_formatees_correctement() {
        let dijon = LonLat {
            lon: 5.04123,
            lat: 47.32154,
        };
        assert_eq!(texte_wgs84(dijon), "47.321540, 5.041230");
        let l93 = wgs84_vers_lambert93(dijon);
        assert_eq!(
            texte_lambert93(dijon),
            format!("{:.1}, {:.1}", l93.x, l93.y)
        );
        assert!(url_geoportail(dijon, 17.2).contains("c=5.041230,47.321540&z=17"));
        assert!(url_google_maps(dijon, 17.2).contains("center=47.321540,5.041230&zoom=17"));
        assert!(url_street_view(dijon).contains("viewpoint=47.321540,5.041230"));
    }

    #[test]
    fn le_menu_contextuel_copie_les_coordonnees_et_emet_les_actions() {
        let contexte = Context::default();
        let ecran = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 500.0));
        let point = PointMenu {
            position: LonLat {
                lon: 5.04123,
                lat: 47.32154,
            },
            rayon_m: 15.0,
            zoom: 17.0,
        };
        let centre = pos2(200.0, 200.0);
        let mut bouton_copier = Pos2::ZERO;
        let mut copie = None;

        for image in 0..8 {
            let events = match image {
                1 => vec![Event::PointerMoved(centre)],
                2 => vec![Event::PointerButton {
                    pos: centre,
                    button: PointerButton::Secondary,
                    pressed: true,
                    modifiers: Default::default(),
                }],
                3 => vec![Event::PointerButton {
                    pos: centre,
                    button: PointerButton::Secondary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
                5 => vec![Event::PointerMoved(bouton_copier)],
                6 => vec![clic(bouton_copier, true)],
                7 => vec![clic(bouton_copier, false)],
                _ => Vec::new(),
            };
            let mut sortie = contexte.run_ui(
                RawInput {
                    screen_rect: Some(ecran),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        let resp = ui.allocate_rect(ecran, Sense::click_and_drag());
                        afficher(&resp, point, None);
                    });
                },
            );
            sortie.textures_delta.clear();
            if image == 4 {
                bouton_copier =
                    centre_du_texte(&sortie.shapes, "Copier WGS 84 (47.321540, 5.041230)");
            }
            for cmd in sortie.platform_output.commands {
                if let OutputCommand::CopyText(texte) = cmd {
                    copie = Some(texte);
                }
            }
        }
        assert_eq!(copie.as_deref(), Some("47.321540, 5.041230"));
    }
}
