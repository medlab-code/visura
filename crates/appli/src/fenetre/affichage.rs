// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages d'affichage : plein écran, place de la carte et de la photo, partage de la fenêtre, fenêtre de la carte
//! détachée. Tous sont gardés d'une séance à l'autre, sauf le plein écran.

use eframe::Storage;
use eframe::egui::{Context, ViewportCommand};

use crate::carte::fenetre_carte::{CLE_FORMAT, FenetreCarte, Format};
use crate::fenetre::disposition::{CLE_DISPOSITION, Disposition};
use crate::fenetre::partage::{CLE_PARTAGE, Partage};

pub struct Affichage {
    /// La photo occupe toute la fenêtre : ni carte, ni barre flottante.
    plein_ecran: bool,
    /// Fermeture demandée en plein écran : Visura repasse d'abord en fenêtre, puis se ferme.
    fermer_hors_plein_ecran: bool,
    /// Place de la carte et de la photo.
    pub disposition: Disposition,
    pub partage: Partage,
    pub fenetre_carte: FenetreCarte,
}

impl Affichage {
    /// Réglages de la séance précédente ; ceux qui manquent ou sont illisibles prennent leur valeur par défaut.
    pub fn lire(stockage: Option<&dyn Storage>) -> Self {
        let texte = |cle| stockage.and_then(|stockage| stockage.get_string(cle));
        let format = texte(CLE_FORMAT).and_then(|texte| Format::lire(&texte));
        Self {
            plein_ecran: false,
            fermer_hors_plein_ecran: false,
            disposition: texte(CLE_DISPOSITION)
                .map_or(Disposition::default(), |t| Disposition::depuis_chaine(&t)),
            partage: texte(CLE_PARTAGE)
                .and_then(|texte| Partage::lire(&texte))
                .unwrap_or_default(),
            fenetre_carte: FenetreCarte::new(format.unwrap_or_default()),
        }
    }

    pub fn enregistrer(&self, stockage: &mut dyn Storage) {
        stockage.set_string(CLE_DISPOSITION, self.disposition.en_chaine().to_owned());
        stockage.set_string(CLE_PARTAGE, self.partage.texte());
        stockage.set_string(CLE_FORMAT, self.fenetre_carte.format.texte());
    }

    pub fn plein_ecran(&self) -> bool {
        self.plein_ecran
    }

    /// La carte est dans sa propre fenêtre.
    pub fn carte_detachee(&self) -> bool {
        self.disposition == Disposition::Detachee
    }

    /// Le plein écran cache la carte ; détachée, elle reste visible dans sa fenêtre.
    pub fn carte_masquee(&self) -> bool {
        self.plein_ecran && !self.carte_detachee()
    }

    /// La carte est en grand et la photo dans la colonne ; jamais en plein écran, réservé à la photo.
    pub fn vues_echangees(&self) -> bool {
        !self.plein_ecran && self.disposition == Disposition::Echangee
    }

    pub fn basculer_le_plein_ecran(&mut self, contexte: &Context) {
        self.plein_ecran = !self.plein_ecran;
        contexte.send_viewport_cmd(ViewportCommand::Fullscreen(self.plein_ecran));
    }

