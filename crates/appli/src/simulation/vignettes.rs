// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vignettes des dessins de panneaux, faites une fois à partir de leur texture : à la demande dans le panneau des
//! réglages, sans à-coup dans le catalogue, qui en montre des dizaines.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use coeur::simulation::modeles::Gamme;
use coeur::simulation::objets::Dessin;
use eframe::egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};

use crate::simulation::textures_panneaux::{
    COTE, Texels, avec_les_niveaux_jusqu_a, du_modele, marge,
};
use crate::simulation::{Simulation, import, panneau_texte};

/// Côté (texels) au plus d'une vignette : la texture entière, réduite à l'écran, crénellerait.
const COTE_DE_VIGNETTE: u32 = 256;
/// Côté (texels) au plus du dessin montré en grand sur la page d'un panneau à texte.
const COTE_EN_GRAND: u32 = 512;
/// Nombre maximal de vignettes gardées en mémoire.
const VIGNETTES_MAX: usize = 256;

/// Temps donné à chaque image à la fabrique des vignettes du catalogue : au moins une est faite.
const BUDGET: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cle {
    Dessin(Dessin),
    /// Le même, pour le montrer en grand.
    Grand(Dessin),
    /// Un panneau à texte à sa saisie de départ, à son rang : composé pour sa vignette seulement, son dessin n'est
    /// gardé qu'une fois le panneau posé.
    Depart(usize),
}

/// Une texture et la proportion (hauteur sur largeur) de son dessin.
type Vignette = (TextureHandle, f32);

#[derive(Default)]
pub struct Vignettes {
    faites: HashMap<Cle, Vignette>,
    /// Image en cours, et temps qu'elle a déjà donné.
    image: u64,
    pris: Duration,
}

/// Hauteur sur largeur du dessin.
fn proportion(simulation: &Simulation, dessin: Dessin) -> Option<f64> {
    match dessin {
        Dessin::Modele(modele) => {
            let (largeur, hauteur) = modele.dimensions(Gamme::Normale);
            Some(hauteur / largeur)
        }
        Dessin::Importe(rang) => simulation
            .importes()
            .get(rang as usize)
            .map(|d| d.proportion),
    }
}

fn image(
    simulation: &Simulation,
    dessin: Dessin,
    proportion: f64,
    cote: u32,
) -> Option<ColorImage> {
    let texels = match dessin {
        Dessin::Modele(modele) => avec_les_niveaux_jusqu_a(&du_modele(modele)?, proportion, cote),
        Dessin::Importe(rang) => avec_les_niveaux_jusqu_a(
            &simulation.importes().get(rang as usize)?.image,
            proportion,
            cote,
        ),
    };
    Some(reduite(&texels, cote))
}

/// Le premier niveau d'au plus `cote` texels, à défaut le plus petit.
fn reduite(texels: &Texels, cote: u32) -> ColorImage {
    let dernier = texels.niveaux.len() - 1;
    let niveau = (0..dernier)
        .find(|&k| texels.taille.iter().all(|&c| c >> k <= cote))
        .unwrap_or(dernier);
    let taille = texels.taille.map(|c| (c >> niveau).max(1) as usize);
    ColorImage::from_rgba_premultiplied(taille, &texels.niveaux[niveau])
}

fn faire(ui: &Ui, simulation: &Simulation, cle: Cle) -> Option<Vignette> {
    let (image, proportion) = match cle {
        Cle::Dessin(dessin) | Cle::Grand(dessin) => {
            let proportion = proportion(simulation, dessin)?;
            let cote = if matches!(cle, Cle::Grand(_)) {
                COTE_EN_GRAND
            } else {
                COTE_DE_VIGNETTE
            };
            (image(simulation, dessin, proportion, cote)?, proportion)
        }
        Cle::Depart(rang) => {
            let (.., saisie) = panneau_texte::modeles_a_texte().into_iter().nth(rang)?;
            let dessin = import::composer(&saisie).ok()?;
            let texels =
                avec_les_niveaux_jusqu_a(&dessin.image, dessin.proportion, COTE_DE_VIGNETTE);
            (reduite(&texels, COTE_DE_VIGNETTE), dessin.proportion)
        }
    };
    let nom = format!("vignette {cle:?}");
    let texture = ui.ctx().load_texture(nom, image, TextureOptions::LINEAR);
    Some((texture, proportion as f32))
}

