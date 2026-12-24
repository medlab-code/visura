// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Place de la carte et de la photo, et les boutons de la carte qui les échangent ou détachent la carte.

use eframe::egui::Ui;

use crate::carte::barre_outils_carte::bouton_de_barre;
use crate::icones::Icone;

/// Clé de la disposition dans le stockage de l'application (voir [`Disposition::en_chaine`]).
pub const CLE_DISPOSITION: &str = "disposition";

/// Où sont la carte et la photo ; la boîte d'informations reste en bas de la colonne de droite.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Disposition {
    /// Photo en grand, carte dans la colonne.
    #[default]
    Normale,
    /// Carte en grand, photo dans la colonne.
    Echangee,
    /// Photo en grand, carte dans sa propre fenêtre.
    Detachee,
}

impl Disposition {
    /// Dispositions retrouvées à l'ouverture.
    const RETENUES: [Self; 2] = [Self::Normale, Self::Echangee];

    /// Disposition où la carte et la photo ont changé de place (sans effet sur une carte détachée).
    pub fn echangee(self) -> Self {
        match self {
            Self::Normale => Self::Echangee,
            Self::Echangee => Self::Normale,
            Self::Detachee => Self::Detachee,
        }
    }

    /// Détache la carte, ou la remet au-dessus du panneau si elle l'est déjà.
    pub fn detachee(self) -> Self {
        match self {
            Self::Detachee => Self::Normale,
            Self::Normale | Self::Echangee => Self::Detachee,
        }
    }

    /// Texte à retenir. Visura s'ouvre toujours en fenêtre unique : une carte détachée est retenue comme normale.
    pub fn en_chaine(self) -> &'static str {
        match self {
            Self::Normale | Self::Detachee => "normale",
            Self::Echangee => "echangee",
        }
    }

    /// Disposition normale pour une valeur inconnue.
    pub fn depuis_chaine(chaine: &str) -> Self {
        Self::RETENUES
            .into_iter()
            .find(|disposition| disposition.en_chaine() == chaine)
            .unwrap_or_default()
    }
}

/// Bouton « échanger la carte et la photo », allumé quand elles le sont ; vrai s'il vient d'être cliqué.
pub fn bouton_echange(ui: &mut Ui, disposition: Disposition) -> bool {
    let echangee = disposition == Disposition::Echangee;
    let aide = if echangee {
        "Remettre la carte au-dessus du panneau et la photo en grand"
    } else {
        "Échanger la carte et la photo (place et taille)"
    };
    ui.add_enabled_ui(disposition != Disposition::Detachee, |ui| {
        bouton_de_barre(ui, Icone::Echanger, None, echangee, aide)
    })
    .inner
    .on_disabled_hover_text("La carte est déjà dans sa propre fenêtre")
    .clicked()
}

/// Bouton « détacher la carte », allumé quand elle l'est ; vrai s'il vient d'être cliqué.
pub fn bouton_detacher(ui: &mut Ui, disposition: Disposition) -> bool {
    let detachee = disposition == Disposition::Detachee;
    let aide = if detachee {
        "Remettre la carte dans la fenêtre principale"
    } else {
        "Détacher la carte dans une fenêtre à part (second écran)"
    };
    bouton_de_barre(ui, Icone::Detacher, None, detachee, aide).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echanger_deux_fois_remet_la_carte_a_sa_place() {
        let normale = Disposition::default();
        assert_eq!(normale.echangee(), Disposition::Echangee);
        assert_eq!(normale.echangee().echangee(), normale);
    }

    #[test]
    fn la_carte_detachee_revient_au_dessus_du_panneau() {
        for depart in [Disposition::Normale, Disposition::Echangee] {
            let detachee = depart.detachee();
            assert_eq!(detachee, Disposition::Detachee);
            assert_eq!(detachee.echangee(), detachee, "rien à échanger");
            assert_eq!(detachee.detachee(), Disposition::Normale);
        }
    }

    #[test]
    fn la_disposition_est_relue_et_une_valeur_inconnue_est_normale() {
        for disposition in Disposition::RETENUES {
            assert_eq!(
                Disposition::depuis_chaine(disposition.en_chaine()),
                disposition
            );
        }
        assert_eq!(Disposition::depuis_chaine("?"), Disposition::Normale);
    }

    #[test]
    fn visura_ne_se_rouvre_jamais_avec_la_carte_detachee() {
        // « detachee » : valeur écrite par les versions précédentes.
        for texte in [Disposition::Detachee.en_chaine(), "detachee"] {
            assert_eq!(Disposition::depuis_chaine(texte), Disposition::Normale);
        }
    }
}
