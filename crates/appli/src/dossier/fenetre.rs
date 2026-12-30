// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fenêtre de choix des parties d'un dossier de travail à reprendre : une case par partie, avec ce qu'elle fera. Seule la
//! couche SIG remplace du travail en cours : elle est alors décochée d'avance.

use std::path::PathBuf;

use eframe::egui::{Align, Button, Context, Id, Label, Layout, Modal, RichText, Ui, vec2};
use geo::departements::Departement;

use crate::boite::fiche::{bouton_bleu, gras};
use crate::dossier::format::Dossier;
use crate::enregistrer_sous::nom_du_fichier;
use crate::favoris::{Favori, Favoris};
use crate::filtres::Filtres;
use crate::mesures::mesure_hauteur::SessionHauteur;
use crate::sig::SessionSig;
use crate::sig::couche_de_dossier::CoucheGardee;

const LARGEUR: f32 = 440.0;
const REPRENDRE: &str = "Reprendre";

/// Le travail en cours, que la reprise complète ou remplace.
pub struct TravailEnCours<'a> {
    pub mesures: &'a SessionHauteur,
    pub sig: &'a SessionSig,
    /// Une opération en cours interdit de changer la couche.
    pub couche_occupee: bool,
    pub favoris: &'a Favoris,
    pub filtres: &'a Filtres,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Partie {
    Mesures,
    Simulation,
    Couche,
    Favoris,
    Vue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Etat {
    AuChoix,
    DejaLa,
    Refusee,
}

/// Une case de la fenêtre.
#[derive(Debug)]
struct Proposition {
    partie: Partie,
    texte: String,
    effet: String,
    cochee: bool,
    etat: Etat,
    /// Une part du dossier est laissée de côté au profit de ce qui est déjà là.
    incomplete: bool,
}

impl Proposition {
    fn new(partie: Partie, texte: String, effet: String, cochee: bool) -> Self {
        Self {
            partie,
            texte,
            effet,
            cochee,
            etat: Etat::AuChoix,
            incomplete: false,
        }
    }

    fn deja_la(partie: Partie, texte: String, raison: &str) -> Self {
        Self {
            etat: Etat::DejaLa,
            ..Self::new(partie, texte, raison.to_owned(), false)
        }
    }

    fn refusee(partie: Partie, texte: String, raison: String) -> Self {
        Self {
            etat: Etat::Refusee,
            ..Self::new(partie, texte, raison, false)
        }
    }

    fn illisible(partie: Partie, texte: &str, raison: &str) -> Self {
        Self::refusee(partie, texte.to_owned(), format!("Illisible : {raison}"))
    }

    fn est_reprise(&self) -> bool {
        self.etat == Etat::AuChoix && self.cochee
    }
}

/// Un dossier lu, et ce que l'utilisateur en reprend.
pub struct Choix {
    pub chemin: PathBuf,
    pub dossier: Dossier,
    propositions: Vec<Proposition>,
}

/// Réponse de la fenêtre.
#[derive(Debug, PartialEq, Eq)]
pub enum Reponse {
    EnAttente,
    Annulee,
    Reprendre,
}

impl Choix {
    /// Erreur si le dossier n'a rien à reprendre.
    pub fn new(
        chemin: PathBuf,
        dossier: Dossier,
        en_cours: &TravailEnCours<'_>,
    ) -> Result<Self, String> {
        let propositions: Vec<Proposition> = [
            proposer_les_mesures(&dossier, en_cours),
            proposer_la_simulation(&dossier, en_cours),
            proposer_la_couche(&dossier, en_cours),
            proposer_les_favoris(&dossier, en_cours),
            proposer_la_vue(&dossier, en_cours),
        ]
        .into_iter()
        .flatten()
        .collect();
        if propositions.is_empty() {
            let nom = nom_du_fichier(&chemin);
            return Err(format!("« {nom} » est vide : rien à reprendre"));
        }
        Ok(Self {
            chemin,
            dossier,
            propositions,
        })
    }

    pub fn est_reprise(&self, partie: Partie) -> bool {
        self.propositions
            .iter()
            .any(|p| p.partie == partie && p.est_reprise())
    }

    pub fn est_deja_la(&self, partie: Partie) -> bool {
        self.propositions
            .iter()
            .any(|p| p.partie == partie && p.etat == Etat::DejaLa)
    }

    /// Vrai si rien du dossier ne manquera ici : l'enregistrer au même endroit n'en perdra rien.
    pub fn tout_est_repris(&self) -> bool {
        self.propositions
            .iter()
            .all(|p| !p.incomplete && (p.etat == Etat::DejaLa || p.est_reprise()))
    }

