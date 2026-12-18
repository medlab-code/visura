// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos voisines de la vue du dessus (« Véhicule masqué », `docs/VUE-DU-DESSUS.md` § 3quater) : la précédente et la
//! suivante de la photo affichée, qui fournissent le sol que le véhicule de la photo affichée cache.
//!
//! Pour chaque côté : identifiant, fiche, pose, position, contour, image SD, table des couches, file d'envois à la carte
//! graphique, échecs et tuiles HD utiles. La fiche et la SD viennent de `Voisines` (déjà préparées : aucune requête
//! nouvelle pour les SD) ; seules les tuiles HD utiles sont demandées, par le téléchargeur de la photo affichée. Aucun
//! calcul ici : la pose, le contour, le choix de la photo et les tuiles utiles viennent de `coeur::dessus`.

use std::collections::HashSet;
use std::sync::Arc;

use coeur::dessus::cadre::Cadre;
use coeur::dessus::contour::Contour;
use coeur::dessus::pose::{Connu, PoseDessus};
use coeur::dessus::profils::profil_de;
use coeur::dessus::source::{PhotoDessus, voisine_utilisable};
use coeur::dessus::terrain::{Grille as Maillage, TerrainDessus};
use coeur::dessus::tuiles::{Tuile, tuiles_utiles};
use coeur::dessus::voisine::poser_voisine;
use coeur::repere::{PointLocal, vers_local};
use services::panoramax::Photo;

use crate::lectures::est_a_360;
use crate::photo::{grille_utilisable, image_valide};
use crate::rendu_photo::{
    Envoi, Grille, Image, base_en_attente, prendre_envois, table_sans_envois_en_attente,
};
use crate::table_couches::{ENTREES_MAX, TableCouches};
use crate::telechargement::{Contenu, Cote, Demande, Resultat};
use crate::voisines::Voisines;

/// Couches de tuiles HD d'une voisine : choix de Visura. L'étude du § 3quater donne 10 tuiles utiles au plus par
/// voisine (grille 16 × 8, 4 à 10 m de pas) ; la marge évite qu'une tuile en évince une autre, qui serait redemandée
/// sans fin. On ne demande jamais plus de tuiles que de couches.
pub const COUCHES_PAR_VOISINE: usize = 12;

const COTES: [Cote; 2] = [Cote::Precedente, Cote::Suivante];

fn rang(cote: Cote) -> usize {
    match cote {
        Cote::Precedente => 0,
        Cote::Suivante => 1,
    }
}

/// Où en est un côté (précédente, suivante) pour servir au véhicule masqué.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Etat {
    /// Pas de photo de ce côté.
    #[default]
    Absente,
    /// La fiche ou l'image SD n'est pas encore arrivée.
    EnChargement,
    /// À plus de 15 m de la photo affichée.
    TropLoin,
    Pas360,
    SansCap,
    /// Le chargement a échoué, ou la fiche n'a pas pu fournir son image SD.
    SansImage,
    /// La voisine sert (ses tuiles HD peuvent encore charger).
    Utilisee,
}

impl Etat {
    /// La voisine sert ou peut encore servir : elle charge.
    pub fn peut_servir(self) -> bool {
        matches!(self, Self::Utilisee | Self::EnChargement)
    }

    /// Texte de la ligne d'état de l'onglet.
    pub fn texte(self) -> &'static str {
        match self {
            Self::Absente => "absente",
            Self::EnChargement => "en chargement",
            Self::TropLoin => "à plus de 15 m",
            Self::Pas360 => "pas à 360°",
            Self::SansCap => "sans cap",
            Self::SansImage => "image indisponible",
            Self::Utilisee => "utilisée",
        }
    }
}

