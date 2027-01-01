// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fs;

use coeur::simulation::objets::{BandeCyclable, Objet, Panneau};

use eframe::egui_wgpu::wgpu;

use super::ecriture::{Copie, Description, copier, ecrire, exporter, noms_libres};
use super::*;
use crate::photo::rendu_photo::hors_ecran::peripherique;
use crate::simulation::composition::Image;
use crate::simulation::legende::Origine;

fn situation() -> Situation {
    Situation {
        chargement: false,
        calcul: false,
        taille_max: 2048,
        vehicule_a_masquer: false,
    }
}

#[test]
fn le_bouton_dit_pourquoi_il_est_grise() {
    let mut export = Export::default();
    let raison = |e: &Export, proposees, cochees| {
        e.raison_de_l_interdiction(proposees, cochees).unwrap_or("")
    };
    assert!(raison(&export, 1, 1).contains("chargement"));
    export.situation = Some(Situation {
        calcul: true,
        ..situation()
    });
    assert!(raison(&export, 1, 1).contains("Calcul"));
    export.situation = Some(situation());
    assert!(raison(&export, 0, 0).contains("Rien à enregistrer"));
    assert!(raison(&export, 2, 0).contains("une vue"));
    assert_eq!(export.raison_de_l_interdiction(2, 1), None);
    export.images = ImagesChoisies {
        avant: false,
        apres: false,
        cote_a_cote: false,
    };
    assert!(raison(&export, 1, 1).contains("Avant"));
    export.images = ImagesChoisies::default();
    export.taille = Taille::Uhd;
    assert!(raison(&export, 1, 1).contains("carte graphique"));
    export.dossier = Some(std::env::temp_dir());
    export
        .commencer(FileDeVues::nouvelle(
            "a".to_owned(),
            Vec::new(),
            Instant::now(),
        ))
        .expect("file");
    assert!(raison(&export, 1, 1).contains("en cours"));
}