    /// Message de fin : ce qui a été repris.
    pub fn bilan(&self) -> String {
        let reprises: Vec<String> = self
            .propositions
            .iter()
            .filter(|p| p.est_reprise())
            .map(|p| {
                p.texte
                    .replacen("Couche", "couche", 1)
                    .replacen("Simulation", "simulation", 1)
                    .replacen("Photo", "photo", 1)
            })
            .collect();
        format!(
            "Repris de « {} » : {}",
            nom_du_fichier(&self.chemin),
            reprises.join(", ")
        )
    }

    pub fn afficher(&mut self, contexte: &Context) -> Reponse {
        let fenetre = Modal::new(Id::unique("choix_du_dossier")).show(contexte, |ui| {
            ui.set_width(LARGEUR);
            ui.label(gras("Reprendre un dossier de travail"));
            ui.add_space(4.0);
            ui.add(Label::new(self.presentation()).wrap());
            for proposition in &mut self.propositions {
                ui.add_space(8.0);
                afficher_la_case(ui, proposition);
            }
            ui.add_space(12.0);
            let une_cochee = self.propositions.iter().any(Proposition::est_reprise);
            afficher_les_boutons(ui, une_cochee)
        });
        match fenetre.inner {
            Reponse::EnAttente if fenetre.should_close() => Reponse::Annulee,
            reponse => reponse,
        }
    }

    fn presentation(&self) -> String {
        let jour = self
            .dossier
            .jour
            .as_ref()
            .map(|jour| format!(", enregistré le {jour}"))
            .unwrap_or_default();
        let nom = nom_du_fichier(&self.chemin);
        format!("« {nom} »{jour}. Parties à reprendre :")
    }
}

fn afficher_la_case(ui: &mut Ui, proposition: &mut Proposition) {
    ui.add_enabled_ui(proposition.etat == Etat::AuChoix, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = 0.0;
        ui.checkbox(&mut proposition.cochee, &proposition.texte);
        let retrait = ui.spacing().icon_width + ui.spacing().icon_spacing;
        ui.horizontal(|ui| {
            ui.add_space(retrait);
            ui.add(Label::new(RichText::new(&proposition.effet).small().weak()).wrap());
        });
    });
}

