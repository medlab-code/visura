// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Dessus » : interrupteur de la vue du dessus, ses réglages, ce que vaut le calcul et l'export.

use coeur::dessus::pose::{REGLETTE_MAX, REGLETTE_MIN, REGLETTE_PAS};
use eframe::egui::{Button, Event, Label, Slider, Ui, Vec2};
use interface::theme::{self, nombre_signe};
use services::panoramax::Photo;

use crate::boite::boite_infos::{ReponseBoite, texte_grise};
use crate::boite::fiche::{
    ESPACE_FICHES, Ligne, bouton_icone_ou_raison, fiche, interrupteur, intertitre, lignes,
    reglage_au_libelle_de, repliable, voyant,
};
use crate::dessus::export_dessus::ExportDessus;
use crate::dessus::reglage_dessus::{crans_de_molette, regler_par_crans};
use crate::dessus::vue_dessus::{self, Bilan, Lignes, TEXTURE_HAUTE_RESOLUTION, VueDuDessus};
use crate::icones::Icone;
use crate::mesures::preparation::Preparations;
use crate::photo::PhotoOuverte;

/// Titre des détails repliés.
pub const DETAILS: &str = "Détails du calcul";

pub fn onglet_dessus(
    ui: &mut Ui,
    (dessus, export): (&mut VueDuDessus, &mut ExportDessus),
    preparations: &Preparations,
    photo: Option<&PhotoOuverte>,
    limite_texture: u32,
) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    let mut reponse = ReponseBoite::default();
    let possible = photo.is_some_and(vue_dessus::possible);
    fiche(ui, |ui| {
        reponse.basculer_dessus = allumer(ui, dessus.allumee, possible);
        if dessus.allumee {
            if !possible {
                texte_grise(ui, "Aucune photo à 360° munie de son cap.");
            }
            ui.separator();
            let sur_un_pont = photo.is_some_and(|p| preparations.sur_un_pont(&p.fiche.id));
            options_du_dessus(ui, dessus, sur_un_pont, limite_texture);
        } else {
            texte_grise(
                ui,
                "Le sol autour de la photo, vu d'en haut et posé sur la carte.",
            );
        }
    });
    if !dessus.allumee {
        return reponse;
    }
    if let Some(photo) = photo {
        if let Some(calcul) = dessus.lignes(preparations, &photo.fiche) {
            fiche(ui, |ui| ce_que_vaut_le_calcul(ui, calcul));
        }
        reglettes(ui, dessus, &photo.fiche);
    }
    bouton_export(ui, export, dessus.sur_la_carte().is_some());
    reponse
}

/// Interrupteur de la vue ; vrai s'il vient d'être basculé. Allumée, elle peut toujours s'éteindre.
fn allumer(ui: &mut Ui, allumee: bool, possible: bool) -> bool {
    let largeur = ui.available_width();
    let mut choix = allumee;
    ui.add_enabled(
        allumee || possible,
        interrupteur(largeur, &mut choix, "Vue du dessus"),
    )
    .on_disabled_hover_text(
        "La vue du dessus demande une photo à 360° qui a son cap : ouvrez-en une",
    );
    choix != allumee
}

/// Une ligne si tout va bien, sinon une par réserve ; les valeurs du calcul sont repliées.
fn ce_que_vaut_le_calcul(ui: &mut Ui, calcul: Lignes) {
    let (couleur, textes) = match calcul.bilan {
        Bilan::EnCours => (
            theme::COULEUR_VIGILANCE,
            vec!["Calcul en cours…".to_owned()],
        ),
        Bilan::Sur => (
            theme::COULEUR_CONFORT,
            vec!["Photo calée, relief LiDAR HD".to_owned()],
        ),
        Bilan::Reserves(reserves) => (theme::COULEUR_VIGILANCE, reserves),
    };
    for texte in textes {
        ui.horizontal_top(|ui| {
            voyant(ui, couleur);
            ui.add(Label::new(texte).wrap());
        });
    }
    repliable(ui, DETAILS, "", |ui| {
        let calcul = [
            Ligne::new("Terrain", calcul.terrain),
            Ligne::new("Relief", calcul.relief),
            Ligne::new("Hauteur", calcul.hauteur),
            Ligne::new("Inclinaison", calcul.inclinaison),
            Ligne::new("Part du dévers", calcul.part_du_devers),
            Ligne::new("Raccords", calcul.raccords).avec_aide(RACCORDS),
        ];
        lignes(ui, &calcul);
    });
}