/// État d'un côté d'après la fiche de la photo affichée et ce que `voisines` en a déjà chargé.
fn etat_du_cote(fiche: &Photo, cote: Cote, voisines: &mut Voisines) -> Etat {
    let lien = match cote {
        Cote::Precedente => &fiche.precedente,
        Cote::Suivante => &fiche.suivante,
    };
    let Some(lien) = lien else {
        return Etat::Absente;
    };
    // Le lien donne déjà la position : inutile de charger une photo trop loin.
    if !voisine_utilisable(vers_local(lien.position, fiche.position), Some(0.0)) {
        return Etat::TropLoin;
    }
    let Some(prete) = voisines.prete(&lien.id) else {
        return if voisines.peut_arriver(&lien.id) {
            Etat::EnChargement
        } else {
            Etat::SansImage
        };
    };
    let voisine = &prete.fiche;
    let cap = voisine.cap_de_mesure();
    if !est_a_360(voisine) {
        Etat::Pas360
    } else if cap.is_none() {
        Etat::SansCap
    } else if !voisine_utilisable(vers_local(voisine.position, fiche.position), cap) {
        Etat::TropLoin
    } else if prete.sd.is_none() {
        Etat::SansImage
    } else {
        Etat::Utilisee
    }
}

/// Ce que la vue du dessus sait de la photo affichée, pour poser ses voisines.
pub struct Affichee<'a> {
    pub fiche: &'a Photo,
    pub pose: &'a PoseDessus,
    /// Ce qui a posé la photo affichée : ses réglettes et sa route servent à poser les voisines.
    pub connu: &'a Connu<'a>,
    pub contour: Contour,
    pub cadre: &'a Cadre,
    /// Terrain lissé et sa version ; `None` sans LiDAR HD lu.
    pub terrain: Option<(&'a TerrainDessus, u64)>,
}

impl Affichee<'_> {
    /// Maillage du rendu : absent en sol plat.
    fn maillage(&self) -> Option<&Maillage> {
        self.terrain
            .filter(|_| self.pose.sol_plat.is_none())
            .map(|(terrain, _)| &terrain.maillage)
    }

    fn version_du_terrain(&self) -> Option<u64> {
        self.terrain.map(|(_, version)| version)
    }

    fn photo_dessus(&self) -> PhotoDessus<'_> {
        PhotoDessus::nouvelle(
            PointLocal {
                est: 0.0,
                nord: 0.0,
            },
            self.pose,
            &self.contour,
        )
    }
}

/// Une voisine qui sert : tout ce qu'il faut pour la poser, la demander et la dessiner.
struct VoisineDessus {
    /// Numéro d'apparition, pour reconnaître une voisine sans comparer ses champs.
    numero: u64,
    fiche: Photo,
    cap: f64,
    /// Position (m) depuis la photo affichée.
    position: PointLocal,
    contour: Contour,
    pose: PoseDessus,
    grille: Option<Grille>,
    table: Option<TableCouches>,
    /// Envois à la carte graphique, dans l'ordre : nouvelle photo, SD, tuiles.
    envois: Vec<Envoi>,
    echecs: HashSet<Tuile>,
    utiles: Vec<Tuile>,
}

impl VoisineDessus {
    /// Voisine de fiche `fiche` et d'image SD `sd` ; sa pose et ses tuiles utiles sont à calculer.
    fn nouvelle(
        numero: u64,
        fiche: &Photo,
        sd: Arc<Image>,
        affichee: &Affichee,
        limite_texture: u32,
    ) -> Self {
        let cap = fiche.cap_de_mesure().unwrap_or(0.0);
        let grille = grille_utilisable(fiche, limite_texture);
        let couches = grille.map_or(0, |g| {
            ((g.colonnes * g.lignes) as usize).min(COUCHES_PAR_VOISINE)
        });
        let profil = profil_de(
            &fiche.fournisseurs,
            fiche.sequence.as_deref(),
            fiche.date.as_deref(),
        );
        Self {
            numero,
            fiche: fiche.clone(),
            cap,
            position: vers_local(fiche.position, affichee.fiche.position),
            contour: Contour::choisir(&fiche.fournisseurs, profil),
            pose: *affichee.pose,
            grille,
            table: grille.map(|g| TableCouches::new(g.colonnes, g.lignes, couches)),
            envois: vec![Envoi::NouvellePhoto { grille, couches }, Envoi::Base(sd)],
            echecs: HashSet::new(),
            utiles: Vec::new(),
        }
    }

