// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Saisie des panneaux à texte (`docs/SIMULATION.md` § 3.13) : le dessin en grand, où l'on clique la partie à modifier,
//! puis la carte de cette partie seule.
//!
//! La carte travaille sur un brouillon, pris en compte à la touche Entrée ou quand un champ perd la main, et tout de
//! suite pour les cases et les boutons ; une pause dans la frappe la montre sur le dessin sans toucher aux champs. Une saisie changée et acceptée donne un autre dessin, que le seul panneau
//! choisi porte alors : « Annuler » n'a rien de propre à faire. Refusée, elle reste dans le brouillon. Une ville ou une
//! partie ajoutée attend son nom : ce bouton-là ne valide rien.

mod apercu;
mod commandes;
mod directions;
mod formulaire;
mod localisation;
mod parties;
mod presignalisation;

use std::time::{Duration, Instant};

/// Délai après la dernière frappe avant de la montrer sur le dessin.
const DELAI_VALIDATION: Duration = Duration::from_millis(500);

use coeur::simulation::direction::{PanneauCompose, valeur_km};
use coeur::simulation::objets::{Dessin, Objet, Panneau};
use eframe::egui::{Align, ComboBox, Context, Id, Layout, Rect, Ui, pos2};
use interface::theme::nombre;

use self::formulaire::{Formulaire, titre_de_carte};
use crate::simulation::Simulation;
use crate::simulation::catalogue::Geste;
use crate::simulation::import;
use crate::simulation::panneau_composants::{aide, carte, vigilance};

/// La saisie en cours du dessin porté à la place `place` d'un support.
pub(super) struct Brouillon {
    photo: String,
    /// Rang du panneau dans les objets.
    objet: usize,
    place: usize,
    /// Rang du dessin dont le brouillon est parti.
    pub(super) dessin: u32,
    saisie: PanneauCompose,
    refus: Option<String>,
    /// Le refus vient d'arriver : le panneau défile jusqu'à lui.
    montrer_le_refus: bool,
    /// Champ modifié dont la saisie n'est pas encore prise en compte.
    en_frappe: Option<Id>,
    /// Instant de la dernière frappe que le dessin ne montre pas encore.
    derniere_frappe: Option<Instant>,
    /// Le dessin de la dernière pause de la frappe en cours.
    pause: Option<Pause>,
}

/// Ce qu'une pause a laissé : la suite de la même frappe le remplace.
#[derive(Clone, Copy)]
struct Pause {
    /// Numéro du geste qu'elle a fait.
    geste: Option<u64>,
    /// Son dessin n'existait pas avant elle.
    dessin_neuf: bool,
}

/// La partie que l'on modifie. Elle survit aux changements de dessin : chaque saisie acceptée en donne un nouveau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Choix {
    objet: usize,
    place: usize,
    partie: usize,
    /// La partie vient d'être ajoutée : son nom prend la main à l'image qui la montre.
    a_saisir: bool,
}

fn hauteur_de(saisie: &mut PanneauCompose) -> &mut f64 {
    match saisie {
        PanneauCompose::Agglomeration { hauteur, .. }
        | PanneauCompose::LieuDit { hauteur, .. }
        | PanneauCompose::Fleches { hauteur, .. }
        | PanneauCompose::Hameaux { hauteur, .. }
        | PanneauCompose::Carrefour { hauteur, .. }
        | PanneauCompose::Presignalisation { hauteur, .. } => hauteur,
    }
}

/// « 62,5 mm ».
fn texte_de_la_hauteur(hauteur: f64) -> String {
    let decimales = usize::from(hauteur.fract() != 0.0);
    format!("{} mm", nombre(hauteur, decimales))
}

/// « d974 » s'écrit « D 974 ».
fn numero_de_route(saisi: &str) -> String {
    let saisi = saisi.trim();
    let mut lettres = saisi.chars();
    match lettres.next() {
        Some(initiale) if initiale.is_ascii_alphabetic() => {
            let reste = lettres.as_str();
            let blanc = if reste.starts_with(|c: char| c.is_ascii_digit()) {
                " "
            } else {
                ""
            };
            format!("{}{blanc}{reste}", initiale.to_ascii_uppercase())
        }
        _ => saisi.to_owned(),
    }
}

