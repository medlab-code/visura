// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Application » : dossier de travail, accès aux services web, cache disque, version et sources.

use eframe::egui::{Align, Button, Color32, Label, Layout, RichText, Sense, Ui, vec2};
use eframe::egui_wgpu::wgpu;
use interface::theme;

use crate::boite::boite_infos::ReponseBoite;
use crate::boite::fiche::{
    ESPACE_FICHES, en_tete, fiche, fiche_titree, largeur_de_bouton, repliable,
};
use crate::dossier::EtatDuDossier;
use crate::icones::Icone;
use crate::services_reseau::{EtatService, VerificationServices};

/// Titre de la liste repliée des services.
pub const DETAILS: &str = "Détail des services";

const ENREGISTRER_LE_DOSSIER: &str = "Enregistrer…";
const OUVRIR_UN_DOSSIER: &str = "Ouvrir…";
const PAR_DOUBLE_CLIC: &str = "Ouvrir les fichiers .visura par double-clic";

/// Case de la limite de cadence.
const CADENCE_LIMITEE: &str = "Limiter à 30 images par seconde";

/// Conseil quand aucune carte graphique ne dessine.
const SANS_ACCELERATION: &str = "L'affichage est lent. \
     Installez ou mettez à jour le pilote de la carte graphique.";

/// Ce que l'onglet dit de la carte graphique.
pub struct CarteGraphique {
    nom: String,
    mode_de_dessin: String,
    /// Couleur du mode de dessin et de l'avertissement : bleu avec accélération matérielle, rouge sans.
    couleur: Color32,
    avertissement: Option<&'static str>,
}

/// Textes d'après l'adaptateur retenu : son nom, son interface graphique et son genre.
pub fn decrire_la_carte(
    nom: &str,
    interface_graphique: wgpu::Backend,
    genre: wgpu::DeviceType,
) -> CarteGraphique {
    let nom = match nom.trim() {
        "" => "Carte graphique inconnue",
        nom => nom,
    };
    let interface_graphique = match interface_graphique {
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Dx12 => "DX12",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        wgpu::Backend::Noop => "aucune",
    };
    let par_le_processeur = genre == wgpu::DeviceType::Cpu;
    let mode_de_dessin = if par_le_processeur {
        format!("Pas d'accélération matérielle ({interface_graphique} software)")
    } else {
        format!("Accélération matérielle activée ({interface_graphique})")
    };
    CarteGraphique {
        nom: nom.to_owned(),
        mode_de_dessin,
        couleur: if par_le_processeur {
            theme::COULEUR_DANGER
        } else {
            theme::COULEUR_ACCENT
        },
        avertissement: par_le_processeur.then_some(SANS_ACCELERATION),
    }
}