    /// Pose d'après celle de la photo affichée et le plan de la route sous la voisine.
    fn poser(&mut self, affichee: &Affichee) {
        let route = affichee
            .terrain
            .map(|(terrain, _)| terrain.route_en(self.position.est, self.position.nord, self.cap));
        self.pose = poser_voisine(
            affichee.pose,
            affichee.connu,
            route.as_ref(),
            self.fiche.position,
            self.cap,
        );
    }

    fn photo_dessus(&self) -> PhotoDessus<'_> {
        PhotoDessus::nouvelle(self.position, &self.pose, &self.contour)
    }

    fn grille_de_tuiles(&self) -> Option<(u32, u32)> {
        self.grille.map(|g| (g.colonnes, g.lignes))
    }

    /// La base de la voisine est dans la carte graphique : elle peut être dessinée.
    fn prete(&self) -> bool {
        !base_en_attente(&self.envois)
    }

    /// Table des couches pour le shader, sans celles dont la tuile attend encore dans la file d'envois.
    fn table_visible(&self) -> [i32; ENTREES_MAX] {
        let table = self
            .table
            .as_ref()
            .map_or([-1; ENTREES_MAX], TableCouches::uniforme);
        table_sans_envois_en_attente(&table, &self.envois)
    }

    /// Images HD reçues (tuiles de la table, en attente d'envoi comprises).
    fn images_hd(&self) -> usize {
        self.table.as_ref().map_or(0, |table| {
            table
                .uniforme()
                .iter()
                .filter(|&&couche| couche >= 0)
                .count()
        })
    }

    /// Tuiles utiles que la voisine n'a pas encore et dont l'essai n'a pas échoué.
    fn manquantes(&self) -> Vec<Tuile> {
        let Some(table) = &self.table else {
            return Vec::new();
        };
        self.utiles
            .iter()
            .copied()
            .filter(|&tuile| !table.contient(tuile) && !self.echecs.contains(&tuile))
            .collect()
    }

    /// Demandes de tuiles, de la plus à la moins utile (ordre de colonne puis de ligne).
    fn demandes(&mut self, cote: Cote) -> Vec<Demande> {
        let Some(grille) = self.fiche.grille.as_ref() else {
            return Vec::new();
        };
        if let Some(table) = &mut self.table {
            table.marquer_visibles(&self.utiles);
        }
        self.manquantes()
            .into_iter()
            .map(|(colonne, ligne)| Demande {
                contenu: Contenu::TuileVoisine(cote, colonne, ligne),
                url: grille.url(colonne, ligne),
            })
            .collect()
    }

    /// Prend le résultat d'une tuile : une tuile qui n'est plus utile est ignorée, un échec n'est pas retenté (la SD
    /// reste).
    fn recevoir(&mut self, colonne: u32, ligne: u32, image: Result<Image, String>) {
        let tuile = (colonne, ligne);
        let (Some(table), Some(grille)) = (&mut self.table, self.grille) else {
            return;
        };
        if !self.utiles.contains(&tuile) {
            return;
        }
        match image {
            Ok(image)
                if image_valide(&image)
                    && image.largeur <= grille.largeur_tuile
                    && image.hauteur <= grille.hauteur_tuile =>
            {
                let couche = table.attribuer(tuile);
                self.envois.push(Envoi::Tuile {
                    couche,
                    image: Arc::new(image),
                });
            }
            _ => {
                self.echecs.insert(tuile);
            }
        }
    }
}

/// Ce qui change le calcul des tuiles utiles : la photo affichée (pose, cadre, terrain) et les voisines présentes.
#[derive(Clone, Debug, PartialEq)]
struct CleTuiles {
    pose: PoseDessus,
    cadre: Cadre,
    terrain: Option<u64>,
    voisines: [Option<u64>; 2],
}

/// Ce qui, dans une voisine, demande un nouveau rendu de la vue.
#[derive(Clone, Debug, PartialEq)]
pub struct CleVoisine {
    pub id: String,
    pub pose: PoseDessus,
    pub position: PointLocal,
    /// Images HD reçues (tuiles) : une simple arrivée de tuile ne rend pas tout de suite (voir `vue_dessus`).
    pub images_hd: usize,
}

/// Une voisine prête à dessiner.
pub struct Dessinable<'a> {
    pub cote: Cote,
    pub photo: PhotoDessus<'a>,
    pub table: [i32; ENTREES_MAX],
}

