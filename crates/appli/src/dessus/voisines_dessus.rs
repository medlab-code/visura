// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos voisines de la vue du dessus (« Véhicule masqué », `docs/VUE-DU-DESSUS.md` § 3quater) : la précédente et la
//! suivante de la photo affichée, qui fournissent le sol que le véhicule de la photo affichée cache.
//!
//! Dès que la vue du dessus est allumée, chaque côté utilisable est tenu : fiche, SD, position, contour et pose d'origine,
//! de quoi recaler les photos (`raccords_dessus`). Si le véhicule est masqué, dans la vue ou dans la photo, il a aussi son dessin : table
//! des couches, file d'envois à la carte graphique, échecs et tuiles HD utiles. Les poses en usage sont celles du recalage
//! retenu, sinon celles d'origine ; pour la vue du dessus, les tuiles HD ne se demandent qu'une fois le recalage décidé ; pour
//! la visionneuse, tout de suite. La fiche et la SD viennent
//! de `Voisines` (déjà préparées : aucune requête nouvelle pour les SD) ; seules les tuiles HD utiles sont demandées, par le
//! téléchargeur de la photo affichée. Aucun calcul ici : la pose, le contour, le choix de la photo et les tuiles utiles
//! viennent de `coeur::dessus`.

use std::collections::HashSet;
use std::sync::Arc;

use coeur::dessus::cadre::Cadre;
use coeur::dessus::contour::Contour;
use coeur::dessus::masque::SousLeVehicule;
use coeur::dessus::nappe::Nappe;
use coeur::dessus::pose::{Connu, PoseDessus, Reglage};
use coeur::dessus::profils::profil_de;
use coeur::dessus::raccords::deformation::ChampDeformation;
use coeur::dessus::source::{PhotoDessus, Photos, voisine_utilisable};
use coeur::dessus::terrain::{Grille as Maillage, TerrainDessus};
use coeur::dessus::tuiles::{Tuile, tuiles_utiles};
use coeur::dessus::voisine::poser_voisine;
use coeur::repere::{PointLocal, vers_local};
use services::panoramax::Photo;

use crate::dessus::raccords_dessus::{Avancement, PhotoARecaler};
use crate::mesures::lectures::est_a_360;
use crate::photo::rendu_photo::{
    Envoi, Grille, Image, base_en_attente, prendre_envois, table_sans_envois_en_attente,
};
use crate::photo::table_couches::{ENTREES_MAX, TableCouches};
use crate::photo::telechargement::{Contenu, Cote, Demande, Resultat};
use crate::photo::voisines::Voisines;
use crate::photo::{grille_utilisable, image_valide};

/// Couches de tuiles HD d'une voisine : choix de Visura. L'étude du § 3quater donne 10 tuiles utiles au plus par
/// voisine (grille 16 × 8, 4 à 10 m de pas) ; la marge évite qu'une tuile en évince une autre, qui serait redemandée
/// sans fin. On ne demande jamais plus de tuiles que de couches.
pub const COUCHES_PAR_VOISINE: usize = 12;

/// Position de la caméra de la photo affichée : l'origine du repère local de la vue.
const ORIGINE: PointLocal = PointLocal {
    est: 0.0,
    nord: 0.0,
};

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
    /// Pose d'origine, avant tout recalage : les voisines se posent toujours à partir d'elle.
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

    /// Le sol sous son véhicule, elle à la pose `pose`, d'après les photos `voisines`.
    fn sous_le_vehicule<'a>(
        &'a self,
        pose: &'a PoseDessus,
        voisines: &'a [PhotoDessus<'a>],
    ) -> SousLeVehicule<'a> {
        SousLeVehicule {
            photos: Photos {
                affichee: PhotoDessus::nouvelle(ORIGINE, pose, &self.contour),
                voisines,
                sol: self.maillage(),
            },
            limite: None,
        }
    }

    fn version_du_terrain(&self) -> Option<u64> {
        self.terrain.map(|(_, version)| version)
    }

    fn version_du_maillage(&self) -> Option<u64> {
        self.terrain
            .filter(|_| self.pose.sol_plat.is_none())
            .map(|(_, version)| version)
    }
}

/// Une voisine qui sert : de quoi la recaler (fiche, SD, position, contour, pose d'origine) et, si la case « Véhicule
/// masqué » est cochée, de quoi la demander et la dessiner.
struct VoisineDessus {
    /// Numéro d'apparition, pour reconnaître une voisine sans comparer ses champs.
    numero: u64,
    fiche: Photo,
    sd: Arc<Image>,
    cap: f64,
    contour: Contour,
    /// Position (m) depuis la photo affichée et pose posées d'après la pose d'origine de la photo affichée.
    position_d_origine: PointLocal,
    pose_d_origine: PoseDessus,
    /// Position et pose en usage : celles du recalage retenu, sinon celles d'origine.
    position: PointLocal,
    pose: PoseDessus,
    /// Champ de déformation légère issu du recalage retenu, s'il y en a un.
    deformation: Option<Arc<ChampDeformation>>,
    /// Seulement si la case « Véhicule masqué » est cochée.
    dessin: Option<DessinVoisine>,
}

