// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Icônes de l'interface : tracés de 24 unités de côté, au même trait et à la même taille partout.

use eframe::egui::{Color32, Image, Rect, Sense, Ui, Vec2};

/// Côté d'une icône, en points.
pub const COTE: f32 = 18.0;

/// Adresse (clé de la texture gardée par egui) et SVG d'une icône, d'après son nom et son tracé. Blanche : la couleur
/// est donnée au dessin.
macro_rules! icone {
    ($nom:literal, $trace:literal) => {
        (
            concat!("bytes://icone_", $nom, ".svg"),
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" "#,
                r#"stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
                $trace,
                "</svg>"
            ),
        )
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icone {
    Informations,
    Mesures,
    Photo,
    Sig,
    Favoris,
    Dessus,
    Filtres,
    Services,
    Lieu,
    Pont,
    Cache,
    Hauteur,
    Largeur,
    Surface,
    Copier,
    /// Coche : la copie est faite.
    Copie,
    Supprimer,
    Croix,
    Recherche,
    Crayon,
    Poignee,
    Exporter,
    Importer,
    Oeil,
    OeilFerme,
    Enregistrer,
    Pdf,
    Remettre,
    Precedent,
    Suivant,
    Annuler,
    Refaire,
    Profil,
    /// Vue du dessus, dans la barre de la photo.
    Faucon,
    /// Véhicule vu de dessus, dans la barre de la photo : visible.
    Vehicule,
    /// Le même, barré : masqué.
    VehiculeMasque,
    Luminosite,
    PleinEcran,
    QuitterPleinEcran,
    Echanger,
    Detacher,
    Recentrer,
    Menu,
    Deplier,
    Replier,
    /// Outils de la simulation : retouches puis ajouts.
    Gomme,
    Oter,
    Devant,
    Bande,
    Panneau,
    LigneAuSol,
    MarqueAuSol,
    Revetement,
}

impl Icone {
    pub fn source(self) -> (&'static str, &'static str) {
        match self {
            Self::Informations => icone!(
                "informations",
                r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 7.8v.1"/>"#
            ),
            Self::Mesures => icone!(
                "mesures",
                r#"<path d="M3 17 17 3l4 4L7 21zM8 12l2 2M11.5 8.5l2 2M15 5l2 2"/>"#
            ),
            Self::Photo => icone!(
                "photo",
                r#"<path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/>"#
            ),
            Self::Sig => icone!(
                "sig",
                r#"<path d="M12 3 3 8l9 5 9-5zM3 12.5l9 5 9-5M3 17l9 5 9-5"/>"#
            ),
            Self::Favoris => icone!(
                "favoris",
                r#"<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z"/>"#
            ),
            Self::Dessus => icone!(
                "dessus",
                r#"<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M9.5 4 8 20M14.5 4 16 20M12 7v2M12 12v2M12 17v1"/>"#
            ),
            Self::Filtres => icone!("filtres", r#"<path d="M4 5h16l-6 7.5V19l-4 1.5v-8z"/>"#),
            Self::Services => icone!("services", r#"<path d="M3 12h4l3-7 4 14 3-7h4"/>"#),
            Self::Lieu => icone!(
                "lieu",
                r#"<path d="M12 21s-6-5.5-6-11a6 6 0 0 1 12 0c0 5.5-6 11-6 11z"/><circle cx="12" cy="10" r="2.2"/>"#
            ),
            Self::Pont => icone!(
                "pont",
                r#"<path d="M2 9h20M4 9v10M20 9v10M4 19c0-9 16-9 16 0M6 9V6M12 9V6M18 9V6"/>"#
            ),
            Self::Cache => icone!(
                "cache",
                r#"<ellipse cx="12" cy="6" rx="7" ry="3"/><path d="M5 6v12c0 1.7 3 3 7 3s7-1.3 7-3V6M5 12c0 1.7 3 3 7 3s7-1.3 7-3"/>"#
            ),
            Self::Hauteur => icone!(
                "hauteur",
                r#"<path d="M12 3v18M8 7l4-4 4 4M8 17l4 4 4-4"/>"#
            ),
            Self::Largeur => icone!(
                "largeur",
                r#"<path d="M3 12h18M7 8l-4 4 4 4M17 8l4 4-4 4"/>"#
            ),
            Self::Surface => icone!("surface", r#"<path d="M5 8 14 4l6 7-4 8H7z"/>"#),
            Self::Copier => icone!(
                "copier",
                r#"<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/>"#
            ),
            Self::Copie => icone!("copie", r#"<path d="m5 12.5 4.5 4.5L19 7.5"/>"#),
            Self::Supprimer => icone!(
                "supprimer",
                r#"<path d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"/>"#
            ),
            Self::Recherche => icone!(
                "recherche",
                r#"<circle cx="10.5" cy="10.5" r="6"/><path d="m15 15 5 5"/>"#
            ),
            Self::Croix => icone!("croix", r#"<path d="M7 7l10 10M17 7 7 17"/>"#),
            Self::Crayon => icone!("crayon", r#"<path d="M4 20l1-4L16 5l3 3L8 19zM14 7l3 3"/>"#),
            Self::Poignee => icone!(
                "poignee",
                r#"<path d="M9 6v.1M9 12v.1M9 18v.1M15 6v.1M15 12v.1M15 18v.1" stroke-width="2.6"/>"#
            ),
            Self::Exporter => icone!("exporter", r#"<path d="M12 4v11M7 10l5 5 5-5M5 20h14"/>"#),
            Self::Importer => icone!("importer", r#"<path d="M12 15V4M7 9l5-5 5 5M5 20h14"/>"#),
            Self::Oeil => icone!(
                "oeil",
                r#"<path d="M2 12s4-6.5 10-6.5S22 12 22 12s-4 6.5-10 6.5S2 12 2 12z"/><circle cx="12" cy="12" r="2.8"/>"#
            ),
            Self::OeilFerme => icone!(
                "oeil_ferme",
                r#"<path d="M3 10c2 3 5 5 9 5s7-2 9-5M6 14l-1.5 2.5M12 15v3M18 14l1.5 2.5"/>"#
            ),
            Self::Enregistrer => icone!(
                "enregistrer",
                r#"<path d="M5 4h11l3 3v13H5zM8 4v5h7V4M8 20v-6h8v6"/>"#
            ),
            Self::Pdf => icone!(
                "pdf",
                r#"<path d="M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 16h6"/>"#
            ),
            Self::Remettre => icone!("remettre", r#"<path d="M4 5v5h5M4.5 10a8 8 0 1 1-.5 4"/>"#),
            Self::Precedent => icone!("precedent", r#"<path d="m15 6-6 6 6 6"/>"#),
            Self::Suivant => icone!("suivant", r#"<path d="m9 6 6 6-6 6"/>"#),
            Self::Annuler => icone!(
                "annuler",
                r#"<path d="M8 5 4 9l4 4M4 9h10a5 5 0 0 1 0 10h-3"/>"#
            ),
            Self::Refaire => icone!(
                "refaire",
                r#"<path d="m16 5 4 4-4 4M20 9H10a5 5 0 0 0 0 10h3"/>"#
            ),
            Self::Profil => icone!("profil", r#"<path d="M2 12h9l2.5 6h2l6-13"/>"#),
            Self::Faucon => icone!(
                "faucon",
                r#"<path transform="rotate(45 12 12) translate(0 .6)" fill="white" stroke="none" d="M12 3.2c1 0 1.6.9 1.6 2.2 0 1 .5 1.6 1.5 2C18.5 8.8 21 11.2 22.7 15.5c-2.9-2.6-5.6-3.4-8.7-3.1l-.7 3.6 1.9 4.6L12 19.3l-3.2 1.3L10.7 16l-.7-3.6c-3.1-.3-5.8.5-8.7 3.1C3 11.2 5.5 8.8 8.9 7.4c1-.4 1.5-1 1.5-2 0-1.3.6-2.2 1.6-2.2z"/>"#
            ),
            Self::Vehicule => icone!(
                "vehicule",
                r#"<path d="M7 7a4 4 0 0 1 4-4h2a4 4 0 0 1 4 4v11a3 3 0 0 1-3 3h-4a3 3 0 0 1-3-3zM7.2 11c3-1.5 6.6-1.5 9.6 0M10 17.3h4M7 8.3l-2.2 1M17 8.3l2.2 1"/>"#
            ),
            Self::VehiculeMasque => icone!(
                "vehicule_masque",
                r#"<path d="M7 7a4 4 0 0 1 4-4h2a4 4 0 0 1 4 4v11a3 3 0 0 1-3 3h-4a3 3 0 0 1-3-3zM7.2 11c3-1.5 6.6-1.5 9.6 0M7 8.3l-2.2 1M17 8.3l2.2 1M3.8 20.6 20.2 4.2"/>"#
            ),
            Self::Luminosite => icone!(
                "luminosite",
                r#"<circle cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4"/>"#
            ),
            Self::PleinEcran => icone!(
                "plein_ecran",
                r#"<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>"#
            ),
            Self::QuitterPleinEcran => icone!(
                "quitter_plein_ecran",
                r#"<path d="M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5"/>"#
            ),
            Self::Echanger => icone!(
                "echanger",
                r#"<path d="M4 8h15M15 4l4 4-4 4M20 16H5M9 12l-4 4 4 4"/>"#
            ),
            Self::Detacher => icone!(
                "detacher",
                r#"<path d="M11 6H5v13h13v-6M11 13l9-9M14 4h6v6"/>"#
            ),
            Self::Recentrer => icone!(
                "recentrer",
                r#"<circle cx="12" cy="12" r="5"/><path d="M12 2v4M12 18v4M2 12h4M18 12h4"/>"#
            ),
            Self::Menu => icone!("menu", r#"<path d="M4 7h16M4 12h16M4 17h16"/>"#),
            Self::Deplier => icone!("deplier", r#"<path d="m6 15 6-6 6 6"/>"#),
            Self::Replier => icone!("replier", r#"<path d="m6 9 6 6 6-6"/>"#),
            Self::Gomme => icone!(
                "gomme",
                r#"<path d="M5 15 14 6l5 5-8 8H9zM10 10l5 5M11 19h9"/>"#
            ),
            Self::Oter => icone!(
                "oter",
                r#"<path stroke-dasharray="3 3" d="M12 3 21 9.5 17.500 20h-11L3 9.5z"/>"#
            ),
            Self::Devant => icone!(
                "devant",
                r#"<path stroke-dasharray="2.5 2.500" d="M4 4h11v11H4z"/><path d="M9 9h11v11H9z"/>"#
            ),
            Self::Bande => icone!("bande", r#"<path d="M9 3 3 21M15 3l6 18M15.5 14l1.5 6"/>"#),
            Self::Panneau => icone!("panneau", r#"<path d="M5 3h14v11H5zM12 14v7"/>"#),
            Self::LigneAuSol => icone!(
                "ligne_au_sol",
                r#"<path d="M8 3 3 21M16 3l5 18M12 4v3M12 10.500v4M12 17.500V21"/>"#
            ),
            Self::MarqueAuSol => {
                icone!("marque_au_sol", r#"<path d="M12 21V4M6 10l6-7 6 7"/>"#)
            }
            Self::Revetement => icone!(
                "revetement",
                r#"<path d="M7 3 2 21h20L17 3zM13 3l2 18M17 9l-3 3M19 15l-4.500 4.500"/>"#
            ),
        }
    }

    /// Dessine l'icône au centre de `zone`.
    pub fn dessiner(self, ui: &Ui, zone: Rect, couleur: Color32) {
        self.dessiner_a_la_taille(ui, zone, couleur, COTE);
    }

    /// [`Self::dessiner`], avec un côté de `cote` points.
    pub fn dessiner_a_la_taille(self, ui: &Ui, zone: Rect, couleur: Color32, cote: f32) {
        let (adresse, svg) = self.source();
        Image::from_bytes(adresse, svg.as_bytes())
            .tint(couleur)
            .paint_at(ui, Rect::from_center_size(zone.center(), Vec2::splat(cote)));
    }

    /// Ajoute l'icône à la suite des éléments de `ui`.
    pub fn afficher(self, ui: &mut Ui, couleur: Color32) {
        let (zone, _) = ui.allocate_exact_size(Vec2::splat(COTE), Sense::hover());
        self.dessiner(ui, zone, couleur);
    }
}