/// Au plus grand dans `zone`, aux proportions du dessin.
fn dessiner(ui: &Ui, (texture, proportion): &Vignette, zone: Rect) {
    let taille = if *proportion > zone.aspect_ratio().recip() {
        vec2(zone.height() / proportion, zone.height())
    } else {
        vec2(zone.width(), zone.width() * proportion)
    };
    // La marge transparente de la texture ne fait pas partie du dessin
    let bord = marge() as f32 / COTE as f32;
    ui.painter().image(
        texture.id(),
        Rect::from_center_size(zone.center(), taille),
        Rect::from_min_max(pos2(bord, bord), pos2(1.0 - bord, 1.0 - bord)),
        Color32::WHITE,
    );
}

/// Peint le dessin dans `zone`, en le faisant s'il le faut ; faux s'il n'y en a pas.
pub fn peindre(ui: &Ui, simulation: &mut Simulation, dessin: Dessin, zone: Rect) -> bool {
    peindre_la_cle(ui, simulation, Cle::Dessin(dessin), zone)
}

/// [`peindre`] assez fin pour un grand dessin.
pub fn peindre_en_grand(ui: &Ui, simulation: &mut Simulation, dessin: Dessin, zone: Rect) -> bool {
    peindre_la_cle(ui, simulation, Cle::Grand(dessin), zone)
}

fn peindre_la_cle(ui: &Ui, simulation: &mut Simulation, cle: Cle, zone: Rect) -> bool {
    if !simulation.vignettes.faites.contains_key(&cle) {
        let Some(vignette) = faire(ui, simulation, cle) else {
            return false;
        };
        let nb_importes = simulation.importes().len();
        simulation.vignettes.inserer(cle, vignette, nb_importes);
    }
    dessiner(ui, &simulation.vignettes.faites[&cle], zone);
    true
}

/// [`peindre`] dans le temps que l'image donne aux vignettes : au-delà, la place reste vide et une autre image est
/// demandée.
pub fn peindre_sans_a_coup(ui: &Ui, simulation: &mut Simulation, cle: Cle, zone: Rect) {
    let image = ui.ctx().cumulative_pass_nr();
    if simulation.vignettes.image != image {
        simulation.vignettes.image = image;
        simulation.vignettes.pris = Duration::ZERO;
    }
    if !simulation.vignettes.faites.contains_key(&cle) {
        if simulation.vignettes.pris >= BUDGET {
            ui.ctx().request_repaint();
            return;
        }
        let debut = Instant::now();
        let vignette = faire(ui, simulation, cle);
        simulation.vignettes.pris += debut.elapsed();
        if let Some(vignette) = vignette {
            let nb_importes = simulation.importes().len();
            simulation.vignettes.inserer(cle, vignette, nb_importes);
        }
    }
    if let Some(vignette) = simulation.vignettes.faites.get(&cle) {
        dessiner(ui, vignette, zone);
    }
}

impl Vignettes {
    fn inserer(&mut self, cle: Cle, vignette: Vignette, nb_importes: usize) {
        if self.faites.len() >= VIGNETTES_MAX && !self.faites.contains_key(&cle) {
            self.faites.retain(|k, _| match k {
                Cle::Dessin(Dessin::Importe(r)) | Cle::Grand(Dessin::Importe(r)) => {
                    (*r as usize) < nb_importes
                }
                _ => true,
            });
            if self.faites.len() >= VIGNETTES_MAX {
                self.faites.clear();
            }
        }
        self.faites.insert(cle, vignette);
    }

    /// Libère les vignettes d'un dessin.
    pub fn oublier(&mut self, dessin: Dessin) {
        self.faites.remove(&Cle::Dessin(dessin));
        self.faites.remove(&Cle::Grand(dessin));
    }
}

#[cfg(test)]
impl Vignettes {
    pub fn nombre(&self) -> usize {
        self.faites.len()
    }
}

#[cfg(test)]
mod tests {
    use coeur::simulation::modeles::Modele;

    use super::*;

    #[test]
    fn une_vignette_est_reduite_a_son_cote() {
        let simulation = Simulation::default();
        let dessin = Dessin::Modele(Modele::default());
        for cote in [COTE_DE_VIGNETTE, COTE_EN_GRAND] {
            let image = image(&simulation, dessin, 1.0, cote).expect("C113");
            assert_eq!(image.resolution(), [cote as usize; 2]);
            // Un panonceau allongé : le grand côté décide
            let image = super::image(&simulation, dessin, 0.5, cote).expect("C113");
            assert_eq!(image.resolution(), [cote as usize, cote as usize / 2]);
        }
    }
}