/// Ce qui sert à dessiner une voisine : grille, table des couches, file d'envois à la carte graphique, échecs et tuiles
/// HD utiles.
struct DessinVoisine {
    grille: Option<Grille>,
    table: Option<TableCouches>,
    /// Envois à la carte graphique, dans l'ordre : nouvelle photo, SD, tuiles.
    envois: Vec<Envoi>,
    echecs: HashSet<Tuile>,
    utiles: Vec<Tuile>,
}

impl VoisineDessus {
    /// Voisine de fiche `fiche` et d'image SD `sd` ; sa pose est à calculer.
    fn nouvelle(numero: u64, fiche: &Photo, sd: Arc<Image>, affichee: &Affichee) -> Self {
        let position = vers_local(fiche.position, affichee.fiche.position);
        let profil = profil_de(
            &fiche.fournisseurs,
            fiche.sequence.as_deref(),
            fiche.date.as_deref(),
        );
        Self {
            numero,
            fiche: fiche.clone(),
            sd,
            cap: fiche.cap_de_mesure().unwrap_or(0.0),
            contour: Contour::choisir(&fiche.fournisseurs, profil),
            position_d_origine: position,
            pose_d_origine: *affichee.pose,
            position,
            pose: *affichee.pose,
            deformation: None,
            dessin: None,
        }
    }