/// Le numéro de la route, sur les panneaux qu'un cartouche peut surmonter.
fn route_de(saisie: &mut PanneauCompose) -> Option<&mut Option<String>> {
    match saisie {
        PanneauCompose::Agglomeration { route, .. }
        | PanneauCompose::Fleches { route, .. }
        | PanneauCompose::Presignalisation { route, .. } => Some(route),
        _ => None,
    }
}

/// Met des virgules aux distances et le numéro de la route en forme.
fn mettre_au_propre(saisie: &mut PanneauCompose) {
    if let Some(Some(route)) = route_de(saisie) {
        *route = numero_de_route(route);
    }
    let distances: Vec<&mut Option<String>> = match saisie {
        PanneauCompose::Fleches { lames, .. } => lames
            .iter_mut()
            .flat_map(|l| &mut l.mentions)
            .map(|m| &mut m.distance)
            .collect(),
        PanneauCompose::Hameaux { panneaux, .. } => panneaux
            .iter_mut()
            .flat_map(|p| &mut p.mentions)
            .map(|m| &mut m.distance)
            .collect(),
        PanneauCompose::Carrefour { distance, .. } => {
            *distance = distance.replace('.', ",");
            Vec::new()
        }
        _ => Vec::new(),
    };
    for distance in distances.into_iter().flatten() {
        *distance = distance.replace('.', ",");
    }
    // Sur EB10/EB20, normaliser la casse de la préposition de commune (« De », « DE LA », « D' »…).
    if let PanneauCompose::Agglomeration {
        commune: Some(commune),
        ..
    } = saisie
    {
        const PREPOSITIONS: [&str; 8] =
            ["de la ", "de l’", "de l'", "des ", "du ", "de ", "d’", "d'"];
        let trimmed = commune.trim_start();
        let bas = trimmed.to_lowercase();
        if let Some(prep) = PREPOSITIONS.iter().find(|p| bas.starts_with(*p)) {
            let suite = &trimmed[prep.len()..];
            *commune = format!("{prep}{suite}");
        }
    }
    // Sur D29, retirer un éventuel suffixe « km » et abaisser la hauteur à 62,5 mm dès 2 mentions.
    if let PanneauCompose::Hameaux { panneaux, hauteur } = saisie {
        let deux_mentions = panneaux.iter().any(|p| p.mentions.len() >= 2);
        if deux_mentions && *hauteur > 62.5 {
            *hauteur = 62.5;
        }
        for mention in panneaux.iter_mut().flat_map(|p| &mut p.mentions) {
            if let Some(distance) = &mut mention.distance {
                let t = distance.trim();
                let sans_unite = t
                    .strip_suffix("km")
                    .or_else(|| t.strip_suffix("KM"))
                    .or_else(|| t.strip_suffix("Km"))
                    .or_else(|| t.strip_suffix("kM"))
                    .unwrap_or(t)
                    .trim_end();
                *distance = sans_unite.to_owned();
            }
        }
    }
    // Sur une lame D21, les distances décroissent du haut vers le bas (IISR 5e partie, art. 81-1 § C) :
    // une ville saisie plus loin remonte automatiquement à sa place réglementaire.
    if let PanneauCompose::Fleches { lames, .. } = saisie {
        for lame in lames {
            let mut avec_km: Vec<(usize, f64)> = lame
                .mentions
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let km = m.distance.as_deref().map(str::trim).and_then(valeur_km)?;
                    Some((i, km))
                })
                .collect();
            if avec_km.windows(2).any(|w| w[1].1 > w[0].1) {
                let emplacements: Vec<usize> = avec_km.iter().map(|&(i, _)| i).collect();
                let mut ordre: Vec<(usize, f64)> = avec_km
                    .drain(..)
                    .enumerate()
                    .map(|(k, (_, km))| (k, km))
                    .collect();
                ordre.sort_by(|a, b| b.1.total_cmp(&a.1));
                let copie: Vec<_> = emplacements
                    .iter()
                    .map(|&i| lame.mentions[i].clone())
                    .collect();
                for (&dest, (src, _)) in emplacements.iter().zip(ordre) {
                    lame.mentions[dest] = copie[src].clone();
                }
            }
        }
    }
}

