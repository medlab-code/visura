// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Polices Inter intégrées et mesure/césure de textes pour les exports PNG et PDF.

use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use interface::theme::{INTER_GRAS, INTER_NORMAL};

use crate::profil::scene::Police;

/// Paire de polices Inter (normale et grasse) chargée sans allocation.
#[derive(Clone)]
pub struct Polices {
    pub normal: FontRef<'static>,
    pub gras: FontRef<'static>,
}

impl Polices {
    pub fn charger() -> Result<&'static Self, String> {
        static CACHE: OnceLock<Result<Polices, String>> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                let normal = FontRef::try_from_slice(INTER_NORMAL)
                    .map_err(|e| format!("police normale : {e}"))?;
                let gras = FontRef::try_from_slice(INTER_GRAS)
                    .map_err(|e| format!("police grasse : {e}"))?;
                Ok(Self { normal, gras })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn font(&self, gras: bool) -> &FontRef<'static> {
        if gras { &self.gras } else { &self.normal }
    }

    /// Échelle `ab_glyph` correspondant au corps typographique `taille` en points (1/72 pouce).
    /// `pt_to_px_scale` convertit des points en pixels à 96 DPI (× 96/72) : le facteur 0,75 garde l'échelle 1:1.
    pub fn echelle(&self, taille: f32, gras: bool) -> PxScale {
        let font = self.font(gras);
        font.pt_to_px_scale(taille * 0.75)
            .unwrap_or_else(|| PxScale::from(taille))
    }

    /// Largeur d'un texte en points/pixels logiques à la taille donnée.
    pub fn largeur(&self, texte: &str, taille: f32, gras: bool) -> f32 {
        let font = self.font(gras);
        let scaled = font.as_scaled(self.echelle(taille, gras));
        let mut total = 0.0_f32;
        let mut precedent = None;
        for c in texte.chars() {
            let gid = scaled.glyph_id(c);
            if let Some(prev) = precedent {
                total += scaled.kern(prev, gid);
            }
            total += scaled.h_advance(gid);
            precedent = Some(gid);
        }
        total
    }

    pub fn mesurer(&self, texte: &str, police: Police) -> f32 {
        self.largeur(texte, police.taille, police.grasse)
    }
}

/// Morceau de texte stylé (mot ou espace) avant césure.
#[derive(Clone, Debug)]
pub struct Morceau<C> {
    pub texte: String,
    pub gras: bool,
    pub couleur: C,
}

/// Morceau placé sur une ligne, à l'abscisse `x` relative au début de la ligne.
#[derive(Clone, Debug)]
pub struct MorceauPlace<C> {
    pub texte: String,
    pub gras: bool,
    pub couleur: C,
    pub x: f32,
}

/// Découpe une suite de morceaux en lignes tenant dans `largeur_max`, mot à mot (en préservant les espaces internes
/// et en ignorant les espaces en début de ligne), puis fusionne les morceaux consécutifs de même style sur chaque ligne.
pub fn couper_en_lignes<C: Clone + PartialEq>(
    morceaux: &[Morceau<C>],
    largeur_max: f32,
    mesurer: impl Fn(&str, bool) -> f32,
) -> Vec<Vec<MorceauPlace<C>>> {
    let mut lignes: Vec<Vec<MorceauPlace<C>>> = vec![Vec::new()];
    let mut x = 0.0_f32;

    for morceau in morceaux {
        for mot in decouper_mots_et_espaces(&morceau.texte) {
            let est_blanc = mot.trim().is_empty();
            if est_blanc && x == 0.0 {
                continue;
            }
            let w = mesurer(mot, morceau.gras);
            if !est_blanc && x > 0.0 && x + w > largeur_max {
                lignes.push(Vec::new());
                x = 0.0;
            }
            let ligne = lignes.last_mut().expect("au moins une ligne");
            if let Some(precedent) = ligne.last_mut()
                && precedent.gras == morceau.gras
                && precedent.couleur == morceau.couleur
            {
                precedent.texte.push_str(mot);
            } else {
                ligne.push(MorceauPlace {
                    texte: mot.to_owned(),
                    gras: morceau.gras,
                    couleur: morceau.couleur.clone(),
                    x,
                });
            }
            x += w;
        }
    }
    lignes
}

/// Découpe une chaîne en alternant segments non-espaces et segments d'espaces (l'espace devant `:`, `;`, `%`, `?`,
/// `!` ou `»` reste collé au mot précédent pour respecter la typographie française).
fn decouper_mots_et_espaces(texte: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut debut = 0;
    let mut en_espace: Option<bool> = None;
    for (idx, c) in texte.char_indices() {
        let insecable = c == ' '
            && matches!(
                texte[idx..].trim_start_matches(' ').chars().next(),
                Some(':' | ';' | '%' | '?' | '!' | '»')
            );
        let espace = c == ' ' && !insecable;
        match en_espace {
            Some(prev) if prev != espace => {
                parts.push(&texte[debut..idx]);
                debut = idx;
                en_espace = Some(espace);
            }
            None => en_espace = Some(espace),
            _ => {}
        }
    }
    if debut < texte.len() {
        parts.push(&texte[debut..]);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_echelle_suit_le_corps_truetype_et_les_morceaux_de_meme_style_fusionnent() {
        let polices = Polices::charger().expect("polices");
        let w = polices.largeur("Photo Panoramax", 12.0, false);
        assert!(w > 85.0 && w < 120.0, "largeur inattendue : {w}");

        let morceaux = vec![
            Morceau {
                texte: "Titre : ".to_owned(),
                gras: true,
                couleur: 1_u8,
            },
            Morceau {
                texte: "un deux trois".to_owned(),
                gras: false,
                couleur: 1_u8,
            },
        ];
        let lignes = couper_en_lignes(&morceaux, 500.0, |t, g| polices.largeur(t, 12.0, g));
        assert_eq!(lignes.len(), 1);
        assert_eq!(lignes[0].len(), 2);
        assert_eq!(lignes[0][0].texte, "Titre : ");
        assert_eq!(lignes[0][1].texte, "un deux trois");
    }
}