/// Les deux voisines de la vue du dessus.
#[derive(Default)]
pub struct VoisinesDessus {
    cotes: [Option<VoisineDessus>; 2],
    etats: [Etat; 2],
    /// Dernier numéro attribué à une voisine.
    dernier_numero: u64,
    cle_tuiles: Option<CleTuiles>,
    /// Photo affichée pour laquelle les voisines sont tenues : si elle change, elles sont reprises de zéro (leur position
    /// est relative à elle, leurs textures ne doivent rien montrer d'une autre photo).
    photo_affichee: String,
    /// Demandes de tuiles du dernier calcul, pour la photo affichée.
    demandes: Vec<Demande>,
}

impl VoisinesDessus {
    /// État de chaque côté (précédente, suivante), tel qu'à la dernière mise à jour.
    pub fn etats(&self) -> [Etat; 2] {
        self.etats
    }

    /// Une voisine au moins sert ou peut encore servir (la case « Véhicule masqué » a un effet).
    pub fn peut_servir(&self) -> bool {
        self.etats.iter().any(|etat| etat.peut_servir())
    }

    /// Côtés dont une voisine est tenue (leurs ressources graphiques sont à garder).
    pub fn cotes_tenus(&self) -> Vec<Cote> {
        COTES
            .into_iter()
            .filter(|&cote| self.cotes[rang(cote)].is_some())
            .collect()
    }

    /// Tuiles HD demandées pour les voisines, à la suite de celles de la photo affichée.
    pub fn demandes(&self) -> &[Demande] {
        &self.demandes
    }

    /// Des tuiles utiles manquent encore : la haute définition des voisines charge.
    pub fn hd_en_cours(&self) -> bool {
        self.cotes
            .iter()
            .flatten()
            .any(|voisine| !voisine.manquantes().is_empty())
    }

    /// Des envois attendent d'être appliqués à la carte graphique (ils le sont par étapes).
    pub fn envois_en_attente(&self) -> bool {
        self.cotes
            .iter()
            .flatten()
            .any(|voisine| !voisine.envois.is_empty())
    }

    /// Prend les envois à appliquer à cette image, côté par côté, avec le budget de la visionneuse (`prendre_envois`).
    pub fn prendre_les_envois(&mut self) -> Vec<(Cote, Vec<Envoi>)> {
        COTES
            .into_iter()
            .filter_map(|cote| {
                let voisine = self.cotes[rang(cote)].as_mut()?;
                Some((cote, prendre_envois(&mut voisine.envois)))
            })
            .collect()
    }

