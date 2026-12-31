// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cache des couches « fixes » de la carte (voies d'« Orthophoto + », filaire, masque, contours) : tant que la vue et les données ne changent pas,
//! leurs formes restent triangulées une fois pour toutes, au lieu d'être projetées et triangulées à chaque image
//! (par exemple pendant que la photo de la visionneuse tourne et que la carte est immobile).

use std::sync::Arc;

use eframe::egui::epaint::{Mesh, Tessellator};
use eframe::egui::{Context, Painter, Pos2, Rect, Shape, Stroke};
use walkers::Projector;

/// Formes à dessiner dans un même rectangle de découpe (une tuile de remplacement du filaire, par exemple).
pub struct FormesDecoupees {
    pub decoupe: Rect,
    pub formes: Vec<Shape>,
}

/// Formes d'un rectangle de découpe, déjà triangulées.
pub struct MaillageDecoupe {
    decoupe: Rect,
    maillage: Arc<Mesh>,
}

/// Vue de la carte : tout ce qui fait bouger les sommets à l'écran. Valeurs comparées telles quelles.
#[derive(Clone, Debug, PartialEq)]
pub struct VueCarte {
    /// Longitude et latitude du centre de la zone.
    pub centre: (f64, f64),
    pub zoom: f64,
    pub zone: Rect,
    /// Rectangle de découpe de base du peintre.
    pub decoupe: Rect,
}

impl VueCarte {
    pub fn new(projector: &Projector, zone: Rect, decoupe: Rect, zoom: f64) -> Self {
        let centre = projector.unproject(zone.center().to_vec2());
        Self {
            centre: (centre.x(), centre.y()),
            zoom,
            zone,
            decoupe,
        }
    }
}

/// Ce qui, dans l'écran, change la triangulation : la finesse du lissage et la texture des polices.
#[derive(Clone, Debug, PartialEq)]
pub struct Ecran {
    pub pixels_par_point: f32,
    /// Taille de l'atlas des polices : les coordonnées de texture du pixel blanc en dépendent.
    pub taille_atlas: [usize; 2],
    /// Part occupée de l'atlas : elle change quand egui le vide, ce qui périme les textes triangulés.
    pub remplissage_atlas: f32,
}

impl Ecran {
    pub fn du_contexte(contexte: &Context) -> Self {
        let (taille_atlas, remplissage_atlas) = contexte.fonts(|polices| {
            (
                polices.font_image_resolution(),
                polices.font_atlas_fill_ratio(),
            )
        });
        Self {
            pixels_par_point: contexte.pixels_per_point(),
            taille_atlas,
            remplissage_atlas,
        }
    }
}

/// Versions des données dessinées.
#[derive(Clone, Debug, PartialEq)]
pub struct Donnees<R = String> {
    /// Version de ce que le filaire dessine (tuiles arrivées ou échouées, remise à zéro), ou `None` quand le filaire est masqué.
    pub version_filaire: Option<u64>,
    /// Version des tuiles du cadastre, ou `None` quand il est masqué.
    pub version_cadastre: Option<u64>,
    /// Version des parcelles mises en évidence.
    pub version_parcelles: u64,
    /// Change avec le département et à l'arrivée de son contour.
    pub version_territoire: u64,
    pub metropoles_masquees: bool,
    /// Le fond est « Orthophoto + » : ses voies et ses communes sont dessinées.
    pub fond_ortho_plus: bool,
    /// Version des données d'« Orthophoto + », `None` si ni ce fond ni une route sélectionnée ne s'en servent.
    pub version_ortho_plus: Option<u64>,
    /// Identité du contour de recherche : change quand il est remplacé ou effacé.
    pub version_contour_recherche: u64,
    /// Route sélectionnée à faire ressortir (normalisée quand `R = String`).
    pub route_active: Option<R>,
}

impl Donnees<String> {
    fn correspond_a(&self, autre: &Donnees<&str>) -> bool {
        self.version_filaire == autre.version_filaire
            && self.version_cadastre == autre.version_cadastre
            && self.version_parcelles == autre.version_parcelles
            && self.version_territoire == autre.version_territoire
            && self.metropoles_masquees == autre.metropoles_masquees
            && self.fond_ortho_plus == autre.fond_ortho_plus
            && self.version_ortho_plus == autre.version_ortho_plus
            && self.version_contour_recherche == autre.version_contour_recherche
            && match (self.route_active.as_deref(), autre.route_active) {
                (None, None) => true,
                (Some(normalisee), Some(saisie)) => {
                    services::requeteur::correspond_a_route_normalisee(saisie, normalisee)
                }
                _ => false,
            }
    }
}

/// Tout ce qui influence les couches fixes : si la clé ne change pas, les maillages restent valables.
#[derive(Clone, Debug, PartialEq)]
pub struct CleCouches<R = String> {
    pub vue: VueCarte,
    pub ecran: Ecran,
    pub donnees: Donnees<R>,
}

impl CleCouches<String> {
    fn correspond_a(&self, autre: &CleCouches<&str>) -> bool {
        self.vue == autre.vue
            && self.ecran == autre.ecran
            && self.donnees.correspond_a(&autre.donnees)
    }
}