    /// Pose d'origine d'après celle de la photo affichée et le plan de la route sous la voisine.
    fn poser(&mut self, affichee: &Affichee) {
        let route = affichee.terrain.map(|(terrain, _)| {
            terrain.route_en(
                self.position_d_origine.est,
                self.position_d_origine.nord,
                self.cap,
            )
        });
        self.pose_d_origine = poser_voisine(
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

    /// Photo pour le recalage : pose et position d'origine.
    fn a_recaler(&self) -> PhotoARecaler {
        PhotoARecaler {
            id: self.fiche.id.clone(),
            pose: self.pose_d_origine,
            position: self.position_d_origine,
            contour: self.contour,
            sd: Arc::clone(&self.sd),
        }
    }

    /// Demandes de tuiles, de la plus à la moins utile (ordre de colonne puis de ligne).
    fn demandes(&mut self, cote: Cote) -> Vec<Demande> {
        let (Some(dessin), Some(grille)) = (self.dessin.as_mut(), self.fiche.grille.as_ref())
        else {
            return Vec::new();
        };
        dessin.marquer_visibles();
        dessin
            .manquantes()
            .into_iter()
            .map(|(colonne, ligne)| Demande {
                contenu: Contenu::TuileVoisine(cote, colonne, ligne),
                url: grille.url(colonne, ligne),
            })
            .collect()
    }
}

impl DessinVoisine {
    /// Dessin d'une voisine de fiche `fiche` et d'image SD `sd`.
    fn nouveau(fiche: &Photo, sd: Arc<Image>, limite_texture: u32) -> Self {
        let grille = grille_utilisable(fiche, limite_texture);
        let couches = grille.map_or(0, |g| {
            ((g.colonnes * g.lignes) as usize).min(COUCHES_PAR_VOISINE)
        });
        Self {
            grille,
            table: grille.map(|g| TableCouches::new(g.colonnes, g.lignes, couches)),
            envois: vec![Envoi::NouvellePhoto { grille, couches }, Envoi::Base(sd)],
            echecs: HashSet::new(),
            utiles: Vec::new(),
        }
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

    /// Images HD présentes dans la carte graphique (tuiles).
    fn images_hd(&self) -> usize {
        self.table_visible()
            .iter()
            .filter(|&&couche| couche >= 0)
            .count()
    }

    fn marquer_visibles(&mut self) {
        if let Some(table) = &mut self.table {
            table.marquer_visibles(&self.utiles);
        }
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

/// Ce qui change les poses d'origine : la photo affichée (pose d'origine, terrain) et les voisines présentes.
#[derive(Clone, Debug, PartialEq)]
struct ClePoses {
    pose: PoseDessus,
    terrain: Option<u64>,
    voisines: [Option<u64>; 2],
}

/// Ce qui change le calcul des tuiles utiles : les poses en usage de la photo affichée et des voisines, le cadre, le
/// terrain, et les voisines qui ont un dessin (numéro, position, pose).
#[derive(Clone, Debug, PartialEq)]
struct CleTuiles {
    /// La vue n'y est qu'une fois le recalage décidé.
    usages: Usages,
    pose: PoseDessus,
    cadre: Cadre,
    terrain: Option<u64>,
    voisines: VoisinesDessinees,
}

/// Ce qui change le maillage du sol sous le véhicule : les poses en usage, le terrain et les voisines qui ont un
/// dessin.
#[derive(Clone, Debug, PartialEq)]
struct CleNappe {
    pose: PoseDessus,
    terrain: Option<u64>,
    voisines: VoisinesDessinees,
}

/// Numéro, position et pose en usage de la voisine de chaque côté, si elle a un dessin.
type VoisinesDessinees = [Option<(u64, PointLocal, PoseDessus)>; 2];

/// Ce qui, dans une voisine, demande un nouveau rendu de la vue.
#[derive(Clone, Debug, PartialEq)]
pub struct CleVoisine {
    pub id: String,
    pub pose: PoseDessus,
    pub position: PointLocal,
    pub deformee: bool,
    /// Sa base est dans la carte graphique : elle peut être dessinée.
    pub prete: bool,
    /// Images HD (tuiles) dans la carte graphique : une simple arrivée de tuile ne rend pas tout de suite (voir
    /// `vue_dessus`).
    pub images_hd: usize,
}

/// Images où le véhicule est masqué : la vue du dessus, la photo de la visionneuse. Chacune a sa règle pour choisir la
/// voisine d'un point, donc ses tuiles utiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usages {
    pub vue: bool,
    pub photo: bool,
}

impl Usages {
    fn aucun(self) -> bool {
        self == Self::default()
    }
}

/// Une voisine prête à dessiner.
pub struct Dessinable<'a> {
    pub cote: Cote,
    pub sd: &'a Image,
    pub photo: PhotoDessus<'a>,
    pub table: [i32; ENTREES_MAX],
    pub deformation: Option<&'a ChampDeformation>,
}

/// Les deux voisines de la vue du dessus.
#[derive(Default)]
pub struct VoisinesDessus {
    cotes: [Option<VoisineDessus>; 2],
    etats: [Etat; 2],
    /// Dernier numéro attribué à une voisine.
    dernier_numero: u64,
    cle_poses: Option<ClePoses>,
    cle_tuiles: Option<CleTuiles>,
    /// Maillage du sol sous le véhicule, pour la visionneuse, recalculé seulement si une pose ou une voisine change.
    nappe: Option<(CleNappe, Arc<Nappe>)>,
    usages: Usages,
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

    /// Une voisine charge encore : le recalage attend.
    pub fn en_chargement(&self) -> bool {
        self.etats.contains(&Etat::EnChargement)
    }

    /// Voisines utilisables pour le recalage, précédente avant suivante : leur pose et leur position sont celles d'origine.
    pub fn a_recaler(&self) -> Vec<PhotoARecaler> {
        self.cotes
            .iter()
            .flatten()
            .map(VoisineDessus::a_recaler)
            .collect()
    }

    /// Côtés dont une voisine est dessinée (leurs ressources graphiques sont à garder).
    pub fn cotes_tenus(&self) -> Vec<Cote> {
        COTES
            .into_iter()
            .filter(|&cote| {
                self.cotes[rang(cote)]
                    .as_ref()
                    .is_some_and(|voisine| voisine.dessin.is_some())
            })
            .collect()
    }

    /// Tuiles HD demandées pour les voisines, à la suite de celles de la photo affichée.
    pub fn demandes(&self) -> &[Demande] {
        &self.demandes
    }

    /// Adresses des tuiles HD qui serviront sans doute si l'on passe à la photo suivante ou précédente de `affichee` : le
    /// véhicule cache le même endroit d'une photo à l'autre, donc les mêmes tuiles servent, de voisines décalées d'un rang.
    pub fn adresses_d_avance(&self, affichee: &Photo, chargees: &mut Voisines) -> Vec<String> {
        let mut adresses = Vec::new();
        for (cote, oppose) in [
            (Cote::Suivante, Cote::Precedente),
            (Cote::Precedente, Cote::Suivante),
        ] {
            let Some(prochaine) = &self.cotes[rang(cote)] else {
                continue;
            };
            let lien = match cote {
                Cote::Precedente => &prochaine.fiche.precedente,
                Cote::Suivante => &prochaine.fiche.suivante,
            };
            if let Some(au_dela) = lien.as_ref().and_then(|lien| chargees.fiche(&lien.id)) {
                adresses.extend(self.adresses_des_utiles(cote, au_dela));
            }
            adresses.extend(self.adresses_des_utiles(oppose, affichee));
        }
        adresses
    }

    /// Adresses, dans la photo `fiche`, des tuiles utiles de la voisine du côté `cote`.
    fn adresses_des_utiles(&self, cote: Cote, fiche: &Photo) -> Vec<String> {
        let dessin = self.cotes[rang(cote)]
            .as_ref()
            .and_then(|voisine| voisine.dessin.as_ref());
        let (Some(dessin), Some(grille)) = (dessin, &fiche.grille) else {
            return Vec::new();
        };
        if dessin.grille_de_tuiles() != Some((grille.colonnes, grille.lignes)) {
            return Vec::new();
        }
        dessin
            .utiles
            .iter()
            .map(|&(colonne, ligne)| grille.url(colonne, ligne))
            .collect()
    }

    /// Voisines tenues qui ont un dessin.
    fn dessins(&self) -> impl Iterator<Item = (&VoisineDessus, &DessinVoisine)> {
        self.cotes
            .iter()
            .flatten()
            .filter_map(|voisine| Some((voisine, voisine.dessin.as_ref()?)))
    }

    /// Des tuiles utiles manquent encore : la haute définition des voisines charge.
    pub fn hd_en_cours(&self) -> bool {
        self.dessins()
            .any(|(_, dessin)| !dessin.manquantes().is_empty())
    }

    /// Des envois attendent d'être appliqués à la carte graphique (ils le sont par étapes).
    pub fn envois_en_attente(&self) -> bool {
        self.dessins().any(|(_, dessin)| !dessin.envois.is_empty())
    }

    /// Prend les envois à appliquer à cette image, côté par côté, avec le budget de la visionneuse (`prendre_envois`).
    pub fn prendre_les_envois(&mut self) -> Vec<(Cote, Vec<Envoi>)> {
        COTES
            .into_iter()
            .filter_map(|cote| {
                let dessin = self.cotes[rang(cote)].as_mut()?.dessin.as_mut()?;
                Some((cote, prendre_envois(&mut dessin.envois)))
            })
            .collect()
    }

    /// Vrai si au moins une voisine tenue a sa base dans la carte graphique.
    pub fn a_une_dessinable(&self) -> bool {
        self.dessins().any(|(_, d)| d.prete())
    }

    /// Voisines prêtes à dessiner (leur base est dans la carte graphique), précédente d'abord.
    pub fn dessinables(&self) -> Vec<Dessinable<'_>> {
        COTES
            .into_iter()
            .filter_map(|cote| {
                let voisine = self.cotes[rang(cote)].as_ref()?;
                let dessin = voisine.dessin.as_ref().filter(|d| d.prete())?;
                Some(Dessinable {
                    cote,
                    sd: &voisine.sd,
                    photo: voisine.photo_dessus(),
                    table: dessin.table_visible(),
                    deformation: voisine.deformation.as_deref(),
                })
            })
            .collect()
    }

    /// Clé de chaque voisine dessinée, pour décider d'un nouveau rendu.
    pub fn cles(&self) -> Vec<CleVoisine> {
        self.dessins()
            .map(|(voisine, dessin)| CleVoisine {
                id: voisine.fiche.id.clone(),
                pose: voisine.pose,
                position: voisine.position,
                deformee: voisine.deformation.is_some(),
                prete: dessin.prete(),
                images_hd: dessin.images_hd(),
            })
            .collect()
    }

    /// Une voisine au moins de la photo `fiche`, à 360° et munie de son cap, sert ou peut encore servir à masquer son
    /// véhicule. Se demande sans tenir aucune voisine : la vue peut être éteinte.
    pub fn peuvent_servir_a(fiche: &Photo, voisines: &mut Voisines) -> bool {
        COTES
            .into_iter()
            .any(|cote| etat_du_cote(fiche, cote, voisines).peut_servir())
    }

    /// Met à jour les voisines : leur état, leur création et leur pose d'origine dès que la vue est allumée ; leur partie
    /// dessin (envois, tuiles) seulement si le véhicule est masqué quelque part (`usages`). `affichee` est `None` sans vue du dessus
    /// possible. `resultats` : tuiles reçues des voisines. À suivre de [`VoisinesDessus::utiliser`].
    pub fn mettre_a_jour(
        &mut self,
        usages: Usages,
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
            *self = Self {
                dernier_numero: self.dernier_numero,
                photo_affichee: affichee.fiche.id.clone(),
                ..Self::default()
            };
        }
        self.etats = COTES.map(|cote| etat_du_cote(affichee.fiche, cote, voisines));
        for cote in COTES {
            self.tenir(cote, affichee, voisines);
        }
        self.usages = usages;
        self.dessiner_si_voulu(!usages.aucun(), limite_texture);
        self.recevoir(resultats);
        self.poser_d_origine(affichee);
    }

    /// Crée la voisine du côté `cote` si elle sert et n'est pas déjà là ; la retire sinon.
    fn tenir(&mut self, cote: Cote, affichee: &Affichee, voisines: &mut Voisines) {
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
        ));
    }

    /// Donne leur dessin aux voisines si la case est cochée, le leur retire sinon.
    fn dessiner_si_voulu(&mut self, voulues: bool, limite_texture: u32) {
        for voisine in self.cotes.iter_mut().flatten() {
            if !voulues {
                voisine.dessin = None;
            } else if voisine.dessin.is_none() {
                voisine.dessin = Some(DessinVoisine::nouveau(
                    &voisine.fiche,
                    Arc::clone(&voisine.sd),
                    limite_texture,
                ));
            }
        }
    }

    fn recevoir(&mut self, resultats: Vec<Resultat>) {
        for resultat in resultats {
            let Contenu::TuileVoisine(cote, colonne, ligne) = resultat.contenu else {
                continue;
            };
            let dessin = self.cotes[rang(cote)]
                .as_mut()
                .and_then(|voisine| voisine.dessin.as_mut());
            if let Some(dessin) = dessin {
                dessin.recevoir(colonne, ligne, resultat.image);
            }
        }
    }

    /// Pose les voisines d'après la pose d'origine de la photo affichée, seulement si elle, son terrain ou les voisines ont
    /// changé.
    fn poser_d_origine(&mut self, affichee: &Affichee) {
        let cle = ClePoses {
            pose: *affichee.pose,
            terrain: affichee.version_du_terrain(),
            voisines: self.cotes.each_ref().map(|v| v.as_ref().map(|v| v.numero)),
        };
        if self.cle_poses.as_ref() == Some(&cle) {
            return;
        }
        for voisine in self.cotes.iter_mut().flatten() {
            voisine.poser(affichee);
        }
        self.cle_poses = Some(cle);
    }

    /// Prend en usage les poses du recalage retenu, ou celles d'origine, penchées de plus par les réglettes (les mêmes pour
    /// toutes : le véhicule est le même, et les raccords entre photos en sont peu changés), puis calcule les tuiles utiles et leurs demandes.
    /// Avant la décision du recalage ([`Avancement::decide`]), seules les tuiles de la visionneuse sont demandées.
    pub fn utiliser(&mut self, affichee: &Affichee, avancement: &Avancement, reglage: Reglage) {
        let recalage = avancement
            .recalage()
            .filter(|recalage| recalage.voisines.len() == self.cotes.iter().flatten().count());
        let mut recalees = recalage
            .iter()
            .flat_map(|recalage| recalage.voisines.iter().zip(&recalage.deformations));
        for voisine in self.cotes.iter_mut().flatten() {
            (voisine.pose, voisine.position, voisine.deformation) = match recalees.next() {
                Some((recalee, deformation)) => (
                    recalee.pose,
                    recalee.position,
                    Some(Arc::clone(deformation)),
                ),
                None => (voisine.pose_d_origine, voisine.position_d_origine, None),
            };
            voisine.pose = voisine.pose.reglee(reglage);
        }
        let pose = recalage
            .map_or(*affichee.pose, |recalage| recalage.affichee)
            .reglee(reglage);
        self.mailler_le_sol(affichee, &pose);
        self.calculer_les_tuiles(affichee, &pose, avancement.decide());
        self.demander_les_tuiles();
    }

    fn voisines_dessinees(&self) -> VoisinesDessinees {
        self.cotes.each_ref().map(|voisine| {
            let voisine = voisine.as_ref().filter(|v| v.dessin.is_some())?;
            Some((voisine.numero, voisine.position, voisine.pose))
        })
    }

    /// Maillage du sol sous le véhicule, fait avec les voisines de [`VoisinesDessus::dessinables`] ; `None` si la visionneuse
    /// ne le montre pas, si l'une d'elles n'est pas encore dans la carte graphique, ou si le contour du véhicule n'est pas
    /// relevé.
    pub fn nappe(&self) -> Option<&Arc<Nappe>> {
        let (_, nappe) = self.nappe.as_ref()?;
        self.dessins()
            .all(|(_, dessin)| dessin.prete())
            .then_some(nappe)
    }

    /// Recalcule le maillage du sol sous le véhicule avec les poses en usage, si quelque chose a changé.
    fn mailler_le_sol(&mut self, affichee: &Affichee, pose: &PoseDessus) {
        let voisines = self.voisines_dessinees();
        if !self.usages.photo || voisines.iter().all(Option::is_none) {
            self.nappe = None;
            return;
        }
        let cle = CleNappe {
            pose: *pose,
            terrain: affichee.version_du_maillage(),
            voisines,
        };
        if self
            .nappe
            .as_ref()
            .is_some_and(|(ancienne, _)| *ancienne == cle)
        {
            return;
        }
        let photos: Vec<PhotoDessus> = self.dessins().map(|(v, _)| v.photo_dessus()).collect();
        let sol = affichee.sous_le_vehicule(pose, &photos);
        let nappe = Nappe::nouvelle(&sol).map(|nappe| (cle, Arc::new(nappe)));
        self.nappe = nappe;
    }

    /// Recalcule les tuiles utiles avec les poses en usage, seulement si elles, le cadre, le terrain ou les voisines ont
    /// changé (le calcul prend quelques millisecondes). Sans dessin, rien ne change. Avant la décision du recalage, qui
    /// attend le terrain, seule la visionneuse a ses tuiles : elle montre déjà le sol, flou, et les poses bougent peu.
    fn calculer_les_tuiles(&mut self, affichee: &Affichee, pose: &PoseDessus, decide: bool) {
        if self.dessins().next().is_none() {
            self.cle_tuiles = None;
            return;
        }
        let usages = Usages {
            vue: self.usages.vue && decide,
            ..self.usages
        };
        if usages.aucun() {
            return;
        }
        let cle = CleTuiles {
            usages,
            pose: *pose,
            cadre: *affichee.cadre,
            terrain: affichee.version_du_maillage(),
            voisines: self.voisines_dessinees(),
        };
        if self.cle_tuiles.as_ref() == Some(&cle) {
            return;
        }
        let tenues: Vec<&mut VoisineDessus> = self
            .cotes
            .iter_mut()
            .flatten()
            .filter(|voisine| voisine.dessin.is_some())
            .collect();
        let photos: Vec<PhotoDessus> = tenues.iter().map(|v| v.photo_dessus()).collect();
        let grilles: Vec<Option<(u32, u32)>> = tenues
            .iter()
            .map(|v| v.dessin.as_ref().and_then(DessinVoisine::grille_de_tuiles))
            .collect();
        let posee = PhotoDessus::nouvelle(ORIGINE, pose, &affichee.contour);
        let mut utiles = vec![Vec::new(); photos.len()];
        if let Some((_, nappe)) = &self.nappe {
            utiles = nappe.tuiles(&affichee.sous_le_vehicule(pose, &photos), &grilles);
        }
        if usages.vue {
            let de_la_vue = tuiles_utiles(
                &posee,
                &photos,
                affichee.maillage(),
                affichee.cadre,
                &grilles,
            );
            for (tuiles, autres) in utiles.iter_mut().zip(de_la_vue) {
                tuiles.extend(autres);
                tuiles.sort_unstable();
                tuiles.dedup();
            }
        }
        for (voisine, mut tuiles) in tenues.into_iter().zip(utiles) {
            tuiles.truncate(COUCHES_PAR_VOISINE);
            if let Some(dessin) = voisine.dessin.as_mut() {
                dessin.utiles = tuiles;
            }
        }
        self.cle_tuiles = Some(cle);
    }

    /// Demandes des tuiles utiles manquantes, côté par côté ; vides sans dessin.
    fn demander_les_tuiles(&mut self) {
        let mut demandes = Vec::new();
        for cote in COTES {
            if let Some(voisine) = self.cotes[rang(cote)].as_mut() {
                demandes.extend(voisine.demandes(cote));
            }
        }
        self.demandes = demandes;
    }
}