/// Les panneaux à texte du catalogue : code, nom et saisie de départ.
pub fn modeles_a_texte() -> [(&'static str, &'static str, PanneauCompose); 8] {
    let mut sortie = PanneauCompose::agglomeration();
    if let PanneauCompose::Agglomeration { sortie, .. } = &mut sortie {
        *sortie = true;
    }
    [
        (
            "EB10",
            "Entrée d'agglomération",
            PanneauCompose::agglomeration(),
        ),
        ("EB20", "Sortie d'agglomération", sortie),
        (
            "E31",
            "Lieu-dit, forêt, ouvrage",
            PanneauCompose::lieu_dit(),
        ),
        ("D21", "Flèches de direction", PanneauCompose::fleches()),
        ("D29", "Hameaux et fermes", PanneauCompose::hameaux()),
        ("D42b", "Avant un giratoire", PanneauCompose::giratoire()),
        ("D42a", "Avant un carrefour", PanneauCompose::carrefour()),
        (
            "D43",
            "Présignalisation",
            PanneauCompose::presignalisation(),
        ),
    ]
}

pub fn est_a_texte(simulation: &Simulation, dessin: Dessin) -> bool {
    match dessin {
        Dessin::Importe(rang) => simulation
            .importes()
            .get(rang as usize)
            .is_some_and(|d| d.compose.is_some()),
        Dessin::Modele(_) => false,
    }
}

/// Les places du support qui portent un panneau à texte, et leur dessin.
fn places_a_texte(simulation: &Simulation, objet: usize) -> Vec<(usize, u32)> {
    let Some(Objet::Panneau(panneau)) = simulation.objets().get(objet).map(|pose| pose.objet)
    else {
        return Vec::new();
    };
    panneau
        .dessins
        .iter()
        .enumerate()
        .filter_map(|(place, &dessin)| match dessin {
            Some(d @ Dessin::Importe(rang)) if est_a_texte(simulation, d) => Some((place, rang)),
            _ => None,
        })
        .collect()
}

/// La partie choisie du panneau de rang `objet` ; à défaut, la première du premier dessin à texte.
fn choix_sur(simulation: &Simulation, objet: usize, places: &[(usize, u32)]) -> Option<Choix> {
    let premiere = places.first()?.0;
    let choix = simulation
        .choix_du_texte
        .filter(|c| c.objet == objet && places.iter().any(|&(p, _)| p == c.place));
    Some(choix.unwrap_or(Choix {
        objet,
        place: premiere,
        partie: 0,
        a_saisir: false,
    }))
}

/// Le dessin et la carte de la partie choisie ; faux si le panneau de rang `objet` n'a pas de texte à saisir.
pub fn edition(ui: &mut Ui, simulation: &mut Simulation, objet: usize) -> bool {
    let places = places_a_texte(simulation, objet);
    let Some(mut choix) = choix_sur(simulation, objet, &places) else {
        return false;
    };
    let Some(Objet::Panneau(panneau)) = simulation.objets().get(objet).map(|pose| pose.objet)
    else {
        return false;
    };
    let avec_des_parties = places.iter().any(|&(place, rang)| {
        place == choix.place
            && simulation
                .importes()
                .get(rang as usize)
                .and_then(|d| d.compose.as_deref())
                .is_some_and(|s| parties::nombre(s).is_some())
    });
    let encadrer = avec_des_parties || places.len() > 1;
    let clic = apercu::dessins(ui, simulation, &panneau, &mut choix, encadrer);
    let dessin = places.iter().find(|&&(p, _)| p == choix.place);
    let brouillon =
        dessin.and_then(|&(place, rang)| simulation.prendre_le_brouillon(objet, place, rang));
    let Some(mut brouillon) = brouillon else {
        return true;
    };
    refus_et_taille(ui, simulation, &mut brouillon);

    let mut formulaire = Formulaire {
        cle: (objet, choix.place),
        en_frappe: brouillon.en_frappe,
        frappe_modifiee: false,
        a_valider: false,
        prendre_la_main: clic || std::mem::take(&mut choix.a_saisir),
        ajout: None,
    };
    ui.push_id(("texte", formulaire.cle), |ui| {
        editer(ui, &mut formulaire, &mut brouillon.saisie, &mut choix);
    });
    brouillon.en_frappe = formulaire.en_frappe;
    if formulaire.frappe_modifiee {
        brouillon.derniere_frappe = Some(Instant::now());
    }
    let pause_ecoulee = match brouillon.derniere_frappe {
        Some(t) => {
            let ecoule = t.elapsed();
            if ecoule >= DELAI_VALIDATION {
                true
            } else {
                ui.ctx().request_repaint_after(DELAI_VALIDATION - ecoule);
                false
            }
        }
        None => false,
    };
    let frappe = formulaire.ajout.is_some() && brouillon.en_frappe.is_some();
    let a_valider = formulaire.a_valider || frappe;
    if a_valider || pause_ecoulee {
        if a_valider {
            simulation.prendre_en_compte(&mut brouillon);
        } else {
            simulation.montrer_la_frappe(&mut brouillon);
        }
        // Le dessin, peint plus haut, a pu changer
        ui.ctx().request_repaint();
    }
    if let Some(ajout) = formulaire.ajout {
        if let Some(partie) = parties::ajouter(&mut brouillon.saisie, ajout) {
            choix.partie = partie;
            choix.a_saisir = true;
        }
        ui.ctx().request_repaint();
    }
    simulation.choix_du_texte = Some(choix);
    simulation.brouillons.push(brouillon);
    true
}