    /// Voisines prêtes à dessiner (leur base est dans la carte graphique), précédente d'abord.
    pub fn dessinables(&self) -> Vec<Dessinable<'_>> {
        COTES
            .into_iter()
            .filter_map(|cote| {
                let voisine = self.cotes[rang(cote)].as_ref().filter(|v| v.prete())?;
                Some(Dessinable {
                    cote,
                    photo: voisine.photo_dessus(),
                    table: voisine.table_visible(),
                })
            })
            .collect()
    }

    /// Clé de chaque voisine tenue, pour décider d'un nouveau rendu.
    pub fn cles(&self) -> Vec<CleVoisine> {
        self.cotes
            .iter()
            .flatten()
            .map(|voisine| CleVoisine {
                id: voisine.fiche.id.clone(),
                pose: voisine.pose,
                position: voisine.position,
                images_hd: voisine.images_hd(),
            })
            .collect()
    }

    /// Met à jour les voisines : leur état, puis (si `voulues`) leur création, leur pose, leurs tuiles utiles et leurs
    /// demandes. `affichee` est `None` sans vue du dessus possible. `resultats` : tuiles reçues des voisines.
    pub fn mettre_a_jour(
        &mut self,
        voulues: bool,
        affichee: Option<&Affichee>,
        voisines: &mut Voisines,
        limite_texture: u32,
        resultats: Vec<Resultat>,
    ) {
        let Some(affichee) = affichee else {
            *self = Self::default();
            return;
        };
        if self.photo_affichee != affichee.fiche.id {
            self.cotes = [None, None];
            self.cle_tuiles = None;
            self.photo_affichee.clone_from(&affichee.fiche.id);
        }
        self.etats = COTES.map(|cote| etat_du_cote(affichee.fiche, cote, voisines));
        if !voulues {
            self.cotes = [None, None];
            self.cle_tuiles = None;
            self.demandes.clear();
            return;
        }
        for cote in COTES {
            self.tenir(cote, affichee, voisines, limite_texture);
        }
        self.recevoir(resultats);
        self.recalculer_les_tuiles(affichee);
        let mut demandes = Vec::new();
        for cote in COTES {
            if let Some(voisine) = self.cotes[rang(cote)].as_mut() {
                demandes.extend(voisine.demandes(cote));
            }
        }
        self.demandes = demandes;
    }

    /// Crée la voisine du côté `cote` si elle sert et n'est pas déjà là ; la retire sinon.
    fn tenir(
        &mut self,
        cote: Cote,
        affichee: &Affichee,
        voisines: &mut Voisines,
        limite_texture: u32,
    ) {
        let place = rang(cote);
        let lien = match cote {
            Cote::Precedente => &affichee.fiche.precedente,
            Cote::Suivante => &affichee.fiche.suivante,
        };
        let id = lien.as_ref().map(|lien| lien.id.as_str());
        if self.etats[place] != Etat::Utilisee || id.is_none() {
            self.cotes[place] = None;
            return;
        }
        if self.cotes[place]
            .as_ref()
            .is_some_and(|voisine| Some(voisine.fiche.id.as_str()) == id)
        {
            return;
        }
        let Some(prete) = id.and_then(|id| voisines.prete(id)) else {
            self.cotes[place] = None;
            return;
        };
        let Some(sd) = prete.sd.clone() else {
            self.cotes[place] = None;
            return;
        };
        self.dernier_numero += 1;
        self.cotes[place] = Some(VoisineDessus::nouvelle(
            self.dernier_numero,
            &prete.fiche,
            sd,
            affichee,
            limite_texture,
        ));
    }

    fn recevoir(&mut self, resultats: Vec<Resultat>) {
        for resultat in resultats {
            let Contenu::TuileVoisine(cote, colonne, ligne) = resultat.contenu else {
                continue;
            };
            if let Some(voisine) = self.cotes[rang(cote)].as_mut() {
                voisine.recevoir(colonne, ligne, resultat.image);
            }
        }
    }

    /// Pose les voisines et recalcule leurs tuiles utiles, seulement si la photo affichée, son cadre, son terrain ou
    /// les voisines ont changé (le calcul prend quelques millisecondes).
    fn recalculer_les_tuiles(&mut self, affichee: &Affichee) {
        let cle = CleTuiles {
            pose: *affichee.pose,
            cadre: *affichee.cadre,
            terrain: affichee.version_du_terrain(),
            voisines: self.cotes.each_ref().map(|v| v.as_ref().map(|v| v.numero)),
        };
        if self.cle_tuiles.as_ref() == Some(&cle) {
            return;
        }
        for voisine in self.cotes.iter_mut().flatten() {
            voisine.poser(affichee);
        }
        let tenues: Vec<&mut VoisineDessus> = self.cotes.iter_mut().flatten().collect();
        let photos: Vec<PhotoDessus> = tenues.iter().map(|v| v.photo_dessus()).collect();
        let grilles: Vec<Option<(u32, u32)>> =
            tenues.iter().map(|v| v.grille_de_tuiles()).collect();
        let utiles = tuiles_utiles(
            &affichee.photo_dessus(),
            &photos,
            affichee.maillage(),
            affichee.cadre,
            &grilles,
        );
        for (voisine, mut tuiles) in tenues.into_iter().zip(utiles) {
            tuiles.truncate(COUCHES_PAR_VOISINE);
            voisine.utiles = tuiles;
        }
        self.cle_tuiles = Some(cle);
    }
}

#[cfg(test)]
mod tests {
    use coeur::dessus::contour::PRODUCTEUR_CD21;
    use coeur::dessus::pose::{Reglage, poser};
    use coeur::repere::vers_geographique;
    use geo::geodesie::LonLat;
    use services::panoramax::{Projection, Voisine as Lien};