/// Photos d'essai : l'affichée et ses deux voisines.
#[cfg(test)]
pub mod essais {
    use coeur::dessus::contour::PRODUCTEUR_CD21;
    use coeur::repere::vers_geographique;
    use geo::geodesie::LonLat;
    use services::panoramax::Voisine as Lien;

    use super::*;
    use crate::photo::essais::fiche_a_360;
    use crate::photo::voisines::PhotoPrete;

    pub const CENTRE: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    pub fn au_nord(nord: f64) -> LonLat {
        vers_geographique(PointLocal { est: 0.0, nord }, CENTRE)
    }

    /// Fiche de la photo affichée, avec ses voisines à 5 m derrière et devant.
    pub fn fiche_affichee() -> Photo {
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

    pub fn fiche_voisine(id: &str, nord: f64) -> Photo {
        Photo {
            id: id.to_owned(),
            position: au_nord(nord),
            fournisseurs: vec![PRODUCTEUR_CD21.to_owned()],
            ..fiche_a_360(Some(0.0))
        }
    }

    pub fn image_unie() -> Arc<Image> {
        Arc::new(Image {
            largeur: 4,
            hauteur: 2,
            rgba: vec![255; 4 * 4 * 2],
        })
    }

    pub fn voisines_pretes(fiches: Vec<Photo>) -> Voisines {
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
}

#[cfg(test)]
mod tests {
    use coeur::dessus::pose::poser;
    use coeur::dessus::raccords::{Recalage, Refus, VoisineRecalee};
    use services::panoramax::{Projection, Voisine as Lien};

    use super::essais::*;
    use super::*;
    use crate::dessus::raccords_dessus::Issue;
    use crate::photo::voisines::PhotoPrete;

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
        }
    }

