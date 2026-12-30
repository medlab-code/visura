// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Polices embarquées (`assets/simulation/polices/`) : mise en place des lettres par `harfrust`, contours par `skrifa`.

use std::sync::LazyLock;

use harfrust::{Buffer, Feature, ShapeOptions, ShaperFont};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

/// L1 sur fond clair, L2 sur fond foncé, L4 (italique) claire ou foncée selon le fond.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Police {
    L1,
    L2,
    L4Clair,
    L4Fonce,
}

macro_rules! fichier {
    ($nom:literal) => {
        include_bytes!(concat!("../../../../../assets/simulation/polices/", $nom))
    };
}

struct Fonte {
    contours: FontRef<'static>,
    mise_en_forme: harfrust::Font,
}

impl Fonte {
    fn lire(octets: &'static [u8]) -> Self {
        Self {
            contours: FontRef::new(octets).expect("police embarquée lisible"),
            mise_en_forme: harfrust::Font::new(harfrust::font::Blob::from(octets), 0)
                .expect("police embarquée lisible"),
        }
    }
}

static FONTES: LazyLock<[Fonte; 4]> = LazyLock::new(|| {
    [
        Fonte::lire(fichier!("Typoroute2002-L1_100.ttf")),
        Fonte::lire(fichier!("IISR2002-L2-provisoire.ttf")),
        Fonte::lire(fichier!("IISR2002-L4-clair-provisoire.ttf")),
        Fonte::lire(fichier!("IISR2002-L4-fonce-provisoire.ttf")),
    ]
});

/// Glyphe placé, en unités de police.
#[derive(Clone, Copy, Debug)]
pub struct Lettre {
    pub glyphe: GlyphId,
    pub x: f64,
    pub y: f64,
    pub avance: f64,
}

/// Segment d'un contour, en unités SVG (y vers le bas).
#[derive(Clone, Copy, Debug)]
pub enum Segment {
    Aller([f64; 2]),
    Droite([f64; 2]),
    Quadratique([f64; 2], [f64; 2]),
    Cubique([f64; 2], [f64; 2], [f64; 2]),
    Fermer,
}

impl Police {
    pub fn italique(self) -> bool {
        matches!(self, Self::L4Clair | Self::L4Fonce)
    }

    fn fonte(self) -> &'static Fonte {
        &FONTES[self as usize]
    }

    /// Hauteur de capitale, en unités de police.
    pub fn hauteur_capitale(self) -> f64 {
        self.fonte()
            .contours
            .metrics(Size::unscaled(), LocationRef::default())
            .cap_height
            .map_or(1433.0, f64::from)
    }

    /// Lettres d'un morceau de texte, avec crénage et formes contextuelles, comme `hb-shape`.
    pub fn mettre_en_forme(self, morceau: &str) -> Result<Vec<Lettre>, String> {
        if morceau.is_empty() {
            return Ok(Vec::new());
        }
        let fonte = self.fonte();
        let caracteres = fonte.contours.charmap();
        if let Some(c) = morceau.chars().find(|&c| caracteres.map(c).is_none()) {
            return Err(refus_caractere(c));
        }
        let mut tampon = Buffer::new();
        tampon.push_str(morceau);
        tampon.guess_segment_properties();
        let options = ["+kern", "+calt"].map(|f| f.parse::<Feature>().expect("fonction connue"));
        harfrust::shape(
            &ShaperFont::new(&fonte.mise_en_forme),
            &mut tampon,
            ShapeOptions::new().features(&options),
        )
        .map_err(|e| format!("Texte impossible à composer : {e}."))?;

        let mut x = 0.0;
        tampon
            .glyph_infos()
            .iter()
            .zip(tampon.glyph_positions())
            .map(|(info, place)| {
                if info.glyph_id == 0 {
                    return Err("Caractère non pris en charge par la police.".into());
                }
                let lettre = Lettre {
                    glyphe: GlyphId::new(info.glyph_id),
                    x: x + f64::from(place.x_offset),
                    y: f64::from(place.y_offset),
                    avance: f64::from(place.x_advance),
                };
                x += lettre.avance;
                Ok(lettre)
            })
            .collect()
    }

    /// Glyphe désigné par son nom (`sur_symbol`, `sous_symbol`), placé à l'origine.
    pub fn glyphe_nomme(self, nom: &str) -> Result<Lettre, String> {
        let fonte = &self.fonte().contours;
        let (glyphe, _) = fonte
            .glyph_names()
            .iter()
            .find(|(_, n)| n.as_str() == nom)
            .ok_or_else(|| "Abréviation absente de la police.".to_string())?;
        let avance = fonte
            .glyph_metrics(Size::unscaled(), LocationRef::default())
            .advance_width(glyphe)
            .unwrap_or_default();
        Ok(Lettre {
            glyphe,
            x: 0.0,
            y: 0.0,
            avance: f64::from(avance),
        })
    }

    /// Ajoute à `segments` le contour d'un glyphe mis à l'`echelle`, son origine en (`x`, `y`).
    pub fn contour(
        self,
        glyphe: GlyphId,
        [x, y]: [f64; 2],
        echelle: f64,
        segments: &mut Vec<Segment>,
    ) {
        let Some(contour) = self.fonte().contours.outline_glyphs().get(glyphe) else {
            return;
        };
        let mut plume = Plume {
            origine: [x, y],
            echelle,
            segments,
        };
        let reglages = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        // Les polices sont embarquées et vérifiées par les essais : un glyphe illisible resterait vide.
        let _ = contour.draw(reglages, &mut plume);
    }
}

fn refus_caractere(c: char) -> String {
    if c.is_control() {
        "Retour à la ligne ou tabulation non pris en charge.".into()
    } else {
        format!("Caractère non pris en charge par la police : « {c} ».")
    }
}

struct Plume<'a> {
    origine: [f64; 2],
    echelle: f64,
    segments: &'a mut Vec<Segment>,
}

impl Plume<'_> {
    fn point(&self, x: f32, y: f32) -> [f64; 2] {
        [
            self.origine[0] + self.echelle * f64::from(x),
            self.origine[1] - self.echelle * f64::from(y),
        ]
    }
}

impl OutlinePen for Plume<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::Aller(self.point(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::Droite(self.point(x, y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.segments
            .push(Segment::Quadratique(self.point(cx, cy), self.point(x, y)));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.segments.push(Segment::Cubique(
            self.point(ax, ay),
            self.point(bx, by),
            self.point(x, y),
        ));
    }

    fn close(&mut self) {
        self.segments.push(Segment::Fermer);
    }
}