    use super::*;
    use crate::photo::essais::fiche_a_360;
    use crate::voisines::PhotoPrete;

    const CENTRE: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    fn au_nord(nord: f64) -> LonLat {
        vers_geographique(PointLocal { est: 0.0, nord }, CENTRE)
    }

    /// Fiche de la photo affichée, avec ses voisines à 5 m derrière et devant.
    fn fiche_affichee() -> Photo {
        Photo {
            id: "affichee".to_owned(),
            position: CENTRE,
            precedente: Some(Lien {
                id: "prec".to_owned(),
                position: au_nord(-5.0),
            }),
            suivante: Some(Lien {
                id: "suiv".to_owned(),
                position: au_nord(5.0),
            }),
            fournisseurs: vec![PRODUCTEUR_CD21.to_owned()],
            ..fiche_a_360(Some(0.0))
        }
    }

    fn fiche_voisine(id: &str, nord: f64) -> Photo {
        Photo {
            id: id.to_owned(),
            position: au_nord(nord),
            fournisseurs: vec![PRODUCTEUR_CD21.to_owned()],
            ..fiche_a_360(Some(0.0))
        }
    }

    fn image_unie() -> Arc<Image> {
        Arc::new(Image {
            largeur: 4,
            hauteur: 2,
            rgba: vec![255; 4 * 4 * 2],
        })
    }

    fn voisines_pretes(fiches: Vec<Photo>) -> Voisines {
        let mut voisines = Voisines::default();
        for fiche in fiches {
            let id = fiche.id.clone();
            voisines.garder(
                &id,
                PhotoPrete {
                    fiche,
                    sd: Some(image_unie()),
                },
            );
        }
        voisines
    }

