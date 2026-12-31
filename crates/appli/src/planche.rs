// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Images de la boîte d'mesures, dessinées sans fenêtre ni carte graphique, pour juger son apparence. À lancer à
//! la main : `cargo test -p appli planche -- --ignored` ; les images vont dans `target/planches`.

use std::collections::HashMap;
use std::path::Path;

use coeur::hauteur::Direction;
use coeur::sig::Valeur;
use coeur::simulation::objets::{Appui, BandeCyclable, Ligne, Marque, Objet, Panneau};
use eframe::egui::epaint::{ImageDelta, Mesh, Primitive, Vertex};
use eframe::egui::{
    CentralPanel, Color32, ColorImage, Context, Frame, FullOutput, ImageData, Pos2, RawInput, Rect,
    TextureId, Theme, Vec2, vec2,
};
use interface::theme;

use crate::boite::boite_infos::essais::centre_du_texte;
use crate::boite::boite_infos::{Boite, Onglet};
use crate::boite::fiche::deplier_pour_essai;
use crate::boite::{onglet_application, onglet_dessus, onglet_photo};
use crate::dessus::export_dessus::ExportDessus;
use crate::dessus::vue_dessus::{EtatCalage, VueDuDessus};
use crate::dossier::EtatDuDossier;
use crate::favoris::{Favori, Favoris};
use crate::filtres::Filtres;
use crate::mesures::export::ExportMesures;
use crate::mesures::mesure_carte::{MesureCarte, Resultat};
use crate::mesures::mesure_hauteur::SessionHauteur;
use crate::mesures::mesure_largeur::Bord;
use crate::mesures::mesure_largeur::essais::posee;
use crate::mesures::panneau_hauteur::essais::mesures_a_deux_visees;
use crate::mesures::panneau_largeur;
use crate::photo::PhotoOuverte;
use crate::photo::carte_dates::Legende;
use crate::photo::essais::photo_pour_essai;
use crate::ponts::essais::pont_joly;
use crate::services_reseau::VerificationServices;
use crate::sig::SessionSig;
use crate::simulation::Pointage;

/// Pixels par point des images.
const ECHELLE: f32 = 2.0;

type Textures = HashMap<TextureId, ColorImage>;

fn appliquer(textures: &mut Textures, id: TextureId, delta: &ImageDelta) {
    let ImageData::Color(image) = &delta.image;
    let Some([x0, y0]) = delta.pos else {
        textures.insert(id, image.as_ref().clone());
        return;
    };
    let cible = textures.get_mut(&id).expect("texture déjà reçue");
    let largeur = cible.resolution()[0];
    for (rang, ligne) in image.pixels().chunks(image.resolution()[0]).enumerate() {
        let debut = (y0 + rang) * largeur + x0;
        cible.pixels_mut()[debut..debut + ligne.len()].copy_from_slice(ligne);
    }
}

/// Couleur de la texture en `uv`, interpolée entre les quatre pixels voisins.
fn lire(texture: &ColorImage, uv: Pos2) -> [f32; 4] {
    let [largeur, hauteur] = texture.resolution();
    let x = uv.x * largeur as f32 - 0.5;
    let y = uv.y * hauteur as f32 - 0.5;
    let mut somme = [0.0; 4];
    for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let (px, py) = (x.floor() + dx, y.floor() + dy);
        let poids = (1.0 - (x - px).abs()) * (1.0 - (y - py).abs());
        let colonne = px.clamp(0.0, largeur as f32 - 1.0) as usize;
        let ligne = py.clamp(0.0, hauteur as f32 - 1.0) as usize;
        let pixel = texture.pixels()[ligne * largeur + colonne].to_array();
        for (total, valeur) in somme.iter_mut().zip(pixel) {
            *total += poids * f32::from(valeur) / 255.0;
        }
    }
    somme
}