impl CleCouches<&str> {
    fn normaliser(self) -> CleCouches<String> {
        CleCouches {
            vue: self.vue,
            ecran: self.ecran,
            donnees: Donnees {
                version_filaire: self.donnees.version_filaire,
                version_cadastre: self.donnees.version_cadastre,
                version_parcelles: self.donnees.version_parcelles,
                version_territoire: self.donnees.version_territoire,
                metropoles_masquees: self.donnees.metropoles_masquees,
                fond_ortho_plus: self.donnees.fond_ortho_plus,
                version_ortho_plus: self.donnees.version_ortho_plus,
                version_contour_recherche: self.donnees.version_contour_recherche,
                route_active: self
                    .donnees
                    .route_active
                    .map(services::requeteur::normaliser_route),
            },
        }
    }
}

/// Maillages gardés d'une image à l'autre, avec la clé pour laquelle ils ont été construits.
#[derive(Default)]
pub struct CacheCouches {
    cle: Option<CleCouches>,
    maillages: Vec<MaillageDecoupe>,
    /// Vrai si les maillages de la dernière image sont ceux de l'image d'avant.
    reutilises: bool,
    /// Nombre de reconstructions depuis le début (pour les essais).
    reconstructions: u32,
}

impl CacheCouches {
    /// Maillages pour `cle` : ceux en cache si la clé est la même, sinon ceux que rend `construire`, gardés.
    pub fn obtenir(
        &mut self,
        cle: CleCouches<&str>,
        construire: impl FnOnce() -> Vec<MaillageDecoupe>,
    ) -> &[MaillageDecoupe] {
        self.reutilises = self
            .cle
            .as_ref()
            .is_some_and(|actuelle| actuelle.correspond_a(&cle));
        if !self.reutilises {
            self.maillages = construire();
            self.cle = Some(cle.normaliser());
            self.reconstructions += 1;
        }
        &self.maillages
    }

    /// Vrai si la dernière image a réutilisé les maillages en cache.
    pub fn reutilises(&self) -> bool {
        self.reutilises
    }

    /// Met à jour l'état de l'écran mémorisé après une reconstruction qui a ajouté des glyphes à l'atlas.
    pub fn memoriser_ecran(&mut self, ecran: Ecran) {
        if let Some(cle) = &mut self.cle {
            cle.ecran = ecran;
        }
    }
}

/// Contour qui revient à son premier point. En ligne ouverte : egui prolonge sans limite les angles aigus d'une ligne
/// fermée, ce qui dessine de longues pointes.
pub fn contour_ferme(mut points: Vec<Pos2>, trait_: Stroke) -> Shape {
    points.extend(points.first().copied());
    Shape::line(points, trait_)
}

/// Triangule chaque groupe en un maillage, comme le fait egui à la fin de l'image.
pub fn trianguler(contexte: &Context, groupes: Vec<FormesDecoupees>) -> Vec<MaillageDecoupe> {
    let options = contexte.tessellation_options(|options| *options);
    let taille_atlas = contexte.fonts(|polices| polices.font_image_resolution());
    // Disques préparés de l'atlas non accessibles depuis le contexte : sans eux, les petits cercles (points des
    // photos) sont triangulés comme des tracés lissés, à peine différents.
    let mut tesselateur = Tessellator::new(
        contexte.pixels_per_point(),
        options,
        taille_atlas,
        Vec::new(),
    );
    groupes
        .into_iter()
        .filter_map(|groupe| {
            let mut maillage = Mesh::default();
            for forme in groupe.formes {
                tesselateur.tessellate_shape(forme, &mut maillage);
            }
            (!maillage.is_empty()).then(|| MaillageDecoupe {
                decoupe: groupe.decoupe,
                maillage: Arc::new(maillage),
            })
        })
        .collect()
}