/// Sous le dessin : pourquoi la saisie est refusée, puis le code, la taille et « Changer… ».
fn refus_et_taille(ui: &mut Ui, simulation: &mut Simulation, brouillon: &mut Brouillon) {
    if let Some(refus) = &brouillon.refus {
        let haut = ui.cursor().min;
        vigilance(ui, refus);
        if std::mem::take(&mut brouillon.montrer_le_refus) {
            // Au milieu, le dessin reste en vue au-dessus de la raison
            let message = Rect::from_min_max(haut, pos2(haut.x, ui.cursor().top()));
            ui.scroll_to_rect(message, Some(Align::Center));
        }
    }
    let Some(dessin) = simulation.importes().get(brouillon.dessin as usize) else {
        return;
    };
    let code = dessin.compose.as_deref().map_or("", PanneauCompose::code);
    let [largeur, hauteur] = dessin.taille;
    let texte = format!("{code} · {} × {} m", nombre(largeur, 2), nombre(hauteur, 2));
    ui.horizontal(|ui| {
        aide(ui, &texte);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Changer…").clicked() {
                simulation.ouvrir_le_catalogue(Geste::Remplacer(brouillon.place));
            }
        });
    });
}

/// Le choix du type de carrefour, les onglets, la carte de la partie, puis ce qui vaut pour tout le panneau.
fn editer(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    saisie: &mut PanneauCompose,
    choix: &mut Choix,
) {
    if let PanneauCompose::Carrefour { giratoire, .. } = saisie {
        commandes::bascule(
            ui,
            formulaire,
            giratoire,
            [(false, "Carrefour"), (true, "Giratoire")],
        );
    }
    // Au-dessus des lames et des registres, comme sur le panneau
    if let Some(route) = route_de(saisie) {
        formulaire.route(ui, route);
    }
    let nombre_de_parties = parties::nombre(saisie);
    // Une partie ôtée ou une annulation : la choisie reste dans les bornes
    choix.partie = choix
        .partie
        .min(nombre_de_parties.unwrap_or(1).saturating_sub(1));
    if nombre_de_parties.is_some()
        && let Some(partie) = commandes::onglets(ui, formulaire, saisie, choix.partie)
    {
        choix.partie = partie;
        formulaire.prendre_la_main = true;
    }
    let rang = choix.partie;
    let place = parties::ordre(saisie)
        .iter()
        .position(|&i| i == rang)
        .unwrap_or(0);
    let titre = parties::titre(saisie, rang, place);
    let corbeille = nombre_de_parties
        .filter(|&n| n > 1)
        .map(|_| parties::libelle_du_retrait(saisie));
    let mut ote = false;
    carte(ui, false, |ui| {
        ui.push_id(("partie", rang), |ui| {
            ote = titre_de_carte(ui, &titre, corbeille);
            match saisie {
                PanneauCompose::Carrefour { .. } => {
                    presignalisation::branche(ui, formulaire, saisie, rang);
                }
                PanneauCompose::Presignalisation { .. } => {
                    presignalisation::registre(ui, formulaire, saisie, rang);
                }
                PanneauCompose::Fleches { .. } => directions::lame(ui, formulaire, saisie, rang),
                PanneauCompose::Hameaux { .. } => directions::hameau(ui, formulaire, saisie, rang),
                _ => localisation::carte(ui, formulaire, saisie),
            }
        });
    });
    if ote {
        parties::oter(saisie, rang);
        formulaire.a_valider = true;
    }
    if let PanneauCompose::Carrefour { distance, .. } = saisie {
        formulaire.champ_en_ligne(ui, "Annoncé à", distance, "150 m");
    }
}