/// Dessine un triangle sur l'image, limité à `decoupe` (en points).
fn triangle(image: &mut ColorImage, sommets: [Vertex; 3], texture: &ColorImage, decoupe: Rect) {
    let [a, b, c] = sommets.map(|s| s.pos * ECHELLE);
    let aire = (b - a).x * (c - a).y - (b - a).y * (c - a).x;
    if aire == 0.0 {
        return;
    }
    let zone = Rect::from_points(&[a, b, c])
        .intersect(decoupe * ECHELLE)
        .intersect(Rect::from_min_size(
            Pos2::ZERO,
            vec2(image.resolution()[0] as f32, image.resolution()[1] as f32),
        ));
    if !zone.is_positive() {
        return;
    }
    for y in zone.top().floor() as usize..(zone.bottom().ceil() as usize).min(image.resolution()[1])
    {
        for x in
            zone.left().floor() as usize..(zone.right().ceil() as usize).min(image.resolution()[0])
        {
            let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
            let poids_de =
                |u: Pos2, v: Pos2| ((v - u).x * (p - u).y - (v - u).y * (p - u).x) / aire;
            let poids = [poids_de(b, c), poids_de(c, a), poids_de(a, b)];
            // Un pixel sur l'arête commune de deux triangles n'est dessiné que par l'un d'eux.
            if poids.iter().any(|&w| w < 0.0) || poids.contains(&0.0) && aire < 0.0 {
                continue;
            }
            if !(decoupe * ECHELLE).contains(p) {
                continue;
            }
            let mut uv = Vec2::ZERO;
            let mut teinte = [0.0; 4];
            for (sommet, w) in sommets.iter().zip(poids) {
                uv += sommet.uv.to_vec2() * w;
                for (total, valeur) in teinte.iter_mut().zip(sommet.color.to_array()) {
                    *total += w * f32::from(valeur) / 255.0;
                }
            }
            let texel = lire(texture, uv.to_pos2());
            let source: [f32; 4] = std::array::from_fn(|i| teinte[i] * texel[i]);
            let rang = y * image.width() + x;
            let pixel = &mut image.pixels_mut()[rang];
            let dessous = pixel.to_array();
            let melange: [u8; 4] = std::array::from_fn(|i| {
                let valeur = source[i] + f32::from(dessous[i]) / 255.0 * (1.0 - source[3]);
                (valeur * 255.0).round().clamp(0.0, 255.0) as u8
            });
            *pixel =
                Color32::from_rgba_premultiplied(melange[0], melange[1], melange[2], melange[3]);
        }
    }
}

fn dessiner_maillage(image: &mut ColorImage, maillage: &Mesh, textures: &Textures, decoupe: Rect) {
    let Some(texture) = textures.get(&maillage.texture_id) else {
        return;
    };
    for indices in maillage.indices.chunks(3) {
        let sommets = [0, 1, 2].map(|i| maillage.vertices[indices[i] as usize]);
        triangle(image, sommets, texture, decoupe);
    }
}

/// État de l'application nécessaire à la boîte.
struct Decor {
    hauteur: SessionHauteur,
    photo: PhotoOuverte,
    dessus: VueDuDessus,
    export: ExportDessus,
    favoris: Favoris,
    services: VerificationServices,
    filtres: Filtres,
    sig: SessionSig,
}

impl Decor {
    fn new() -> Self {
        let mut photo = photo_pour_essai(Some(123.45));
        photo.fiche.date = Some("2025-06-12T10:42:10+02:00".to_owned());
        photo.fiche.producteur = Some("Conseil départemental de la Côte-d'Or".to_owned());
        photo.fiche.licence = Some("etalab-2.0".to_owned());
        let mut favoris = Favoris::default();
        for rang in 1..=4 {
            let id = format!("00000000-0000-0000-0000-00000000000{rang}");
            favoris.ajouter(Favori::de_la_photo(id.clone(), None, None, None));
            favoris.renommer(&id, &format!("Pouilly-en-Auxois – D981 – PR 28 +0{rang}19"));
        }
        Self {
            hauteur: SessionHauteur::default(),
            photo,
            dessus: VueDuDessus::default(),
            export: ExportDessus::default(),
            favoris,
            services: VerificationServices::avec_etats_pour_essai(),
            filtres: Filtres::par_defaut(),
            sig: SessionSig::default(),
        }
    }
}

