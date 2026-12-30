// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Images des barres de la photo et de la carte, de leurs menus et des fenêtres, dessinées sans fenêtre ni carte
//! graphique (voir `planche`) : `cargo test -p appli planche -- --ignored`, puis `target/planches`.

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    CentralPanel, Color32, Context, Frame, FullOutput, Mesh, Pos2, RawInput, Rect, Shape, Theme,
    Ui, Vec2, pos2, vec2,
};
use services::{Application, ClientWeb};

use coeur::vue::Vue;

use crate::carte::Fond;
use crate::carte::{barre_outils_carte, menu_carte, selecteur_fond};
use crate::fenetre::disposition::Disposition;
use crate::fenetre::{a_propos, disposition};
use crate::mesures::dessin_hauteur::Cadre;
use crate::mesures::mesure_carte::Outil;
use crate::mesures::mesure_hauteur::Mesures;
use crate::photo::barre_photo::Demande;
use crate::photo::capture::Capture;
use crate::photo::carte_dates::Legende;
use crate::photo::dates::{Dates, Passage};
use crate::photo::etiquette_instance;
use crate::photo::lecteur::Lecteur;
use crate::photo::reglage_image::ReglageImage;
use crate::photo::vignettes::Vignettes;
use crate::photo::voisines::Sens;
use crate::photo::{
    barre_lecture, barre_photo, capture, carte_dates, commandes_photo, reglage_image,
};
use crate::planche::{ecrire, rendre};
use crate::ponts::essais::pont_joly;
use crate::profil::{self, PhotoDuProfil, Preferences, ProfilEnTravers};
use crate::sig::ActionSensible;
use crate::sig::confirmation_sig;
use crate::simulation::dessin;

pub fn client() -> Arc<ClientWeb> {
    let application = Application {
        dossier_cache: "essai",
        agent: "essai",
    };
    Arc::new(ClientWeb::new(application, None))
}

/// Une image d'egui de `taille` points, sur toute la place, au-dessus d'un ciel et d'une route simplifiés.
fn image(contexte: &Context, taille: Vec2, mut contenu: impl FnMut(&mut Ui, Rect)) -> FullOutput {
    let zone = Rect::from_min_size(Pos2::ZERO, taille);
    let entree = RawInput {
        screen_rect: Some(zone),
        // Une seconde par image : les fondus d'ouverture sont finis à la dernière.
        time: Some(contexte.cumulative_frame_nr() as f64),
        ..RawInput::default()
    };
    contexte.run_ui(entree, |ui| {
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            paysage(ui, zone);
            contenu(ui, zone);
        });
    })
}

fn paysage(ui: &Ui, zone: Rect) {
    let mut fond = Mesh::default();
    let horizon = zone.center().y;
    for (haut, bas, couleurs) in [
        (
            zone.top(),
            horizon,
            [
                Color32::from_rgb(110, 150, 200),
                Color32::from_rgb(215, 225, 235),
            ],
        ),
        (
            horizon,
            zone.bottom(),
            [
                Color32::from_rgb(120, 140, 90),
                Color32::from_rgb(95, 95, 95),
            ],
        ),
    ] {
        let base = fond.vertices.len() as u32;
        for (y, couleur) in [(haut, couleurs[0]), (bas, couleurs[1])] {
            fond.colored_vertex(pos2(zone.left(), y), couleur);
            fond.colored_vertex(pos2(zone.right(), y), couleur);
        }
        fond.add_triangle(base, base + 1, base + 2);
        fond.add_triangle(base + 2, base + 1, base + 3);
    }
    ui.painter().add(Shape::mesh(fond));
}

fn dates() -> Dates {
    let passages = [
        ("a", "2023-05-04T10:00:00Z"),
        ("b", "2024-08-20T10:00:00Z"),
        ("c", "2025-06-12T10:00:00Z"),
    ];
    Dates {
        passages: passages
            .map(|(id, date)| Passage {
                id: id.to_owned(),
                date: date.to_owned(),
                url_vignette: None,
                ouvert: id == "c",
            })
            .to_vec(),
        libelle: "juin 2025 · 2 autres dates".to_owned(),
    }
}