/// La hauteur des lettres du dessin choisi, pour le résumé des réglages fins.
pub fn lettres(simulation: &Simulation, objet: usize) -> Option<String> {
    let places = places_a_texte(simulation, objet);
    let choix = choix_sur(simulation, objet, &places)?;
    let rang = places.iter().find(|&&(p, _)| p == choix.place)?.1;
    let mut saisie = simulation
        .importes()
        .get(rang as usize)?
        .compose
        .as_deref()?
        .clone();
    Some(texte_de_la_hauteur(*hauteur_de(&mut saisie)))
}

/// « Hauteur des lettres » du dessin choisi, sous « Réglages fins ».
pub fn choix_de_la_hauteur(ui: &mut Ui, simulation: &mut Simulation, objet: usize) {
    let places = places_a_texte(simulation, objet);
    let Some(choix) = choix_sur(simulation, objet, &places) else {
        return;
    };
    let Some(&(place, rang)) = places.iter().find(|&&(p, _)| p == choix.place) else {
        return;
    };
    let Some(mut brouillon) = simulation.prendre_le_brouillon(objet, place, rang) else {
        return;
    };
    let admises = brouillon.saisie.hauteurs_admises();
    let hauteur = hauteur_de(&mut brouillon.saisie);
    let avant = *hauteur;
    ui.label("Hauteur des lettres");
    let liste = ComboBox::from_id_salt(("hauteur des lettres", objet, place))
        .selected_text(texte_de_la_hauteur(*hauteur))
        .show_ui(ui, |ui| {
            for &choix in admises {
                ui.selectable_value(hauteur, choix, texte_de_la_hauteur(choix));
            }
        });
    liste
        .response
        .on_hover_text("Elle fixe les dimensions du panneau");
    if *hauteur != avant {
        simulation.prendre_en_compte(&mut brouillon);
        ui.ctx().request_repaint();
    }
    simulation.brouillons.push(brouillon);
}

impl Simulation {
    /// Pose un panneau portant le dessin de `saisie`.
    pub fn ajouter_un_panneau_a_texte(&mut self, saisie: &PanneauCompose) {
        match import::composer(saisie) {
            Ok(dessin) => {
                let rang = self.rang_du_dessin(dessin);
                self.ajouter(Objet::Panneau(Panneau {
                    dessins: [Some(Dessin::Importe(rang)), None, None],
                    ..Panneau::default()
                }));
            }
            Err(erreur) => self.import.message = Some(erreur),
        }
    }

    /// Le brouillon du dessin `dessin`, refait si la place en porte un autre ; `None` s'il n'est pas composé.
    fn prendre_le_brouillon(
        &mut self,
        objet: usize,
        place: usize,
        dessin: u32,
    ) -> Option<Brouillon> {
        let photo = self.affichee.as_ref()?.photo.clone();
        let ancien = self
            .brouillons
            .iter()
            .position(|b| b.place == place)
            .map(|i| self.brouillons.remove(i));
        if let Some(mut ancien) = ancien {
            if ancien.photo == photo && ancien.objet == objet && ancien.dessin == dessin {
                return Some(ancien);
            }
            // Parti sans avoir perdu la main : sa frappe n'est pas perdue
            if ancien.en_frappe.is_some() {
                self.prendre_en_compte(&mut ancien);
            }
        }
        let saisie = self.importes.get(dessin as usize)?.compose.as_deref()?;
        Some(Brouillon {
            photo,
            objet,
            place,
            dessin,
            saisie: saisie.clone(),
            refus: None,
            montrer_le_refus: false,
            en_frappe: None,
            derniere_frappe: None,
            pause: None,
        })
    }