/// Ce que montre la vue du dessus.
fn options_du_dessus(
    ui: &mut Ui,
    dessus: &mut VueDuDessus,
    sur_un_pont: bool,
    limite_texture: u32,
) {
    let largeur = ui.available_width();
    vehicule_masque(ui, dessus);
    ui.add(interrupteur(
        largeur,
        &mut dessus.image_complete,
        "Image complète",
    ))
    .on_hover_text("±15 m dans les deux sens, sans la découpe à ±8 m de l'axe de la route");
    ui.add_enabled(
        limite_texture >= TEXTURE_HAUTE_RESOLUTION,
        interrupteur(largeur, &mut dessus.haute_resolution, "Haute résolution"),
    )
    .on_hover_text("4 096 px pour 30 m au lieu de 2 048")
    .on_disabled_hover_text("La carte graphique n'accepte pas les images de 4 096 px");
    // « Sur un pont » impose le sol plat : l'interrupteur est alors allumé et grisé.
    let mut sol_plat = dessus.sol_plat || sur_un_pont;
    let reponse = ui
        .add_enabled(
            !sur_un_pont,
            interrupteur(largeur, &mut sol_plat, "Sol plat"),
        )
        .on_hover_text("Suppose le sol plat, à la hauteur de la caméra, sans lire le LiDAR HD")
        .on_disabled_hover_text(
            "La photo est détectée posée sur un tablier : le sol plat s'impose tant qu'on y reste",
        );
    if reponse.changed() {
        dessus.sol_plat = sol_plat;
    }
}

/// Infobulle du bouton « Exporter en GeoTIFF » quand il peut servir.
const EXPORT_GEOTIFF: &str = "Enregistre la vue affichée sur la carte dans le dossier Images, sous-dossier Visura, comme les captures : GeoTIFF en Lambert 93 (EPSG:2154), à ouvrir dans un SIG comme QGIS";

/// Bouton d'export de la vue affichée sur la carte, grisé sans vue ou pendant un export, et message du dernier export.
fn bouton_export(ui: &mut Ui, export: &mut ExportDessus, vue_sur_la_carte: bool) {
    let raison = export.raison_de_l_interdiction(vue_sur_la_carte);
    let reponse = ui.add_enabled(raison.is_none(), Button::new("Exporter en GeoTIFF"));
    let reponse = match raison {
        Some(raison) => reponse.on_disabled_hover_text(raison),
        None => reponse.on_hover_text(EXPORT_GEOTIFF),
    };
    if reponse.clicked() {
        export.demander();
    }
    if let Some(message) = export.message() {
        ui.add(Label::new(message).wrap());
        if let Some(dossier) = export.dossier() {
            crate::enregistrer_sous::lien_ouvrir_dossier(ui, dossier);
        }
    }
}

/// Infobulle de la ligne « Raccords ».
const RACCORDS: &str = "Les photos voisines servent à lire l'inclinaison du véhicule et à ajuster les raccords entre photos. En cas de refus, la vue garde les positions d'origine.";

/// Infobulle de l'interrupteur « Véhicule masqué » quand il peut servir.
const VEHICULE_MASQUE: &str = "Sur la vue du dessus, le sol que cache le véhicule vient des photos précédente et suivante, à 15 m au plus. Dans la photo, le véhicule se masque indépendamment par le bouton de sa barre d'outils (V)";
/// Pourquoi l'interrupteur « Véhicule masqué » est grisé.
const VEHICULE_MASQUE_GRISE: &str = "Aucune photo voisine ne peut servir : pas de photo précédente ni suivante, ou toutes à plus de 15 m, sans cap ou pas à 360°";

/// Interrupteur « Véhicule masqué », grisé quand aucune voisine ne peut servir, et sa ligne d'état une fois allumé.
fn vehicule_masque(ui: &mut Ui, dessus: &mut VueDuDessus) {
    let possible = dessus.vehicule_masque_possible();
    let largeur = ui.available_width();
    ui.add_enabled(
        possible,
        interrupteur(
            largeur,
            &mut dessus.vehicule_masque,
            "Véhicule masqué (vue du dessus)",
        ),
    )
    .on_hover_text(VEHICULE_MASQUE)
    .on_disabled_hover_text(VEHICULE_MASQUE_GRISE);
    if let Some(ligne) = dessus.ligne_voisines() {
        texte_grise(ui, &ligne);
    }
}