/// Barres de la photo, avec le panneau ouvert par `ouvert`.
fn visionneuse(contexte: &Context, taille: Vec2, ouvert: Option<Demande>) -> FullOutput {
    let etat = barre_photo::Etat {
        hauteur_possible: true,
        largeur_possible: true,
        releve_possible: true,
        simulation_possible: true,
        largeur_active: true,
        peut_annuler: true,
        peut_tout_effacer: true,
        profil_possible: true,
        dessus_possible: true,
        dessus_allume: true,
        capture_possible: true,
        masque_possible: true,
        masque_allume: true,
        // Sans panneau ouvert, l'étiquette de l'instance a la place du message.
        message: ouvert.map(|_| "Réglez les bords par leurs poignées rouges"),
        ..barre_photo::Etat::default()
    };
    let commandes = commandes_photo::Etat {
        affichable: true,
        a_360: true,
        a_cap: true,
        cap_regarde: 0.6,
        suivre_le_cap: true,
        a_suivante: true,
        a_precedente: false,
        vue_partagee: false,
    };
    // Arrêtée sur la photo seule, en lecture sous les panneaux ouverts.
    let lecture = barre_lecture::Etat {
        lecteur: ouvert.map(|_| Lecteur::nouveau(Sens::Avant, 2, Instant::now())),
        vitesse: 2,
        arriere: true,
        avant: true,
    };
    let mut vignettes = Vignettes::new(client());
    let mut reglage = ReglageImage::lu(Some("120"), None);
    reglage.ouvert = ouvert == Some(Demande::Image);
    let mut capture = Capture::default();
    capture.menu_ouvert = ouvert == Some(Demande::Capture);
    let (dates, pont) = (dates(), pont_joly());
    let legende = Legende {
        lieu: Some("Pouilly-en-Auxois – D981 – PR 28 +1619"),
        pont: Some(&pont),
    };
    image(contexte, taille, |ui, zone| {
        let _ = barre_photo::afficher(ui, zone, &etat);
        commandes_photo::afficher(ui, zone, &commandes);
        let encart = carte_dates::largeur_encart(ui, zone, &dates, legende);
        barre_lecture::afficher(ui, zone, encart, &lecture);
        if etat.message.is_none() {
            etiquette_instance::afficher(
                ui,
                zone,
                "IGN",
                Some("Conseil départemental de la Côte-d'Or"),
            );
        }
        carte_dates::deplier_pour_essai(ui);
        carte_dates::afficher(ui, zone, &dates, legende, &mut vignettes);
        let place = |demande| {
            let bouton = barre_photo::rectangle_du_bouton(zone, demande).expect("bouton");
            let ancre = barre_photo::coin_bas_droit_du_groupe(zone, demande).expect("groupe");
            (bouton, ancre)
        };
        let (bouton, ancre) = place(Demande::Image);
        reglage_image::afficher(ui, bouton, ancre, &mut reglage);
        let (bouton, ancre) = place(Demande::Capture);
        capture::afficher_menu(ui, bouton, ancre, &mut capture);
    })
}

/// La simulation d'une scène de synthèse, sur une chaussée unie : la photo elle-même ne se rend pas sans carte graphique.
fn simulation(contexte: &Context, taille: Vec2) -> FullOutput {
    let (simulation, photo) = crate::simulation::essais::scene();
    image(contexte, taille, |ui, zone| {
        let cadre = Cadre {
            cap_mesure: 0.0,
            vue: Vue {
                lacet: 0.0,
                tangage: -0.15,
                champ_vertical: 0.9,
                roulis: 0.0,
            },
            zone,
            rapport: f64::from(zone.width() / zone.height()),
        };
        let peintre = ui.painter_at(zone);
        peintre.rect_filled(zone, 0.0, Color32::from_gray(110));
        dessin::dessiner(&peintre, &cadre, &simulation, &photo.id);
    })
}