impl Decor {
    /// La vue du dessus allumée, une couche SIG de six bornes et un favori renommé.
    fn avec_les_outils() -> Self {
        let mut decor = Self::new();
        decor.dessus = VueDuDessus::allumee_pour_essai(&decor.photo.fiche.id);
        let id = "00000000-0000-0000-0000-000000000005".to_owned();
        let date = Some("2026-01-05");
        decor
            .favoris
            .ajouter(Favori::de_la_photo(id.clone(), None, date, None));
        decor.favoris.renommer(&id, "Pont du canal");
        decor.sig = crate::sig::essais::session(&[(4.8, 47.0); 6]);
        let couche = decor.sig.couche_mut().expect("couche d'essai");
        couche.objet_selectionne = Some(1);
        for (rang, statut) in ["vérifié", "à revoir", "absent"].into_iter().enumerate() {
            couche.poser_attribut(rang, "verif", Valeur::Texte(statut.to_owned()));
        }
        couche.style.colonne_couleur = "verif".to_owned();
        couche.recalculer();
        decor
    }

    /// Une hauteur en cours sur la photo affichée, à un ou deux sommets.
    fn avec_une_hauteur(deux_sommets: bool) -> Self {
        let mut decor = Self::new();
        (decor.hauteur.mesures, decor.hauteur.preparations) = mesures_a_deux_visees();
        decor.photo.fiche.id = "a".to_owned();
        decor.hauteur.mesures.definir_active(true);
        let calage = decor.hauteur.preparations.calage();
        decor.hauteur.mesures.poser_sommet(calage, "a", 0, 2.31);
        if deux_sommets {
            decor.hauteur.mesures.ajouter_sommet();
            decor.hauteur.mesures.poser_sommet(calage, "a", 1, 3.06);
        }
        decor
            .hauteur
            .mesures
            .actualiser(&decor.hauteur.preparations);
        decor
    }

    /// La simulation d'une scène de synthèse.
    fn avec_la_simulation() -> Self {
        let mut decor = Self::new();
        let (mut simulation, photo) = crate::simulation::essais::scene();
        // Un motif, une ligne, puis la bande, qui reste choisie
        for objet in [
            Objet::Marque(Marque::default()),
            Objet::Ligne(Ligne::default()),
            Objet::Bande(BandeCyclable::default()),
        ] {
            simulation.ajouter(objet);
        }
        decor.photo.fiche = photo;
        decor.hauteur.simulation = simulation;
        decor
    }

    /// La question de secours du calage du sol.
    fn avec_une_allure_a_choisir() -> Self {
        let mut decor = Self::new();
        decor.hauteur.simulation = crate::simulation::essais::scene_a_hauteur_supposee();
        decor
    }

    /// Deux vues d'un même aménagement, la seconde affichée.
    fn avec_deux_vues() -> Self {
        let mut decor = Self::new();
        let (mut simulation, une, autre) = crate::simulation::essais::deux_vues();
        crate::simulation::essais::montrer(&mut simulation, &une);
        simulation.ajouter(Objet::Panneau(Panneau::default()));
        simulation.ajouter(Objet::Bande(BandeCyclable::default()));
        crate::simulation::essais::montrer(&mut simulation, &autre);
        simulation.reprendre_l_amenagement(&une.id);
        simulation.choisir_le_pointage(Pointage::Objets);
        decor.photo.fiche = autre;
        decor.hauteur.simulation = simulation;
        decor
    }

    /// La même simulation, sur un effacement, un masque ou les réglages d'un axe au milieu.
    fn avec_la_simulation_sur(pointage: Option<Pointage>) -> Self {
        let mut decor = Self::avec_la_simulation();
        let photo = decor.photo.fiche.id.clone();
        let simulation = &mut decor.hauteur.simulation;
        match pointage {
            Some(pointage) => {
                simulation.choisir_le_pointage(pointage);
                for (cap, elevation) in [(-4.0, -12.0), (-3.0, -5.0), (2.0, -8.0)] {
                    simulation.pointer(&photo, Direction { cap, elevation });
                }
                // Le calcul de l'effacement, que la carte graphique fait faire
                simulation.simulation_a_poser(&photo, None);
            }
            None => {
                let axe = Ligne {
                    appui: Appui::Milieu,
                    decalage: 0.0,
                    ..Ligne::default()
                };
                simulation.ajouter(Objet::Ligne(axe));
            }
        }
        decor
    }

