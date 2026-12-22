// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Application » : accès aux services web, cache disque, version et sources.

use eframe::egui::{Align, Button, Label, Layout, RichText, Sense, Ui, vec2};
use interface::theme;

use crate::boite_infos::ReponseBoite;
use crate::fiche::{ESPACE_FICHES, en_tete, fiche, fiche_titree, repliable};
use crate::icones::Icone;
use crate::services_reseau::{EtatService, VerificationServices};

/// Titre de la liste repliée des services.
pub const DETAILS: &str = "Détail des services";

pub fn onglet_application(
    ui: &mut Ui,
    services: &VerificationServices,
    vidage_cache_en_cours: bool,
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    reponse.verifier_services = fiche(ui, |ui| fiche_des_services(ui, services));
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
    reponse.ouvrir_a_propos = fiche_titree(
        ui,
        Icone::Informations,
        concat!("Visura ", env!("CARGO_PKG_VERSION")),
        "Version, licence, sources de données",
        |ui| {
            ui.button("À propos")
                .on_hover_text("Version, licence, sources de données et bibliothèques externes")
                .clicked()
        },
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new("Photos : contributeurs").small().weak());
        ui.hyperlink_to(RichText::new("Panoramax").small(), "https://panoramax.fr");
    });
    reponse
}

/// Bilan, services en échec, et la liste entière repliée ; vrai si « Vérifier » est cliqué.
fn fiche_des_services(ui: &mut Ui, services: &VerificationServices) -> bool {
    let verifier = en_tete(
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
    ui.spacing_mut().item_spacing.y = 0.0;
    for (nom, etat) in services.lignes() {
        if matches!(etat, EtatService::Echec(_)) {
            ligne_de_service(ui, nom, etat);
        }
    }
    repliable(ui, DETAILS, "", |ui| {
        for (nom, etat) in services.lignes() {
            ligne_de_service(ui, nom, etat);
        }
    });
    verifier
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
mod tests {
    use eframe::egui::{CentralPanel, Context, Event, Pos2, RawInput, Rect};

    use super::*;
    use crate::boite_infos::essais::{centre_du_texte, clic};

    fn image(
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
                reponse = onglet_application(ui, services, vidage_cache_en_cours);
            });
        });
        sortie.textures_delta.clear();
        (reponse, sortie.shapes)
    }

    #[test]
    fn l_onglet_demande_verification_et_vidage_cache() {
        let contexte = Context::default();
        let services_en_cours = VerificationServices::new();
        let (_, shapes) = image(&contexte, &services_en_cours, true, Vec::new());
        let btn_verif = centre_du_texte(&shapes, "Vérifier");
        let btn_cache = centre_du_texte(&shapes, "Vider");

        // Boutons désactivés tant que la vérification ou le vidage est en cours.
        image(
            &contexte,
            &services_en_cours,
            true,
            vec![Event::PointerMoved(btn_verif), clic(btn_verif, true)],
        );
        let (rep_desactive, _) = image(
            &contexte,
            &services_en_cours,
            true,
            vec![clic(btn_verif, false)],
        );
        assert!(!rep_desactive.verifier_services);
        image(
            &contexte,
            &services_en_cours,
            true,
            vec![Event::PointerMoved(btn_cache), clic(btn_cache, true)],
        );
        let (rep_desactive_cache, _) = image(
            &contexte,
            &services_en_cours,
            true,
            vec![clic(btn_cache, false)],
        );
        assert!(!rep_desactive_cache.vider_cache);

        // Une fois la vérification terminée et le cache libre, les deux actions se déclenchent.
        let services_prets = VerificationServices::avec_etats_pour_essai();
        let (_, shapes) = image(&contexte, &services_prets, false, Vec::new());
        let btn_verif = centre_du_texte(&shapes, "Vérifier");
        let btn_cache = centre_du_texte(&shapes, "Vider");

        image(
            &contexte,
            &services_prets,
            false,
            vec![Event::PointerMoved(btn_verif), clic(btn_verif, true)],
        );
        let (rep_verif, _) = image(
            &contexte,
            &services_prets,
            false,
            vec![clic(btn_verif, false)],
        );
        assert!(rep_verif.verifier_services);

        image(
            &contexte,
            &services_prets,
            false,
            vec![Event::PointerMoved(btn_cache), clic(btn_cache, true)],
        );
        let (rep_cache, _) = image(
            &contexte,
            &services_prets,
            false,
            vec![clic(btn_cache, false)],
        );
        assert!(rep_cache.vider_cache);
    }

    #[test]
    fn l_onglet_ouvre_a_propos() {
        let contexte = Context::default();
        let services = VerificationServices::avec_etats_pour_essai();
        let (_, formes) = image(&contexte, &services, false, Vec::new());
        let bouton = centre_du_texte(&formes, "À propos");
        let appui = vec![Event::PointerMoved(bouton), clic(bouton, true)];
        image(&contexte, &services, false, appui);
        let (reponse, _) = image(&contexte, &services, false, vec![clic(bouton, false)]);
        assert!(reponse.ouvrir_a_propos);
    }

    #[test]
    fn un_service_en_echec_se_voit_sans_deplier() {
        let services = VerificationServices::avec_un_echec_pour_essai();
        let (nom, _) = services.lignes().next().unwrap();
        let (_, formes) = image(&Context::default(), &services, false, Vec::new());
        centre_du_texte(&formes, nom);
        centre_du_texte(&formes, "bloqué");
    }
}