/// Barre d'outils de la carte, verticale dans la colonne et horizontale en grand.
fn carte(contexte: &Context, taille: Vec2) -> FullOutput {
    let mut fond = Fond::default();
    image(contexte, taille, |ui, zone| {
        for (coin, verticale) in [(zone.min, true), (zone.min + vec2(80.0, 0.0), false)] {
            let place = Rect::from_min_size(coin + Vec2::splat(10.0), taille);
            ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(place), |ui| {
                Frame::window(ui.style()).show(ui, |ui| {
                    let mut contenu = |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(2.0);
                        selecteur_fond::afficher(ui, &mut fond, verticale);
                        disposition::bouton_echange(ui, Disposition::Normale);
                        disposition::bouton_detacher(ui, Disposition::Normale);
                        ui.separator();
                        barre_outils_carte::afficher(ui, Some(Outil::Longueur), !verticale);
                        if !verticale {
                            ui.separator();
                            let etat = barre_photo::Etat {
                                peut_annuler: true,
                                ..barre_photo::Etat::default()
                            };
                            let reprises =
                                [Demande::Annuler, Demande::Refaire, Demande::ToutEffacer];
                            barre_photo::afficher_en_ligne(ui, &etat, &reprises);
                        }
                    };
                    if verticale {
                        ui.set_max_width(barre_outils_carte::LARGEUR_ICONE_SEULE);
                        ui.vertical(&mut contenu);
                    } else {
                        ui.horizontal(&mut contenu);
                    }
                });
            });
        }
    })
}

fn menu(contexte: &Context, taille: Vec2) -> FullOutput {
    let (mut filaire, mut cadastre, mut parcelle) = (true, true, false);
    image(contexte, taille, |ui, _| {
        Frame::popup(ui.style()).show(ui, |ui| {
            let reglages = menu_carte::Reglages {
                filaire: &mut filaire,
                cadastre: &mut cadastre,
                parcelle: &mut parcelle,
            };
            menu_carte::contenu(ui, reglages);
        });
    })
}

fn confirmation(contexte: &Context, taille: Vec2) -> FullOutput {
    let mut sig = crate::sig::essais::session(&[(4.8, 47.0)]);
    sig.autoriser(ActionSensible::Supprimer(0));
    image(contexte, taille, |ui, _| {
        confirmation_sig::afficher(ui.ctx(), &mut sig);
    })
}

fn fenetre_du_profil(contexte: &Context, taille: Vec2) -> FullOutput {
    let client = client();
    let (mut profil, photo) = ProfilEnTravers::pret(Preferences::default());
    profil.legende_ouverte = true;
    image(contexte, taille, |ui, _| {
        let photo = PhotoDuProfil {
            id: &photo,
            lieu: Some("D981 – PR 28 +1619"),
            voie: Some("D981"),
            position: None,
            cap: None,
            date: None,
            url_image: None,
            equirectangulaire: false,
        };
        let mesures = &mut Mesures::default();
        profil::afficher(
            ui.ctx(),
            None,
            &client,
            &mut profil,
            Some(photo),
            mesures,
            &mut || None,
        );
    })
}

#[test]
#[ignore = "écrit des images à regarder"]
fn planche_des_barres() {
    type Planche = (&'static str, Vec2, fn(&Context, Vec2) -> FullOutput);
    let photo = vec2(1000.0, 440.0);
    let vues: [Planche; 9] = [
        ("simulation", photo, simulation),
        ("menu", vec2(310.0, 300.0), menu),
        ("confirmation", vec2(460.0, 200.0), confirmation),
        ("photo", photo, |c, t| visionneuse(c, t, None)),
        ("photo-image", photo, |c, t| {
            visionneuse(c, t, Some(Demande::Image))
        }),
        ("photo-capture", photo, |c, t| {
            visionneuse(c, t, Some(Demande::Capture))
        }),
        ("carte", vec2(560.0, 260.0), carte),
        ("profil", vec2(1000.0, 640.0), fenetre_du_profil),
        ("a-propos", vec2(520.0, 720.0), |c, t| {
            image(c, t, |ui, _| a_propos::fenetre(ui.ctx(), &mut true))
        }),
    ];
    std::thread::scope(|portee| {
        for (nom, taille, vue) in vues {
            for (theme, nom_du_theme) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
                portee.spawn(move || {
                    let image = rendre(theme, taille, |contexte| vue(contexte, taille));
                    ecrire(&image, &format!("barre-{nom}-{nom_du_theme}"));
                });
            }
        }
    });
}