    fn avec_un_effacement() -> Self {
        Self::avec_la_simulation_sur(Some(Pointage::Effacements))
    }

    fn avec_un_tampon() -> Self {
        Self::avec_la_simulation_sur(Some(Pointage::Tampons))
    }

    fn avec_un_masque() -> Self {
        Self::avec_la_simulation_sur(Some(Pointage::Masques))
    }

    fn avec_un_axe_au_milieu() -> Self {
        Self::avec_la_simulation_sur(None)
    }

    /// Les mêmes mesures, une largeur en cours, une longueur et une surface.
    fn avec_toutes_les_mesures() -> Self {
        let mut decor = Self::avec_une_hauteur(true);
        let fiche = decor.photo.fiche.clone();
        decor.hauteur.mesures.definir_largeur_active(true);
        let posee = posee(&fiche, 2.0, EtatCalage::Calee);
        decor
            .hauteur
            .mesures
            .suivre_la_photo(&fiche, Some(posee), 0.0);
        decor.hauteur.mesures.decaler_bord(Bord::Droit, 1.2, true);
        for resultat in [
            Resultat::Longueur {
                metres: 23.6,
                incertitude: Some(0.4),
            },
            Resultat::Surface {
                aire: 146.2,
                perimetre: 52.8,
            },
        ] {
            decor.hauteur.mesures.ajouter_carte(MesureCarte {
                nom: String::new(),
                points: Vec::new(),
                resultat,
                photo: None,
            });
        }
        decor
    }
}

/// Une image à rendre : nom du fichier, taille, onglet (vrai si la boîte est repliée) et décor.
type Planche = (&'static str, Vec2, (Onglet, bool), fn() -> Decor);

/// Une image de la boîte, seule dans une fenêtre de `taille` points.
fn afficher(contexte: &Context, decor: &mut Decor, boite: &mut Boite, taille: Vec2) -> FullOutput {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, taille)),
        ..RawInput::default()
    };
    contexte.run_ui(entree, |ui| {
        let cadre = Frame::NONE.fill(ui.visuals().panel_fill);
        CentralPanel::default().frame(cadre).show(ui, |ui| {
            boite.afficher(
                ui,
                crate::boite::boite_infos::ContexteBoite {
                    hauteur: &mut decor.hauteur,
                    export_mesures: &ExportMesures::default(),
                    photo: Some(&decor.photo),
                    legende: Legende {
                        lieu: Some("D981 – PR 28 +1619 – Pouilly-en-Auxois"),
                        pont: Some(&pont_joly()),
                    },
                    dessus: &mut decor.dessus,
                    limite_texture: 8192,
                    export_dessus: &mut decor.export,
                    favoris: &mut decor.favoris,
                    ajout_en_cours: false,
                    fichier_en_cours: false,
                    services: &decor.services,
                    vidage_cache_en_cours: false,
                    carte_graphique: &crate::boite::onglet_application::decrire_la_carte(
                        "Intel UHD Graphics",
                        eframe::egui_wgpu::wgpu::Backend::Dx12,
                        eframe::egui_wgpu::wgpu::DeviceType::IntegratedGpu,
                    ),
                    cadence_limitee: false,
                    dossier: EtatDuDossier::default(),
                    filtres: &mut decor.filtres,
                    sig: &mut decor.sig,
                    fiche_en_cours: false,
                    fiche_info: None,
                },
            );
        });
    })
}

/// Image de la boîte sur l'onglet donné.
fn image_de_la_boite(
    theme: Theme,
    taille: Vec2,
    (onglet, repliee): (Onglet, bool),
    mut decor: Decor,
) -> ColorImage {
    let mut boite = Boite::new(onglet, repliee);
    rendre(theme, taille, |contexte| {
        afficher(contexte, &mut decor, &mut boite, taille)
    })
}