pub fn onglet_application(
    ui: &mut Ui,
    services: &VerificationServices,
    vidage_cache_en_cours: bool,
    carte_graphique: &CarteGraphique,
    cadence_limitee: bool,
    dossier: EtatDuDossier<'_>,
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    fiche(ui, |ui| fiche_du_dossier(ui, dossier, &mut reponse));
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
    reponse.basculer_cadence = fiche_de_la_carte(ui, carte_graphique, cadence_limitee);
    reponse.ouvrir_raccourcis = fiche_titree(
        ui,
        Icone::Informations,
        "Raccourcis clavier",
        "Navigation, mesures et dossier (F1 ou ?)",
        |ui| {
            ui.button("Raccourcis")
                .on_hover_text("Aide-mémoire des raccourcis clavier (F1 ou ?)")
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

/// Enregistrement et ouverture d'un dossier de travail, avec le message de la dernière opération.
fn fiche_du_dossier(ui: &mut Ui, dossier: EtatDuDossier<'_>, reponse: &mut ReponseBoite) {
    let sous_titre = "Mesures, simulation, couche SIG, favoris et photo ouverte";
    en_tete(
        ui,
        Icone::Enregistrer,
        "Dossier de travail",
        sous_titre,
        |_| {},
    );
    ui.horizontal_wrapped(|ui| {
        let taille = vec2(largeur_de_bouton(ui), ui.spacing().interact_size.y);
        let mut bouton = |texte: &str, aide: &str, interdit: Option<&str>| {
            ui.add_enabled(interdit.is_none(), Button::new(texte).min_size(taille))
                .on_hover_text(aide)
                .on_disabled_hover_text(interdit.unwrap_or_default())
                .clicked()
        };
        reponse.enregistrer_dossier = bouton(
            ENREGISTRER_LE_DOSSIER,
            "Choisir un fichier où tout enregistrer, à rouvrir ici ou sur un autre poste (Ctrl+Maj+S ; Ctrl+S réenregistre directement dans le dossier ouvert)",
            dossier.enregistrement_interdit,
        );
        reponse.ouvrir_dossier = bouton(
            OUVRIR_UN_DOSSIER,
            "Rouvrir un dossier enregistré : vous choisirez ce qui est repris (Ctrl+O)",
            dossier.ouverture_interdite,
        );
    });
    if let Some(mut associe) = dossier.associe {
        let case = ui.checkbox(&mut associe, PAR_DOUBLE_CLIC).on_hover_text(
            "Associe ces fichiers, et leur icône, à ce programme pour votre compte Windows",
        );
        reponse.associer_les_dossiers = case.changed().then_some(associe);
    }
    if let Some(message) = dossier.message {
        theme::note(ui, message);
    }
}

/// Nom de la carte graphique, mode de dessin, avertissement s'il y a lieu, et la limite à 30 images par seconde ;
/// vrai si sa case est cliquée.
fn fiche_de_la_carte(ui: &mut Ui, carte: &CarteGraphique, mut cadence_limitee: bool) -> bool {
    fiche(ui, |ui| {
        let couleur = theme::texte_colore(ui, carte.couleur);
        en_tete(
            ui,
            Icone::Informations,
            &carte.nom,
            RichText::new(&carte.mode_de_dessin).color(couleur),
            |_| {},
        );
        if let Some(avertissement) = carte.avertissement {
            ui.label(RichText::new(avertissement).small().color(couleur));
        }
        ui.checkbox(&mut cadence_limitee, CADENCE_LIMITEE)
            .on_hover_text(
                "Pour un ordinateur modeste : moins de chaleur et de bruit, mouvements un peu moins fluides",
            )
            .changed()
    })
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
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

    fn carte_d_essai(genre: wgpu::DeviceType) -> CarteGraphique {
        decrire_la_carte("Intel UHD Graphics", wgpu::Backend::Dx12, genre)
    }

    #[test]
    fn la_carte_graphique_est_nommee_sans_avertissement() {
        let carte = carte_d_essai(wgpu::DeviceType::IntegratedGpu);
        assert_eq!(carte.nom, "Intel UHD Graphics");
        assert_eq!(carte.couleur, theme::COULEUR_ACCENT);
        assert_eq!(
            carte.mode_de_dessin,
            "Accélération matérielle activée (DX12)"
        );
        assert_eq!(carte.avertissement, None);
    }

    #[test]
    fn le_dessin_par_le_processeur_est_signale() {
        let carte = carte_d_essai(wgpu::DeviceType::Cpu);
        assert_eq!(carte.couleur, theme::COULEUR_DANGER);
        assert_eq!(
            carte.mode_de_dessin,
            "Pas d'accélération matérielle (DX12 software)"
        );
        assert_eq!(carte.avertissement, Some(SANS_ACCELERATION));
    }

    #[test]
    fn une_carte_sans_nom_est_dite_inconnue() {
        let carte = decrire_la_carte(" ", wgpu::Backend::Gl, wgpu::DeviceType::Other);
        assert_eq!(carte.nom, "Carte graphique inconnue");
        assert_eq!(carte.avertissement, None);
    }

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
                let carte = carte_d_essai(wgpu::DeviceType::IntegratedGpu);
                let dossier = EtatDuDossier {
                    enregistrement_interdit: Some("Rien à enregistrer"),
                    associe: Some(false),
                    ..EtatDuDossier::default()
                };
                reponse =
                    onglet_application(ui, services, vidage_cache_en_cours, &carte, false, dossier);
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
    fn la_case_demande_de_limiter_la_cadence() {
        let contexte = Context::default();
        let services = VerificationServices::avec_etats_pour_essai();
        let (repos, formes) = image(&contexte, &services, false, Vec::new());
        assert!(!repos.basculer_cadence);
        let case = centre_du_texte(&formes, CADENCE_LIMITEE);
        let appui = vec![Event::PointerMoved(case), clic(case, true)];
        image(&contexte, &services, false, appui);
        let (reponse, _) = image(&contexte, &services, false, vec![clic(case, false)]);
        assert!(reponse.basculer_cadence);
    }

    #[test]
    fn l_onglet_ouvre_un_dossier_mais_n_enregistre_pas_un_dossier_vide() {
        let contexte = Context::default();
        let services = VerificationServices::avec_etats_pour_essai();
        for (texte, enregistre, ouvre) in [
            (ENREGISTRER_LE_DOSSIER, false, false),
            (OUVRIR_UN_DOSSIER, false, true),
        ] {
            let (_, formes) = image(&contexte, &services, false, Vec::new());
            let bouton = centre_du_texte(&formes, texte);
            let appui = vec![Event::PointerMoved(bouton), clic(bouton, true)];
            image(&contexte, &services, false, appui);
            let (reponse, _) = image(&contexte, &services, false, vec![clic(bouton, false)]);
            assert_eq!(reponse.enregistrer_dossier, enregistre);
            assert_eq!(reponse.ouvrir_dossier, ouvre);
        }
    }

    #[test]
    fn la_case_du_double_clic_demande_l_association() {
        let contexte = Context::default();
        let services = VerificationServices::avec_etats_pour_essai();
        let (repos, formes) = image(&contexte, &services, false, Vec::new());
        assert_eq!(repos.associer_les_dossiers, None);
        let case = centre_du_texte(&formes, PAR_DOUBLE_CLIC);
        let appui = vec![Event::PointerMoved(case), clic(case, true)];
        image(&contexte, &services, false, appui);
        let (reponse, _) = image(&contexte, &services, false, vec![clic(case, false)]);
        assert_eq!(reponse.associer_les_dossiers, Some(true));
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
    fn l_onglet_ouvre_les_raccourcis() {
        let contexte = Context::default();
        let services = VerificationServices::avec_etats_pour_essai();
        let (_, formes) = image(&contexte, &services, false, Vec::new());
        let bouton = centre_du_texte(&formes, "Raccourcis");
        let appui = vec![Event::PointerMoved(bouton), clic(bouton, true)];
        image(&contexte, &services, false, appui);
        let (reponse, _) = image(&contexte, &services, false, vec![clic(bouton, false)]);
        assert!(reponse.ouvrir_raccourcis);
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