    fn connu() -> Connu<'static> {
        Connu {
            position: CENTRE,
            cap: 0.0,
            verticales: None,
            verticales_elargies: None,
            profil: None,
            hauteurs_sequence: &[],
            hauteur_photo: None,
            route: None,
            case_sol_plat: true,
            sur_un_pont: false,
            reglage: Reglage::default(),
        }
    }

    /// Met à jour `etat` avec la photo affichée `fiche` et renvoie les demandes.
    fn avancer(
        etat: &mut VoisinesDessus,
        fiche: &Photo,
        voisines: &mut Voisines,
        voulues: bool,
        resultats: Vec<Resultat>,
    ) {
        let connu = connu();
        let pose = poser(&connu);
        let cadre = coeur::dessus::cadre::cadre(CENTRE, 0.0, false, false);
        let affichee = Affichee {
            fiche,
            pose: &pose,
            connu: &connu,
            contour: Contour::choisir(&fiche.fournisseurs, None),
            cadre: &cadre,
            terrain: None,
        };
        etat.mettre_a_jour(voulues, Some(&affichee), voisines, 2048, resultats);
    }

    fn tuile_voisine(cote: Cote, colonne: u32, ligne: u32, valide: bool) -> Resultat {
        let image = if valide {
            Ok(Image {
                largeur: 720,
                hauteur: 720,
                rgba: vec![0; 4 * 720 * 720],
            })
        } else {
            Err("injoignable".to_owned())
        };
        Resultat {
            generation: 1,
            contenu: Contenu::TuileVoisine(cote, colonne, ligne),
            image,
        }
    }

    fn cotes_des(demandes: &[Demande]) -> Vec<Cote> {
        demandes
            .iter()
            .map(|d| match d.contenu {
                Contenu::TuileVoisine(cote, ..) => cote,
                autre => panic!("tuile de voisine attendue : {autre:?}"),
            })
            .collect()
    }

    #[test]
    fn les_deux_voisines_a_5_m_servent_et_demandent_leurs_tuiles_precedente_d_abord() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert_eq!(etat.etats(), [Etat::Utilisee; 2]);
        let demandes = etat.demandes();
        assert!(!demandes.is_empty());
        let cotes = cotes_des(demandes);
        let premier_suivante = cotes.iter().position(|&c| c == Cote::Suivante).unwrap();
        assert!(
            cotes[..premier_suivante]
                .iter()
                .all(|&c| c == Cote::Precedente)
        );
        assert!(
            cotes[premier_suivante..]
                .iter()
                .all(|&c| c == Cote::Suivante)
        );
        // Jamais plus de tuiles que de couches, sans doublon
        for cote in [Cote::Precedente, Cote::Suivante] {
            let urls: Vec<_> = demandes
                .iter()
                .filter(|d| matches!(d.contenu, Contenu::TuileVoisine(c, ..) if c == cote))
                .map(|d| d.url.clone())
                .collect();
            assert!(urls.len() <= COUCHES_PAR_VOISINE);
            assert_eq!(urls.iter().collect::<HashSet<_>>().len(), urls.len());
        }
        assert!(etat.hd_en_cours());
    }

    #[test]
    fn un_echec_n_est_pas_retente_et_une_tuile_recue_n_est_plus_demandee() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        let avant = etat.demandes().len();
        let Contenu::TuileVoisine(cote, colonne, ligne) = etat.demandes()[0].contenu else {
            panic!("tuile de voisine attendue");
        };
        let ratee = tuile_voisine(cote, colonne, ligne, false);
        avancer(&mut etat, &fiche, &mut voisines, true, vec![ratee]);
        assert_eq!(etat.demandes().len(), avant - 1);
        assert!(
            etat.demandes()
                .iter()
                .all(|d| d.contenu != Contenu::TuileVoisine(cote, colonne, ligne)),
            "pas de nouvel essai"
        );
        // La SD reste : la voisine est toujours là et dessinable une fois sa base envoyée
        assert_eq!(etat.cotes_tenus().len(), 2);
        let Contenu::TuileVoisine(cote, colonne, ligne) = etat.demandes()[0].contenu else {
            panic!("tuile de voisine attendue");
        };
        let recue = tuile_voisine(cote, colonne, ligne, true);
        avancer(&mut etat, &fiche, &mut voisines, true, vec![recue]);
        assert_eq!(etat.demandes().len(), avant - 2);
        assert_eq!(etat.cles().iter().map(|c| c.images_hd).sum::<usize>(), 1);
    }

    #[test]
    fn une_tuile_qui_n_est_plus_utile_est_ignoree() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        // Colonne 0, ligne 0 : le haut du panorama, jamais utile au sol
        let inutile = tuile_voisine(Cote::Precedente, 0, 0, true);
        avancer(&mut etat, &fiche, &mut voisines, true, vec![inutile]);
        assert_eq!(etat.cles().iter().map(|c| c.images_hd).sum::<usize>(), 0);
    }

    #[test]
    fn les_voisines_a_ecarter_ne_servent_pas() {
        let mut fiche = fiche_affichee();
        fiche.precedente = Some(Lien {
            id: "loin".to_owned(),
            position: au_nord(-20.0),
        });
        let sans_cap = Photo {
            cap: None,
            cap_precis: None,
            ..fiche_voisine("suiv", 5.0)
        };
        let mut voisines = voisines_pretes(vec![sans_cap, fiche_voisine("loin", -20.0)]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert_eq!(etat.etats(), [Etat::TropLoin, Etat::SansCap]);
        assert!(!etat.peut_servir(), "case grisée");
        assert!(etat.cotes_tenus().is_empty());
        assert!(etat.demandes().is_empty());
        // Pas à 360°
        let plane = Photo {
            projection: Projection::Plane {
                champ_horizontal: None,
            },
            ..fiche_voisine("suiv", 5.0)
        };
        let mut voisines = voisines_pretes(vec![plane]);
        let mut fiche = fiche_affichee();
        fiche.precedente = None;
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert_eq!(etat.etats(), [Etat::Absente, Etat::Pas360]);
    }

    #[test]
    fn un_chargement_en_cours_ne_grise_pas_la_case_mais_un_echec_si() {
        let fiche = fiche_affichee();
        let mut voisines = Voisines::default();
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert_eq!(etat.etats(), [Etat::EnChargement; 2]);
        assert!(etat.peut_servir());
        assert!(etat.cotes_tenus().is_empty());
        assert!(etat.demandes().is_empty());
        // Sans photo de chaque côté : rien ne peut servir
        let mut seule = fiche_affichee();
        (seule.precedente, seule.suivante) = (None, None);
        avancer(&mut etat, &seule, &mut voisines, true, Vec::new());
        assert_eq!(etat.etats(), [Etat::Absente; 2]);
        assert!(!etat.peut_servir());
    }

    #[test]
    fn case_eteinte_aucune_demande_et_aucune_ressource() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert!(!etat.demandes().is_empty());
        avancer(&mut etat, &fiche, &mut voisines, false, Vec::new());
        assert!(etat.demandes().is_empty());
        assert!(etat.cotes_tenus().is_empty());
        assert!(etat.dessinables().is_empty());
        assert!(!etat.envois_en_attente());
        // L'état des côtés reste connu : la case est grisée ou non même éteinte
        assert!(etat.peut_servir());
        // Sans photo affichée possible : tout est libéré
        etat.mettre_a_jour(true, None, &mut voisines, 2048, Vec::new());
        assert!(etat.cotes_tenus().is_empty() && etat.etats() == [Etat::Absente; 2]);
    }

    #[test]
    fn une_voisine_nouvelle_repart_d_une_nouvelle_photo_et_n_est_dessinee_qu_une_fois_sa_base_envoyee()
     {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert!(etat.envois_en_attente());
        assert!(etat.dessinables().is_empty(), "base pas encore envoyée");
        let envois = etat.prendre_les_envois();
        assert_eq!(envois.len(), 2);
        for (_, a_appliquer) in &envois {
            assert!(matches!(
                a_appliquer[0],
                Envoi::NouvellePhoto { couches: 12, .. }
            ));
            assert!(matches!(a_appliquer[1], Envoi::Base(_)));
        }
        assert_eq!(etat.dessinables().len(), 2);
        assert!(
            etat.dessinables()
                .iter()
                .all(|d| d.table == [-1; ENTREES_MAX])
        );
        assert!(!etat.envois_en_attente());
        // Photo suivante : la précédente d'avant n'est plus la même voisine
        let mut suivante = fiche_affichee();
        suivante.precedente = Some(Lien {
            id: "autre".to_owned(),
            position: au_nord(-4.0),
        });
        voisines.garder(
            "autre",
            PhotoPrete {
                fiche: fiche_voisine("autre", -4.0),
                sd: Some(image_unie()),
            },
        );
        avancer(&mut etat, &suivante, &mut voisines, true, Vec::new());
        let cles = etat.cles();
        assert_eq!(cles[0].id, "autre");
        assert!(etat.dessinables().len() == 1, "la nouvelle attend sa base");
        assert!(etat.envois_en_attente());
    }

    #[test]
    fn une_autre_photo_affichee_reprend_les_voisines_de_zero_meme_si_l_une_est_la_meme() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        etat.prendre_les_envois();
        assert_eq!(etat.dessinables().len(), 2);
        // Autre photo affichée, mêmes voisines : elles repartent d'une nouvelle photo, sans rien montrer de l'ancienne
        let autre = Photo {
            id: "autre".to_owned(),
            ..fiche_affichee()
        };
        avancer(&mut etat, &autre, &mut voisines, true, Vec::new());
        assert!(etat.dessinables().is_empty());
        let envois = etat.prendre_les_envois();
        assert!(matches!(envois[0].1[0], Envoi::NouvellePhoto { .. }));
        assert!(
            etat.dessinables()
                .iter()
                .all(|d| d.table == [-1; ENTREES_MAX])
        );
    }

    #[test]
    fn une_tuile_en_attente_d_envoi_n_est_pas_montree() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        etat.prendre_les_envois();
        let Contenu::TuileVoisine(cote, colonne, ligne) = etat.demandes()[0].contenu else {
            panic!("tuile de voisine attendue");
        };
        let recue = tuile_voisine(cote, colonne, ligne, true);
        avancer(&mut etat, &fiche, &mut voisines, true, vec![recue]);
        assert!(etat.envois_en_attente());
        let dessinables = etat.dessinables();
        let dessinee = dessinables.iter().find(|d| d.cote == cote).unwrap();
        assert!(dessinee.table.iter().all(|&couche| couche == -1));
        assert_eq!(etat.cles()[rang(cote)].images_hd, 1);
    }
}