fn afficher_les_boutons(ui: &mut Ui, une_cochee: bool) -> Reponse {
    let taille = vec2(LARGEUR, ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(taille, Layout::right_to_left(Align::Center), |ui| {
        let reprendre = ui
            .add_enabled(une_cochee, bouton_bleu(REPRENDRE))
            .on_disabled_hover_text("Cochez au moins une partie");
        if reprendre.clicked() {
            Reponse::Reprendre
        } else if ui.add(Button::new("Annuler")).clicked() {
            Reponse::Annulee
        } else {
            Reponse::EnAttente
        }
    })
    .inner
}

fn proposer_les_mesures(dossier: &Dossier, en_cours: &TravailEnCours<'_>) -> Option<Proposition> {
    const PARTIE: Partie = Partie::Mesures;
    let mesures = match dossier.mesures.as_ref()? {
        Ok(mesures) => mesures,
        Err(raison) => return Some(Proposition::illisible(PARTIE, "Mesures", raison)),
    };
    let nombre = mesures.nombre();
    let texte = match nombre {
        0 => "Réglages des profils en travers".to_owned(),
        n => compter(n, "mesure"),
    };
    let nouvelles = en_cours.mesures.nombre_de_nouvelles(mesures);
    let proposition = match (nouvelles, en_cours.mesures.manque_de_reglages(mesures)) {
        (0, false) if nombre == 0 => Proposition::deja_la(PARTIE, texte, "Profils déjà réglés ici"),
        (0, false) => Proposition::deja_la(PARTIE, texte, "Déjà dans vos mesures"),
        (0, true) if nombre > 0 => {
            let effet = "Seuls les réglages des profils s'ajouteront".to_owned();
            Proposition::new(PARTIE, texte, effet, true)
        }
        _ => {
            let effet = ajout("vos mesures", nombre - nouvelles);
            Proposition::new(PARTIE, texte, effet, true)
        }
    };
    Some(Proposition {
        incomplete: en_cours.mesures.contredit_des_reglages(mesures),
        ..proposition
    })
}

/// Une photo déjà simulée ici serait remplacée : la case est alors décochée d'avance.
fn proposer_la_simulation(dossier: &Dossier, en_cours: &TravailEnCours<'_>) -> Option<Proposition> {
    const PARTIE: Partie = Partie::Simulation;
    let gardee = match dossier.simulation.as_ref()? {
        Ok(gardee) => gardee,
        Err(raison) => return Some(Proposition::illisible(PARTIE, "Simulation", raison)),
    };
    let nombre = gardee.nombre_de_photos();
    let texte = format!("Simulation ({})", compter(nombre, "photo"));
    let proposition = match en_cours.mesures.simulation.deja_simulees(gardee) {
        (identiques, 0) if identiques == nombre => Proposition::deja_la(PARTIE, texte, "Déjà ici"),
        (identiques, 0) => {
            let effet = ajout("vos simulations", identiques);
            Proposition::new(PARTIE, texte, effet, true)
        }
        (_, autres) => {
            let effet = format!("Remplacera la simulation de {}", compter(autres, "photo"));
            Proposition::new(PARTIE, texte, effet, false)
        }
    };
    Some(proposition)
}

fn proposer_la_couche(dossier: &Dossier, en_cours: &TravailEnCours<'_>) -> Option<Proposition> {
    const PARTIE: Partie = Partie::Couche;
    let couche = match dossier.couche.as_ref()? {
        Ok(couche) => couche,
        Err(raison) => return Some(Proposition::illisible(PARTIE, "Couche SIG", raison)),
    };
    let texte = texte_de_la_couche(couche);
    if en_cours.couche_occupee {
        let raison = "Une opération est en cours sur votre couche : rouvrez le dossier ensuite";
        return Some(Proposition::refusee(PARTIE, texte, raison.to_owned()));
    }
    let effet = match en_cours.sig.couche() {
        None => "Deviendra votre couche SIG".to_owned(),
        Some(mienne) if mienne.modifiee => format!(
            "Remplacera votre couche « {} », dont les modifications non enregistrées seront perdues",
            mienne.nom
        ),
        Some(mienne) => format!("Remplacera votre couche « {} »", mienne.nom),
    };
    let cochee = en_cours.sig.couche().is_none();
    Some(Proposition::new(PARTIE, texte, effet, cochee))
}

fn proposer_les_favoris(dossier: &Dossier, en_cours: &TravailEnCours<'_>) -> Option<Proposition> {
    const PARTIE: Partie = Partie::Favoris;
    let favoris = match dossier.favoris.as_ref()? {
        Ok(favoris) => favoris,
        Err(raison) => return Some(Proposition::illisible(PARTIE, "Favoris", raison)),
    };
    let texte = compter(favoris.nombre(), "favori");
    let connus = favoris
        .liste()
        .iter()
        .filter(|favori| en_cours.favoris.contient(&favori.id))
        .count();
    let proposition = if connus == favoris.nombre() {
        Proposition::deja_la(PARTIE, texte, "Déjà dans vos favoris")
    } else {
        Proposition::new(PARTIE, texte, ajout("vos favoris", connus), true)
    };
    // Un favori connu garde son titre d'ici.
    let autre_titre = |favori: &Favori| {
        let mut miens = en_cours.favoris.liste().iter();
        miens.any(|mien| mien.id == favori.id && mien.titre != favori.titre)
    };
    Some(Proposition {
        incomplete: favoris.liste().iter().any(autre_titre),
        ..proposition
    })
}

/// La photo se rouvre dans son département et son instance : ailleurs, elle serait refusée.
fn proposer_la_vue(dossier: &Dossier, en_cours: &TravailEnCours<'_>) -> Option<Proposition> {
    let vue = dossier.vue.as_ref()?;
    let filtres = en_cours.filtres;
    let mut effet = "Rouverte dans la même direction".to_owned();
    if let Some(departement) = Departement::trouver(&vue.departement)
        && departement != filtres.departement
    {
        effet += &format!(" ; le département deviendra {}", departement.nom);
    }
    if filtres.instance_sure(vue.instance.as_deref()) != filtres.instance {
        effet += " ; l'instance Panoramax changera";
    }
    let texte = "Photo ouverte".to_owned();
    Some(Proposition::new(Partie::Vue, texte, effet, true))
}

/// Effet d'une partie qui s'ajoute, dont `connus` éléments sont déjà là.
fn ajout(ou: &str, connus: usize) -> String {
    match connus {
        0 => format!("En plus de {ou}"),
        n => format!("En plus de {ou}, sauf {n} déjà là"),
    }
}

fn texte_de_la_couche(couche: &CoucheGardee) -> String {
    let objets = compter(couche.nombre(), "objet");
    format!("Couche SIG « {} » ({objets})", couche.nom())
}

fn compter(nombre: usize, nom: &str) -> String {
    let pluriel = if nombre > 1 { "s" } else { "" };
    format!("{nombre} {nom}{pluriel}")
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Pos2, RawInput, Rect};

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};
    use crate::dossier::format::essais::{PHOTO, dossier_complet, favoris};
    use crate::mesures::seance::essais::session_de_la_version_1;
    use crate::profil::Recalage;
    use crate::sig::couche_de_dossier::essais::session_avec_reglages;

    #[derive(Default)]
    struct Travail {
        mesures: SessionHauteur,
        sig: SessionSig,
        couche_occupee: bool,
        favoris: Favoris,
        filtres: Filtres,
    }

    impl Travail {
        fn choix(&self, texte: &str) -> Result<Choix, String> {
            Choix::new(
                "/a/d.visura".into(),
                Dossier::lire(texte).unwrap(),
                &TravailEnCours {
                    mesures: &self.mesures,
                    sig: &self.sig,
                    couche_occupee: self.couche_occupee,
                    favoris: &self.favoris,
                    filtres: &self.filtres,
                },
            )
        }
    }

    fn reprises(choix: &Choix) -> Vec<Partie> {
        let propositions = choix.propositions.iter();
        propositions
            .filter(|p| p.est_reprise())
            .map(|p| p.partie)
            .collect()
    }

    fn effets(choix: &Choix) -> Vec<&str> {
        choix
            .propositions
            .iter()
            .map(|p| p.effet.as_str())
            .collect()
    }

    #[test]
    fn sans_travail_en_cours_tout_est_coche() {
        let choix = Travail::default().choix(&dossier_complet()).unwrap();
        assert_eq!(reprises(&choix).len(), 4);
        assert!(choix.tout_est_repris());
        assert_eq!(
            effets(&choix),
            [
                "En plus de vos mesures",
                "Deviendra votre couche SIG",
                "En plus de vos favoris",
                "Rouverte dans la même direction ; le département deviendra Jura ; \
                 l'instance Panoramax changera",
            ]
        );
        assert_eq!(
            choix.bilan(),
            "Repris de « d.visura » : 3 mesures, couche SIG « essai » (2 objets), 1 favori, photo ouverte"
        );
    }

    #[test]
    fn seule_la_couche_qui_en_remplacerait_une_est_decochee() {
        let mut travail = Travail {
            sig: session_avec_reglages(),
            ..Travail::default()
        };
        let choix = travail.choix(&dossier_complet()).unwrap();
        assert_eq!(
            reprises(&choix),
            [Partie::Mesures, Partie::Favoris, Partie::Vue]
        );
        assert!(!choix.tout_est_repris());
        assert_eq!(effets(&choix)[1], "Remplacera votre couche « essai »");
        travail.sig.couche_mut().unwrap().marquer_modifiee();
        let choix = travail.choix(&dossier_complet()).unwrap();
        assert!(effets(&choix)[1].ends_with("modifications non enregistrées seront perdues"));
    }

    #[test]
    fn ce_qui_est_deja_la_n_est_pas_repris_et_ne_manque_pas() {
        let travail = Travail {
            mesures: session_de_la_version_1(),
            favoris: favoris(&[PHOTO]),
            ..Travail::default()
        };
        let choix = travail.choix(&dossier_complet()).unwrap();
        assert_eq!(reprises(&choix), [Partie::Couche, Partie::Vue]);
        assert!(choix.tout_est_repris());
    }

    #[test]
    fn des_reglages_de_profils_absents_d_ici_se_reprennent_meme_sans_mesure_nouvelle() {
        let mut travail = Travail {
            mesures: session_de_la_version_1(),
            ..Travail::default()
        };
        let mesures = &mut travail.mesures.mesures;
        let reglage = mesures.recalages().de("a");
        assert!(!reglage.est_automatique());
        mesures.recaler_le_profil("a", Recalage::default(), 1);
        let choix = travail.choix(&dossier_complet()).unwrap();
        assert!(choix.est_reprise(Partie::Mesures));
        assert_eq!(
            effets(&choix)[0],
            "Seuls les réglages des profils s'ajouteront"
        );
        let Some(Ok(gardees)) = choix.dossier.mesures else {
            panic!("mesures illisibles");
        };
        travail.mesures.ajouter_du_dossier(gardees);
        assert_eq!(travail.mesures.mesures.recalages().de("a"), reglage);
    }

    /// Le dossier garde alors un réglage ou un titre que rien ici ne contient : ne pas proposer de le remplacer.
    #[test]
    fn un_reglage_ou_un_titre_different_n_est_pas_tout_repris() {
        let mut regle = Travail {
            mesures: session_de_la_version_1(),
            ..Travail::default()
        };
        let mut reglage = regle.mesures.mesures.recalages().de("a");
        reglage.bords.gauche = Some(-4.5);
        regle.mesures.mesures.recaler_le_profil("a", reglage, 1);
        assert!(!regle.choix(&dossier_complet()).unwrap().tout_est_repris());

        let mut renomme = Travail {
            favoris: favoris(&[PHOTO]),
            ..Travail::default()
        };
        renomme.favoris.renommer(PHOTO, "Mon pont");
        assert!(!renomme.choix(&dossier_complet()).unwrap().tout_est_repris());
    }

    #[test]
    fn une_partie_illisible_ou_une_couche_occupee_ne_se_coche_pas() {
        let travail = Travail {
            couche_occupee: true,
            ..Travail::default()
        };
        let texte = dossier_complet().replace("visura/mesures", "autre");
        let choix = travail.choix(&texte).unwrap();
        assert_eq!(reprises(&choix), [Partie::Favoris, Partie::Vue]);
        assert!(effets(&choix)[0].starts_with("Illisible : "));
        assert!(!choix.tout_est_repris());
    }

    #[test]
    fn la_simulation_n_est_decochee_que_si_elle_en_remplacerait_une() {
        use crate::simulation::essais::scene_de;

        let gardee = scene_de(PHOTO).0.a_garder().unwrap().unwrap();
        let texte = format!(r#"{{"format":"visura/dossier","version":1,"simulation":{gardee}}}"#);
        let avec = |simulation| {
            let mut travail = Travail::default();
            travail.mesures.simulation = simulation;
            travail.choix(&texte).unwrap()
        };
        let neuf = avec(Default::default());
        assert_eq!(neuf.propositions[0].texte, "Simulation (1 photo)");
        assert_eq!(effets(&neuf), ["En plus de vos simulations"]);
        assert!(neuf.est_reprise(Partie::Simulation));
        assert_eq!(
            neuf.bilan(),
            "Repris de « d.visura » : simulation (1 photo)"
        );

        let pareil = avec(scene_de(PHOTO).0);
        assert_eq!(effets(&pareil), ["Déjà ici"]);
        assert!(pareil.est_deja_la(Partie::Simulation) && pareil.tout_est_repris());

        let mut autre = scene_de(PHOTO).0;
        autre.regler_le_decalage(1.0);
        let autre = avec(autre);
        assert_eq!(effets(&autre), ["Remplacera la simulation de 1 photo"]);
        assert!(!autre.est_reprise(Partie::Simulation) && !autre.tout_est_repris());
    }

    #[test]
    fn un_dossier_vide_est_refuse() {
        let choix = Travail::default().choix(r#"{"format":"visura/dossier","version":1}"#);
        assert_eq!(
            choix.err().as_deref(),
            Some("« d.visura » est vide : rien à reprendre")
        );
    }

    #[test]
    fn la_fenetre_rend_le_choix_et_grise_reprendre_sans_case_cochee() {
        fn image(
            contexte: &Context,
            choix: &mut Choix,
            events: Vec<Event>,
        ) -> (Reponse, Vec<eframe::egui::epaint::ClippedShape>) {
            let mut reponse = Reponse::EnAttente;
            let entree = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                reponse = choix.afficher(&ui.ctx().clone());
            });
            sortie.textures_delta.clear();
            (reponse, sortie.shapes)
        }
        let contexte = Context::default();
        let mut choix = Travail::default().choix(&dossier_complet()).unwrap();
        for attendue in [Reponse::Reprendre, Reponse::EnAttente] {
            // La fenêtre prend sa taille à la première image
            image(&contexte, &mut choix, Vec::new());
            let (_, formes) = image(&contexte, &mut choix, Vec::new());
            let bouton = centre_du_texte(&formes, REPRENDRE);
            let appui = vec![Event::PointerMoved(bouton), clic(bouton, true)];
            image(&contexte, &mut choix, appui);
            let (reponse, _) = image(&contexte, &mut choix, vec![clic(bouton, false)]);
            assert_eq!(reponse, attendue);
            for proposition in &mut choix.propositions {
                proposition.cochee = false;
            }
        }
    }
}