/// Ajoute les maillages au dessin, chacun dans son rectangle de découpe.
pub fn peindre(peintre: &Painter, maillages: &[MaillageDecoupe]) {
    for maillage in maillages {
        peintre
            .with_clip_rect(maillage.decoupe)
            .add(Shape::mesh(Arc::clone(&maillage.maillage)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    fn cle() -> CleCouches<&'static str> {
        let zone = Rect::from_min_size(Pos2::new(10.0, 20.0), vec2(800.0, 600.0));
        CleCouches {
            vue: VueCarte {
                centre: (4.79, 47.46),
                zoom: 10.0,
                zone,
                decoupe: zone,
            },
            ecran: Ecran {
                pixels_par_point: 1.0,
                taille_atlas: [256, 256],
                remplissage_atlas: 0.1,
            },
            donnees: Donnees {
                version_filaire: Some(3),
                version_cadastre: None,
                version_parcelles: 0,
                version_territoire: 1,
                metropoles_masquees: true,
                fond_ortho_plus: false,
                version_ortho_plus: None,
                version_contour_recherche: 1,
                route_active: None,
            },
        }
    }

    fn maillage_vide() -> Vec<MaillageDecoupe> {
        Vec::new()
    }

    #[test]
    fn chaque_element_de_la_vue_change_la_cle() {
        let base = cle();
        let autre_rect = Rect::from_min_size(Pos2::ZERO, vec2(10.0, 10.0));
        let variantes = [
            CleCouches {
                vue: VueCarte {
                    centre: (4.80, 47.46),
                    ..base.vue.clone()
                },
                ..base.clone()
            },
            CleCouches {
                vue: VueCarte {
                    centre: (4.79, 47.47),
                    ..base.vue.clone()
                },
                ..base.clone()
            },
            CleCouches {
                vue: VueCarte {
                    zoom: 10.5,
                    ..base.vue.clone()
                },
                ..base.clone()
            },
            CleCouches {
                vue: VueCarte {
                    zone: autre_rect,
                    ..base.vue.clone()
                },
                ..base.clone()
            },
            CleCouches {
                vue: VueCarte {
                    decoupe: autre_rect,
                    ..base.vue.clone()
                },
                ..base.clone()
            },
        ];
        for variante in variantes {
            assert_ne!(variante, base);
        }
    }

    #[test]
    fn chaque_element_de_l_ecran_et_des_donnees_change_la_cle() {
        let base = cle();
        let mut variantes = Vec::new();
        for modifier in [
            (|c: &mut CleCouches<&'static str>| c.ecran.pixels_par_point = 2.0)
                as fn(&mut CleCouches<&'static str>),
            |c| c.ecran.taille_atlas = [512, 256],
            |c| c.ecran.remplissage_atlas = 0.5,
            |c| c.donnees.version_cadastre = Some(9),
            |c| c.donnees.version_parcelles += 1,
            |c| c.donnees.version_filaire = Some(4),
            |c| c.donnees.version_filaire = None,
            |c| c.donnees.version_territoire += 1,
            |c| c.donnees.metropoles_masquees = false,
            |c| c.donnees.fond_ortho_plus = true,
            |c| c.donnees.version_ortho_plus = Some(0),
            |c| c.donnees.version_contour_recherche += 1,
        ] {
            let mut variante = base.clone();
            modifier(&mut variante);
            variantes.push(variante);
        }
        for variante in variantes {
            assert_ne!(variante, base);
        }
    }

    #[test]
    fn la_cle_suit_le_projecteur() {
        let mut memoire = walkers::MapMemory::default();
        memoire.set_zoom(12.0).expect("zoom valide");
        let zone = Rect::from_min_size(Pos2::new(30.0, 40.0), vec2(900.0, 700.0));
        let vue = |centre: walkers::Position| {
            let projector = Projector::new(zone, &walkers::MercatorProjection, &memoire, centre);
            VueCarte::new(&projector, zone, zone, 12.0)
        };
        let a = vue(walkers::lon_lat(5.04, 47.32));
        assert_eq!(a, vue(walkers::lon_lat(5.04, 47.32)));
        assert_ne!(a, vue(walkers::lon_lat(5.05, 47.32)));
    }

    #[test]
    fn le_cache_n_est_reconstruit_que_si_la_cle_change() {
        let mut cache = CacheCouches::default();
        cache.obtenir(cle(), maillage_vide);
        assert!(!cache.reutilises());
        assert_eq!(cache.reconstructions, 1);

        cache.obtenir(cle(), || panic!("clé identique : pas de reconstruction"));
        assert!(cache.reutilises());
        assert_eq!(cache.reconstructions, 1);

        let mut autre = cle();
        autre.donnees.version_filaire = Some(4);
        cache.obtenir(autre.clone(), maillage_vide);
        assert!(!cache.reutilises());
        assert_eq!(cache.reconstructions, 2);

        cache.obtenir(autre, || panic!("clé identique : pas de reconstruction"));
        assert!(cache.reutilises());
    }

    #[test]
    fn route_active_equivalente_reutilise_le_cache() {
        let mut cache = CacheCouches::default();
        let mut c = cle();
        c.donnees.route_active = Some("rd 905");
        cache.obtenir(c.clone(), maillage_vide);
        assert_eq!(cache.reconstructions, 1);

        for equivalente in ["D905", "905", " rd 905 "] {
            c.donnees.route_active = Some(equivalente);
            cache.obtenir(c.clone(), || {
                panic!("route équivalente {equivalente} : pas de reconstruction")
            });
            assert!(cache.reutilises());
            assert_eq!(cache.reconstructions, 1);
        }

        c.donnees.route_active = Some("D906");
        cache.obtenir(c, maillage_vide);
        assert!(!cache.reutilises());
        assert_eq!(cache.reconstructions, 2);
    }

    #[test]
    fn memoriser_ecran_evite_une_reconstruction_apres_ajout_de_glyphes() {
        let mut cache = CacheCouches::default();
        let avant = cle();
        let mut apres = avant.clone();
        apres.ecran.remplissage_atlas = 0.6;
        cache.obtenir(avant, maillage_vide);
        cache.memoriser_ecran(apres.ecran.clone());
        cache.obtenir(apres, || panic!("atlas mis à jour après reconstruction"));
        assert!(cache.reutilises());
        assert_eq!(cache.reconstructions, 1);
    }
}