/// Dessine une interface de `taille` points par le processeur ; `image` fait une image d'egui.
pub fn rendre(
    theme: Theme,
    taille: Vec2,
    mut image: impl FnMut(&Context) -> FullOutput,
) -> ColorImage {
    let contexte = Context::default();
    egui_extras::install_image_loaders(&contexte);
    theme::appliquer(&contexte);
    contexte.set_theme(theme);
    let mut textures = Textures::new();
    let mut primitives = Vec::new();
    contexte.set_pixels_per_point(ECHELLE);
    // L'échelle change à la première image, qui reste vide : une fenêtre y prendrait une taille fausse. Les suivantes
    // laissent egui ajuster sa mise en page.
    for passe in 0..4 {
        let mut sortie = if passe == 0 {
            contexte.run_ui(RawInput::default(), |_| {})
        } else {
            image(&contexte)
        };
        for (id, deltas) in &sortie.textures_delta.set {
            for delta in deltas {
                appliquer(&mut textures, *id, delta);
            }
        }
        sortie.textures_delta.clear();
        let formes = std::mem::take(&mut sortie.shapes);
        primitives = contexte.tessellate(formes, sortie.pixels_per_point);
    }
    let pixels = [(taille.x * ECHELLE) as usize, (taille.y * ECHELLE) as usize];
    let mut image = ColorImage::filled(pixels, Color32::BLACK);
    for primitive in &primitives {
        if let Primitive::Mesh(maillage) = &primitive.primitive {
            dessiner_maillage(&mut image, maillage, &textures, primitive.clip_rect);
        }
    }
    image
}

/// Écrit l'image `nom` dans `target/planches`.
pub fn ecrire(image: &ColorImage, nom: &str) {
    let dossier = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/planches");
    std::fs::create_dir_all(&dossier).expect("dossier des planches");
    enregistrer(image, &dossier.join(format!("{nom}.png")));
}

fn enregistrer(image: &ColorImage, chemin: &Path) {
    let octets: Vec<u8> = image.pixels().iter().flat_map(Color32::to_array).collect();
    let [largeur, hauteur] = image.resolution().map(|cote| cote as u32);
    image::RgbaImage::from_raw(largeur, hauteur, octets)
        .expect("dimensions de l'image")
        .save(chemin)
        .expect("image enregistrée");
}

#[test]
fn un_contenu_trop_large_ne_pousse_pas_la_barre_du_bas() {
    let contexte = Context::default();
    theme::appliquer(&contexte);
    let mut decor = Decor::new();
    let mut boite = Boite::new(Onglet::Photo, false);
    let taille = vec2(420.0, 400.0);
    for _ in 0..2 {
        let mut sortie = afficher(&contexte, &mut decor, &mut boite, taille);
        sortie.textures_delta.clear();
        let derniere = centre_du_texte(&sortie.shapes, "Application");
        assert!(
            derniere.x < taille.x - 30.0,
            "« Application » en {derniere:?}"
        );
    }
}

/// Rien ne doit sortir du panneau, même au plus étroit : ce qui déborde est coupé sans que l'on puisse le faire défiler.
#[test]
fn aucun_onglet_ne_deborde_du_panneau() {
    for largeur in [280.0, 464.0] {
        let taille = vec2(largeur, 900.0);
        for onglet in Onglet::HAUT.into_iter().chain(Onglet::BAS) {
            for decor in [
                Decor::avec_toutes_les_mesures,
                Decor::avec_les_outils,
                Decor::avec_la_simulation,
                Decor::avec_un_effacement,
                Decor::avec_un_tampon,
                Decor::avec_un_masque,
                Decor::avec_un_axe_au_milieu,
                Decor::avec_deux_vues,
            ] {
                let contexte = Context::default();
                theme::appliquer(&contexte);
                let (mut decor, mut boite) = (decor(), Boite::new(onglet, false));
                for titre in [
                    "Filtre",
                    "Couleurs et légende",
                    "Étiquettes",
                    onglet_photo::DETAILS,
                    onglet_dessus::DETAILS,
                    onglet_application::DETAILS,
                    panneau_largeur::DETAILS,
                ] {
                    deplier_pour_essai(&contexte, titre);
                }
                // La première image sert à egui à mesurer les textes et les zones.
                afficher(&contexte, &mut decor, &mut boite, taille)
                    .textures_delta
                    .clear();
                let mut sortie = afficher(&contexte, &mut decor, &mut boite, taille);
                sortie.textures_delta.clear();
                let droite = sortie
                    .shapes
                    .iter()
                    .map(|forme| forme.shape.visual_bounding_rect().right())
                    .filter(|droite| droite.is_finite())
                    .fold(0.0, f32::max);
                assert!(
                    droite <= largeur + 1.0,
                    "{onglet:?} va jusqu'à {droite} pour {largeur}"
                );
            }
        }
    }
}