    /// Recalage décidé sans être retenu : les tuiles HD des voisines peuvent se demander.
    fn decide() -> Avancement {
        Avancement::Termine(Issue::Interrompu)
    }

    /// Met à jour `etat` avec la photo affichée `fiche`, le recalage décidé sans être retenu.
    fn avancer(
        etat: &mut VoisinesDessus,
        fiche: &Photo,
        voisines: &mut Voisines,
        voulues: bool,
        resultats: Vec<Resultat>,
    ) {
        avancer_avec(etat, fiche, voisines, voulues, resultats, &decide());
    }

    /// Met à jour `etat` avec la photo affichée `fiche` et l'avancement du recalage `avancement`.
    fn avancer_avec(
        etat: &mut VoisinesDessus,
        fiche: &Photo,
        voisines: &mut Voisines,
        voulues: bool,
        resultats: Vec<Resultat>,
        avancement: &Avancement,
    ) {
        let usages = Usages {
            vue: voulues,
            photo: false,
        };
        avancer_pour(etat, fiche, voisines, usages, resultats, avancement);
    }

    /// Comme [`avancer_avec`], pour les images `usages`.
    fn avancer_pour(
        etat: &mut VoisinesDessus,
        fiche: &Photo,
        voisines: &mut Voisines,
        usages: Usages,
        resultats: Vec<Resultat>,
        avancement: &Avancement,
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
        etat.mettre_a_jour(usages, Some(&affichee), voisines, 2048, resultats);
        etat.utiliser(&affichee, avancement, Reglage::default());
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
    fn les_tuiles_d_avance_sont_celles_que_demande_ensuite_la_photo_suivante() {
        let lien = |id: &str, nord| {
            Some(services::panoramax::Voisine {
                id: id.to_owned(),
                position: au_nord(nord),
            })
        };
        // Un gabarit par photo : l'adresse d'une tuile dit de quelle photo elle vient.
        let avec_gabarit = |mut fiche: Photo| {
            let grille = fiche.grille.as_mut().expect("grille");
            grille.gabarit = format!("{}/{{TileCol}}/{{TileRow}}", fiche.id);
            fiche
        };
        let affichee = avec_gabarit(fiche_affichee());
        let suivante = avec_gabarit(Photo {
            precedente: lien("affichee", 0.0),
            suivante: lien("loin", 10.0),
            ..fiche_voisine("suiv", 5.0)
        });
        let mut voisines = voisines_pretes(vec![
            affichee.clone(),
            avec_gabarit(fiche_voisine("prec", -5.0)),
            suivante.clone(),
            avec_gabarit(fiche_voisine("loin", 10.0)),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &affichee, &mut voisines, true, Vec::new());
        let d_avance = etat.adresses_d_avance(&affichee, &mut voisines);

        let mut ensuite = VoisinesDessus::default();
        avancer(&mut ensuite, &suivante, &mut voisines, true, Vec::new());
        assert!(!ensuite.demandes().is_empty());
        for demande in ensuite.demandes() {
            assert!(d_avance.contains(&demande.url), "{}", demande.url);
        }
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
        etat.prendre_les_envois();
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
        etat.mettre_a_jour(Usages::default(), None, &mut voisines, 2048, Vec::new());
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
        assert_eq!(etat.cles()[rang(cote)].images_hd, 0, "pas encore envoyée");
    }

    /// Recalage retenu qui déplace de 0,3 m vers l'est chaque voisine de `origine` et leur donne une hauteur de 2,5 m.
    fn retenu_pour(origine: &[(PointLocal, PoseDessus)]) -> Avancement {
        let voisines: Vec<VoisineRecalee> = origine
            .iter()
            .map(|(position, pose)| VoisineRecalee {
                position: PointLocal {
                    est: position.est + 0.3,
                    ..*position
                },
                pose: PoseDessus {
                    hauteur: 2.5,
                    ..*pose
                },
            })
            .collect();
        let deformations = (0..voisines.len())
            .map(|_| Arc::new(ChampDeformation::nul()))
            .collect();
        Avancement::Termine(Issue::Retenu(Arc::new(Recalage {
            affichee: PoseDessus {
                hauteur: 2.6,
                ..poser(&connu())
            },
            voisines,
            corrections: Vec::new(),
            ecart_avant: 0.07,
            ecart_apres: 0.03,
            mesures: 0,
            mesures_faites: 0,
            dispersion: 0.0,
            ecarts_restants: Vec::new(),
            deformations,
            seule_voisine: None,
        })))
    }

    fn origines(etat: &VoisinesDessus) -> Vec<(PointLocal, PoseDessus)> {
        etat.a_recaler()
            .iter()
            .map(|photo| (photo.position, photo.pose))
            .collect()
    }

    #[test]
    fn case_decochee_les_voisines_sont_tenues_pour_le_recalage_sans_dessin_ni_demande() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, false, Vec::new());
        let ids: Vec<String> = etat.a_recaler().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["prec", "suiv"]);
        assert!(etat.demandes().is_empty());
        assert!(etat.cles().is_empty());
        assert!(etat.dessinables().is_empty());
        assert!(etat.cotes_tenus().is_empty());
        assert!(!etat.envois_en_attente());
        assert!(etat.prendre_les_envois().is_empty());
        // Cocher crée le dessin, sans repartir de zéro pour le recalage
        let avant = origines(&etat);
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert_eq!(etat.cotes_tenus(), [Cote::Precedente, Cote::Suivante]);
        assert!(etat.envois_en_attente());
        assert!(!etat.demandes().is_empty());
        assert_eq!(origines(&etat), avant);
        // Décocher retire le dessin et les demandes
        avancer(&mut etat, &fiche, &mut voisines, false, Vec::new());
        assert!(etat.cotes_tenus().is_empty() && etat.demandes().is_empty());
        assert_eq!(etat.a_recaler().len(), 2);
    }

    #[test]
    fn aucune_tuile_de_la_vue_n_est_demandee_avant_la_decision_du_recalage() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        for attente in [Avancement::EnAttente, Avancement::Calcul] {
            avancer_avec(&mut etat, &fiche, &mut voisines, true, Vec::new(), &attente);
            assert!(etat.demandes().is_empty(), "{attente:?}");
            assert!(!etat.hd_en_cours());
            assert_eq!(etat.cotes_tenus().len(), 2, "la SD se dessine déjà");
        }
        // Retenu, refusé, interrompu : décidé
        let retenu = retenu_pour(&origines(&etat));
        let refuse = Avancement::Termine(Issue::Refuse(Refus::BordSansMesures));
        for decidee in [retenu, refuse, decide()] {
            let mut etat = VoisinesDessus::default();
            avancer_avec(&mut etat, &fiche, &mut voisines, true, Vec::new(), &decidee);
            assert!(!etat.demandes().is_empty(), "{decidee:?}");
            assert!(etat.hd_en_cours());
        }
    }

    #[test]
    fn la_visionneuse_demande_ses_tuiles_sans_attendre_le_recalage() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut demandees = |vue, avancement: &Avancement| {
            let mut etat = VoisinesDessus::default();
            let usages = Usages { vue, photo: true };
            avancer_pour(
                &mut etat,
                &fiche,
                &mut voisines,
                usages,
                Vec::new(),
                avancement,
            );
            etat.demandes().to_vec()
        };
        let de_la_photo = demandees(false, &decide());
        assert!(!de_la_photo.is_empty());
        for attente in [Avancement::EnAttente, Avancement::Calcul] {
            for vue in [false, true] {
                assert_eq!(demandees(vue, &attente), de_la_photo, "{attente:?}, {vue}");
            }
        }
    }

    #[test]
    fn la_decision_apres_la_creation_demande_les_tuiles_avec_les_poses_en_usage() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer_avec(
            &mut etat,
            &fiche,
            &mut voisines,
            true,
            Vec::new(),
            &Avancement::Calcul,
        );
        let retenu = retenu_pour(&origines(&etat));
        avancer_avec(&mut etat, &fiche, &mut voisines, true, Vec::new(), &retenu);
        assert!(!etat.demandes().is_empty());
        assert!(etat.cles().iter().all(|cle| cle.pose.hauteur == 2.5));
    }

    #[test]
    fn la_correction_va_a_la_bonne_voisine_et_les_poses_d_origine_restent() {
        let mut fiche = fiche_affichee();
        fiche.precedente = None;
        let mut voisines = voisines_pretes(vec![fiche_voisine("suiv", 5.0)]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        let avant = origines(&etat);
        assert_eq!(avant.len(), 1);
        let retenu = retenu_pour(&avant);
        avancer_avec(&mut etat, &fiche, &mut voisines, true, Vec::new(), &retenu);
        // La suivante, seule tenue, reçoit la correction : position décalée et hauteur 2,5 m
        let cles = etat.cles();
        assert_eq!(cles.len(), 1);
        assert_eq!(cles[0].id, "suiv");
        assert_eq!(cles[0].pose.hauteur, 2.5);
        assert!((cles[0].position.est - avant[0].0.est - 0.3).abs() < 1e-12);
        // Le recalage repart toujours de l'origine : rien n'a bougé pour lui, même répété
        avancer_avec(&mut etat, &fiche, &mut voisines, true, Vec::new(), &retenu);
        assert_eq!(origines(&etat), avant);
        // Sans recalage retenu, les poses reviennent à celles d'origine
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        assert_eq!(etat.cles()[0].pose, avant[0].1);
        assert_eq!(etat.cles()[0].position, avant[0].0);
    }

    #[test]
    fn un_recalage_pour_d_autres_voisines_est_ignore() {
        let fiche = fiche_affichee();
        let mut voisines = voisines_pretes(vec![
            fiche_voisine("prec", -5.0),
            fiche_voisine("suiv", 5.0),
        ]);
        let mut etat = VoisinesDessus::default();
        avancer(&mut etat, &fiche, &mut voisines, true, Vec::new());
        let avant = origines(&etat);
        let pour_une_seule = retenu_pour(&avant[..1]);
        avancer_avec(
            &mut etat,
            &fiche,
            &mut voisines,
            true,
            Vec::new(),
            &pour_une_seule,
        );
        assert!(etat.cles().iter().all(|cle| cle.pose.hauteur != 2.5));
    }
}