#[test]
fn la_fin_dit_le_nombre_d_images_les_echecs_et_l_annulation() {
    let dossier = Path::new("/home/a/Images/Visura");
    let dit = |ecrites, echecs: &[(usize, String)], annulee| {
        issue_de_la_file(ecrites, dossier, echecs, annulee).texte
    };
    assert_eq!(
        dit(1, &[], false),
        "1 image enregistrée dans Images / Visura"
    );
    assert_eq!(
        issue_de_la_file(1, dossier, &[], false).dossier.as_deref(),
        Some(dossier)
    );
    assert_eq!(issue_de_la_file(0, dossier, &[], true).dossier, None);
    assert_eq!(
        dit(6, &[], false),
        "6 images enregistrées dans Images / Visura"
    );
    assert_eq!(
        dit(0, &[], true),
        "Enregistrement annulé : aucune image écrite"
    );
    assert!(dit(3, &[], true).starts_with("Enregistrement annulé : 3 images"));
    let echecs = [(2, "chargement trop long".to_owned())];
    let issue = issue_de_la_file(3, dossier, &echecs, false);
    assert!(issue.erreur);
    assert!(
        issue
            .texte
            .ends_with("\nVue 2 non enregistrée : chargement trop long")
    );
    assert_eq!(
        chemin_court(Path::new("/home/a/Images/Visura")),
        "Images / Visura"
    );
    assert_eq!(chemin_court(Path::new("/Visura")), "Visura");
    // Une racine n'a pas de nom : le chemin entier, plutôt que rien.
    assert_eq!(chemin_court(Path::new("/")), "/");
    #[cfg(windows)]
    assert_eq!(chemin_court(Path::new(r"D:\")), r"D:\");
}

#[test]
fn une_vue_sans_rien_a_montrer_dit_pourquoi() {
    let (mut simulation, _) = crate::simulation::essais::scene();
    let raison = |simulation: &Simulation| simulation.vues_a_enregistrer()[0].raison;
    assert_eq!(raison(&simulation), Some("Rien à montrer sur cette vue"));
    assert!(simulation.vues_cochees().is_empty());
    simulation.ajouter(Objet::Bande(BandeCyclable::default()));
    assert_eq!(raison(&simulation), None);
    let [vue] = &simulation.vues_cochees()[..] else {
        panic!("une vue");
    };
    assert_eq!(vue.numero, 1);
    let photo = vue.photo.clone();
    simulation.export.decochees.insert(photo);
    assert!(simulation.vues_cochees().is_empty());
}

#[test]
fn le_vehicule_n_est_a_l_ecran_que_vue_baissee() {
    let elevations = [-40.0; COLONNES];
    let vue = |tangage: f64| Vue {
        lacet: 0.0,
        tangage: tangage.to_radians(),
        champ_vertical: 60.0_f64.to_radians(),
        roulis: 0.0,
    };
    assert!(!vehicule_a_l_ecran(&elevations, &vue(0.0), 1.6));
    assert!(vehicule_a_l_ecran(&elevations, &vue(-30.0), 1.6));
}

fn dossier_d_essai(nom: &str) -> PathBuf {
    let dossier = std::env::temp_dir().join(format!("visura-essai-{nom}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dossier);
    fs::create_dir_all(&dossier).expect("dossier d'essai");
    dossier
}

/// Une texture unie, copiée comme au clic.
fn copie((device, queue): &(wgpu::Device, wgpu::Queue), format: wgpu::TextureFormat) -> Copie {
    let size = wgpu::Extent3d {
        width: 128,
        height: 72,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("essai"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let pixels = [10, 20, 30, 255].repeat((size.width * size.height) as usize);
    let lignes = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(4 * size.width),
        rows_per_image: None,
    };
    queue.write_texture(texture.as_image_copy(), &pixels, lignes, size);
    copier(device, queue, &texture).expect("copie")
}

#[test]
fn le_fil_de_fond_ecrit_trois_png_aux_bonnes_tailles_et_couleurs() {
    let Some(peripherique) = peripherique() else {
        println!("aucun adaptateur graphique : essai de rendu non exécuté");
        return;
    };
    let dossier = dossier_d_essai("export-complet");
    let formats = [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
    ];
    let copies = formats.map(|format| copie(&peripherique, format));
    let description = Description {
        origine: Origine::default(),
        nom: "D1".to_owned(),
    };
    let images = ImagesChoisies::default();
    assert_eq!(exporter(copies, &description, images, &dossier), Ok(3));
    let lue = |nom: &str| {
        let image = image::open(dossier.join(nom)).expect("PNG").to_rgb8();
        (image.width(), image.height(), image.get_pixel(64, 20).0)
    };
    assert_eq!(lue("D1-avant.png"), (128, 72, [10, 20, 30]));
    // Les octets écrits en tête d'une texture BGRA sont le bleu
    assert_eq!(lue("D1-apres.png"), (128, 72, [30, 20, 10]));
    assert_eq!(lue("D1-avant-apres.png").0, 257);
    fs::remove_dir_all(&dossier).expect("retrait");
}

#[test]
fn les_fichiers_d_une_vue_partagent_leur_numero_et_ne_remplacent_rien() {
    let dossier = dossier_d_essai("export");
    let image = Image {
        largeur: 2,
        hauteur: 2,
        rgba: vec![255; 16],
    };
    ecrire(&dossier, "D1", [Some(&image); 3]).expect("écriture");
    assert!(dossier.join("D1-avant.png").exists());
    assert!(dossier.join("D1-avant-apres.png").exists());
    // Un seul des trois pris suffit à changer de rang
    fs::remove_file(dossier.join("D1-avant.png")).expect("retrait");
    assert_eq!(
        noms_libres(&dossier, "D1"),
        ["D1_2-avant.png", "D1_2-apres.png", "D1_2-avant-apres.png"]
    );
    // Seule l'image voulue est écrite
    ecrire(&dossier, "D2", [None, Some(&image), None]).expect("écriture");
    assert!(dossier.join("D2-apres.png").exists() && !dossier.join("D2-avant.png").exists());
    let absent = dossier.join("absent");
    let erreur = ecrire(&absent, "D1", [Some(&image); 3]).unwrap_err();
    assert!(erreur.contains("impossible"), "{erreur}");
    fs::remove_dir_all(&dossier).expect("retrait");
}

#[test]
fn un_panneau_au_carrefour_s_enregistre_sans_bord_de_route() {
    let (mut simulation, photo) = crate::simulation::essais::sans_bord();
    assert!(simulation.vues_cochees().is_empty());
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    assert!(matches!(
        simulation.objets()[0].objet,
        Objet::Panneau(panneau) if panneau.carrefour.is_some()
    ));
    assert_eq!(simulation.vues_a_enregistrer()[0].raison, None);
    assert_eq!(simulation.vues_cochees().len(), 1);
    assert!(simulation.simulation_complete(&photo.id, None).is_some());
    // Masqué, il n'y a plus rien à montrer
    simulation.basculer_la_visibilite(0);
    assert!(simulation.vues_cochees().is_empty());
}