#[test]
#[ignore = "écrit des images à regarder"]
fn planche_de_la_boite() {
    let taille = vec2(464.0, 400.0);
    let etroite = vec2(280.0, 400.0);
    let haute = vec2(taille.x, 700.0);
    let mesures = (Onglet::Mesures, false);
    let mut planches: Vec<Planche> = vec![
        (
            "outils-sig",
            haute,
            (Onglet::Sig, false),
            Decor::avec_les_outils,
        ),
        (
            "outils-favoris",
            taille,
            (Onglet::Favoris, false),
            Decor::avec_les_outils,
        ),
        (
            "outils-dessus",
            taille,
            (Onglet::Dessus, false),
            Decor::avec_les_outils,
        ),
        (
            "outils-filtres",
            haute,
            (Onglet::Filtres, false),
            Decor::new,
        ),
        (
            "etroite-sig",
            vec2(280.0, 700.0),
            (Onglet::Sig, false),
            Decor::avec_les_outils,
        ),
        (
            "etroite-favoris",
            etroite,
            (Onglet::Favoris, false),
            Decor::avec_les_outils,
        ),
        (
            "etroite-dessus",
            etroite,
            (Onglet::Dessus, false),
            Decor::avec_les_outils,
        ),
        (
            "etroite-filtres",
            vec2(280.0, 700.0),
            (Onglet::Filtres, false),
            Decor::new,
        ),
        ("hauteur", taille, mesures, || {
            Decor::avec_une_hauteur(false)
        }),
        ("hauteur-2", taille, mesures, || {
            Decor::avec_une_hauteur(true)
        }),
        (
            "simulation",
            vec2(taille.x, 1800.0),
            mesures,
            Decor::avec_la_simulation,
        ),
        (
            "simulation-allure",
            vec2(taille.x, 900.0),
            mesures,
            Decor::avec_une_allure_a_choisir,
        ),
        (
            "simulation-deux-vues",
            vec2(taille.x, 1800.0),
            mesures,
            Decor::avec_deux_vues,
        ),
        ("largeur", taille, mesures, Decor::avec_toutes_les_mesures),
        ("liste", taille, mesures, Decor::avec_toutes_les_mesures),
        (
            "etroite-liste",
            etroite,
            mesures,
            Decor::avec_toutes_les_mesures,
        ),
        (
            "etroite-largeur",
            etroite,
            mesures,
            Decor::avec_toutes_les_mesures,
        ),
        ("etroite-photo", etroite, (Onglet::Photo, false), Decor::new),
        (
            "repliee",
            vec2(464.0, 78.0),
            (Onglet::Photo, true),
            Decor::new,
        ),
    ];
    for onglet in Onglet::HAUT.into_iter().chain(Onglet::BAS) {
        planches.push((onglet.en_chaine(), taille, (onglet, false), Decor::new));
    }
    // Un fil par image : le dessin par le processeur est lent.
    std::thread::scope(|portee| {
        for (nom, taille, boite, decor) in planches {
            for (theme, nom_du_theme) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
                portee.spawn(move || {
                    let image = image_de_la_boite(theme, taille, boite, decor());
                    ecrire(&image, &format!("{nom}-{nom_du_theme}"));
                });
            }
        }
    });
}