    /// Suit l'état réel de la fenêtre (plein écran rouvert par eframe, ou quitté par le gestionnaire de fenêtres). Une
    /// fermeture en plein écran (Alt+F4) repasse d'abord en fenêtre : eframe retient l'état de la fenêtre à la
    /// fermeture, et Visura se rouvre ainsi en fenêtre, avec sa barre de titre.
    pub fn suivre_la_fenetre(&mut self, contexte: &Context) {
        let (reel, fermeture) =
            contexte.input(|i| (i.viewport().fullscreen, i.viewport().close_requested()));
        if let Some(reel) = reel {
            self.plein_ecran = reel;
        }
        if fermeture && reel == Some(true) {
            contexte.send_viewport_cmd(ViewportCommand::CancelClose);
            contexte.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            self.fermer_hors_plein_ecran = true;
        } else if self.fermer_hors_plein_ecran && reel != Some(true) {
            contexte.send_viewport_cmd(ViewportCommand::Close);
        } else if self.fermer_hors_plein_ecran {
            contexte.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use eframe::egui::{RawInput, ViewportEvent, ViewportId, ViewportInfo};

    use super::*;

    #[derive(Default)]
    struct Memoire(HashMap<String, String>);

    impl Storage for Memoire {
        fn get_string(&self, cle: &str) -> Option<String> {
            self.0.get(cle).cloned()
        }

        fn set_string(&mut self, cle: &str, valeur: String) {
            self.0.insert(cle.to_owned(), valeur);
        }

        fn remove_string(&mut self, cle: &str) {
            self.0.remove(cle);
        }

        fn flush(&mut self) {}
    }

    /// Une image où la fenêtre est dans cet état ; rend les ordres donnés à la fenêtre.
    fn image(
        affichage: &mut Affichage,
        plein_ecran: Option<bool>,
        fermeture: bool,
    ) -> Vec<ViewportCommand> {
        let fenetre = ViewportInfo {
            fullscreen: plein_ecran,
            events: fermeture
                .then_some(ViewportEvent::Close)
                .into_iter()
                .collect(),
            ..ViewportInfo::default()
        };
        let entree = RawInput {
            viewports: [(ViewportId::ROOT, fenetre)].into_iter().collect(),
            ..RawInput::default()
        };
        let mut sortie =
            Context::default().run_ui(entree, |ui| affichage.suivre_la_fenetre(ui.ctx()));
        sortie.textures_delta.clear();
        let mut ordres = sortie.viewport_output[&ViewportId::ROOT].commands.clone();
        // Donné par egui à la première image de tout contexte.
        ordres.retain(|ordre| !matches!(ordre, ViewportCommand::SetTheme(_)));
        ordres
    }

    #[test]
    fn les_reglages_enregistres_sont_relus() {
        let mut stockage = Memoire::default();
        stockage.set_string(CLE_DISPOSITION, "echangee".to_owned());
        stockage.set_string(CLE_PARTAGE, "0.300 0.400".to_owned());
        stockage.set_string(CLE_FORMAT, "1280 900 1".to_owned());
        let mut copie = Memoire::default();
        Affichage::lire(Some(&stockage)).enregistrer(&mut copie);
        assert_eq!(copie.0, stockage.0);
    }

    #[test]
    fn sans_reglage_lisible_l_affichage_est_celui_par_defaut() {
        let mut illisible = Memoire::default();
        for cle in [CLE_DISPOSITION, CLE_PARTAGE, CLE_FORMAT] {
            illisible.set_string(cle, "?".to_owned());
        }
        for stockage in [None, Some(&illisible as &dyn Storage)] {
            let affichage = Affichage::lire(stockage);
            assert_eq!(affichage.disposition, Disposition::Normale);
            assert_eq!(affichage.partage, Partage::default());
            assert_eq!(affichage.fenetre_carte.format, Format::default());
            assert!(!affichage.plein_ecran());
        }
    }

    #[test]
    fn le_plein_ecran_cache_la_carte_sauf_detachee() {
        let mut affichage = Affichage::lire(None);
        for (plein_ecran, disposition, masquee, echangees) in [
            (false, Disposition::Normale, false, false),
            (false, Disposition::Echangee, false, true),
            (false, Disposition::Detachee, false, false),
            (true, Disposition::Normale, true, false),
            (true, Disposition::Echangee, true, false),
            (true, Disposition::Detachee, false, false),
        ] {
            affichage.plein_ecran = plein_ecran;
            affichage.disposition = disposition;
            let cas = format!("{plein_ecran} {disposition:?}");
            assert_eq!(affichage.carte_masquee(), masquee, "{cas}");
            assert_eq!(affichage.vues_echangees(), echangees, "{cas}");
        }
    }

    #[test]
    fn fermer_en_plein_ecran_repasse_d_abord_en_fenetre() {
        let mut affichage = Affichage::lire(None);
        assert!(image(&mut affichage, Some(true), false).is_empty());
        assert!(affichage.plein_ecran());
        assert_eq!(
            image(&mut affichage, Some(true), true),
            [
                ViewportCommand::CancelClose,
                ViewportCommand::Fullscreen(false)
            ]
        );
        assert!(image(&mut affichage, Some(true), false).is_empty());
        assert_eq!(
            image(&mut affichage, Some(false), false),
            [ViewportCommand::Close]
        );
        assert!(!affichage.plein_ecran());
    }

    #[test]
    fn fermer_en_fenetre_n_est_pas_retarde() {
        let mut affichage = Affichage::lire(None);
        assert!(image(&mut affichage, Some(false), true).is_empty());
        assert!(image(&mut affichage, None, false).is_empty());
    }
}