/// Infobulle des réglettes.
const REGLETTES: &str = "Correction à la main, ajoutée à l'inclinaison trouvée (verticales, route ou raccords) et retenue pour toute la séquence";

/// Réglettes de tangage et de roulis, retenues pour la séquence : la vue est refaite à chaque changement.
fn reglettes(ui: &mut Ui, dessus: &mut VueDuDessus, photo: &Photo) {
    let Some(actuel) = dessus.reglage(photo) else {
        return;
    };
    let mut nouveau = actuel;
    intertitre(ui, "Correction à la main");
    fiche(ui, |ui| {
        ligne_de_reglette(ui, "Tangage", &mut nouveau.tangage);
        ligne_de_reglette(ui, "Roulis", &mut nouveau.roulis);
    });
    if nouveau != actuel {
        dessus.regler(photo, nouveau);
        ui.ctx().request_repaint();
    }
}

/// Place de la valeur à droite d'une réglette, « +0,45° ».
const LARGEUR_DEGRES: f32 = 64.0;

/// Place de « Tangage » et de « Roulis ».
const LARGEUR_AXE: f32 = 62.0;

/// Libellé, réglette sur la place restante et remise à zéro, grisée sans correction.
fn ligne_de_reglette(ui: &mut Ui, libelle: &str, valeur: &mut f64) {
    reglage_au_libelle_de(ui, LARGEUR_AXE, libelle, |ui| {
        // Un point de plus : à l'arrondi près, la remise à zéro tient sur la ligne.
        let espaces = 2.0 * ui.spacing().item_spacing.x + 1.0;
        let place = LARGEUR_DEGRES + ui.spacing().interact_size.y + espaces;
        ui.spacing_mut().interact_size.x = LARGEUR_DEGRES;
        ui.spacing_mut().slider_width = (ui.available_width() - place).max(40.0);
        reglette(ui, valeur);
        let sans_correction = (*valeur == 0.0).then_some("Aucune correction sur cet axe");
        let infobulle = "Revenir à l'inclinaison trouvée";
        if bouton_icone_ou_raison(ui, Icone::Remettre, infobulle, sans_correction).clicked() {
            *valeur = 0.0;
        }
    })
    .response
    .on_hover_text(REGLETTES);
}

/// Une réglette de −3 à +3°, au pas de 0,05° ; la molette la change d'un pas par cran sans faire défiler la boîte.
fn reglette(ui: &mut Ui, valeur: &mut f64) {
    let curseur = Slider::new(valeur, REGLETTE_MIN..=REGLETTE_MAX)
        .step_by(REGLETTE_PAS)
        .custom_formatter(|v, _| format!("{}°", nombre_signe(v, 2)))
        .custom_parser(lire_les_degres);
    if !ui.add(curseur).on_hover_text(REGLETTES).hovered() {
        return;
    }
    let crans = prendre_la_molette(ui);
    if crans != 0 {
        *valeur = regler_par_crans(*valeur, crans);
    }
}

/// Crans de molette de cette image, retirés de l'entrée : la réglette survolée les garde, la boîte ne défile pas.
pub fn prendre_la_molette(ui: &Ui) -> i32 {
    ui.input_mut(|entree| {
        let crans = crans_de_molette(&entree.events);
        entree
            .events
            .retain(|evenement| !matches!(evenement, Event::MouseWheel { .. }));
        // Même sans cran : le défilement fluide qui suit un cran ne doit pas faire glisser la boîte.
        entree.smooth_scroll_delta = Vec2::ZERO;
        crans
    })
}

/// Valeur saisie dans une réglette : « −1,25 », « 1.25° » ou « +0,5 ».
fn lire_les_degres(texte: &str) -> Option<f64> {
    texte
        .replace(',', ".")
        .replace('−', "-")
        .trim()
        .trim_end_matches('°')
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_degres_saisis_se_lisent_avec_la_virgule_et_le_signe_moins() {
        assert_eq!(lire_les_degres("−1,25°"), Some(-1.25));
        assert_eq!(lire_les_degres(" +0.5 "), Some(0.5));
        assert_eq!(lire_les_degres("abc"), None);
    }
}