    /// Fin de la frappe : la saisie est mise au propre, et le panneau prend son dessin.
    fn prendre_en_compte(&mut self, brouillon: &mut Brouillon) {
        brouillon.en_frappe = None;
        mettre_au_propre(&mut brouillon.saisie);
        let saisie = brouillon.saisie.clone();
        self.dessiner_la_saisie(brouillon, &saisie);
        brouillon.pause = None;
    }

    /// Pause dans la frappe : le panneau prend le dessin de la saisie mise au propre, mais les champs restent tels quels,
    /// la suite de la frappe allant dans l'un d'eux.
    fn montrer_la_frappe(&mut self, brouillon: &mut Brouillon) {
        let mut saisie = brouillon.saisie.clone();
        mettre_au_propre(&mut saisie);
        self.dessiner_la_saisie(brouillon, &saisie);
    }

    /// Donne au panneau du brouillon le dessin de `saisie`, si elle a changé et se compose. Un seul geste, pauses de la
    /// frappe comprises.
    fn dessiner_la_saisie(&mut self, brouillon: &mut Brouillon, saisie: &PanneauCompose) {
        brouillon.derniere_frappe = None;
        let pose = self
            .photos
            .get(&brouillon.photo)
            .and_then(|etat| etat.saisie.objets.get(brouillon.objet));
        let Some(Objet::Panneau(mut panneau)) = pose.map(|pose| pose.objet) else {
            return;
        };
        if panneau.dessins[brouillon.place] != Some(Dessin::Importe(brouillon.dessin)) {
            return;
        }
        let actuel = self.importes.get(brouillon.dessin as usize);
        if actuel.and_then(|d| d.compose.as_deref()) == Some(saisie) {
            brouillon.refus = None;
            return;
        }
        let dessin = match import::composer(saisie) {
            Ok(dessin) => dessin,
            Err(refus) => {
                brouillon.refus = Some(refus);
                brouillon.montrer_le_refus = true;
                return;
            }
        };
        // Ni le geste d'avant ni le suivant ne se confondent avec celui-ci
        self.noter_le_geste(false, true, Instant::now());
        // Un autre geste a pu suivre la pause : elle reste alors dans l'historique
        let pause = brouillon
            .pause
            .filter(|pause| pause.geste == self.dernier_geste());
        let (ancien, nombre) = (brouillon.dessin, self.importes.len());
        brouillon.dessin = self.rang_du_dessin(dessin);
        brouillon.refus = None;
        panneau.dessins[brouillon.place] = Some(Dessin::Importe(brouillon.dessin));
        let supports = self.supports_importes();
        panneau.normaliser_section(&supports);
        let objet = brouillon.objet;
        self.modifier_sur(&brouillon.photo, |etat| {
            etat.saisie.objets[objet].objet = Objet::Panneau(panneau);
        });
        match pause {
            Some(pause) => {
                self.partir_de_l_etat_present();
                if pause.dessin_neuf {
                    self.oublier_l_image(ancien);
                }
            }
            None => self.noter_le_geste(false, true, Instant::now()),
        }
        brouillon.pause = Some(Pause {
            geste: self.dernier_geste(),
            dessin_neuf: self.importes.len() > nombre,
        });
    }

    /// Après l'interface : prend en compte la frappe d'un champ qui n'a plus la main, même quand son formulaire a
    /// disparu (autre objet choisi, autre étape).
    pub fn valider_les_saisies_quittees(&mut self, contexte: &Context) {
        let mut brouillons = std::mem::take(&mut self.brouillons);
        for brouillon in &mut brouillons {
            let quitte = brouillon
                .en_frappe
                .is_some_and(|champ| !contexte.memory(|m| m.has_focus(champ)));
            if quitte {
                self.prendre_en_compte(brouillon);
            }
        }
        self.brouillons = brouillons;
    }
}

#[cfg(test)]
mod tests;
