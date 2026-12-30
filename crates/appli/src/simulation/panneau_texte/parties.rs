// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les parties d'un panneau à texte que l'on choisit une à une : branches (D42), registres (D43), lames (D21) et
//! panneaux (D29). EB10, EB20 et E31 n'en ont pas.

use coeur::simulation::direction::{
    BLOCS_MAX, BRANCHES_MAX, Bloc, Branche, DESTINATIONS_MAX, Destination, ECART_DES_BRANCHES,
    Fleche, Fond, Hameau, LAMES_MAX, Lame, MENTIONS_MAX, Mention, MentionHameau, PanneauCompose,
    REGISTRES_MAX, Registre, Sens,
};

use super::formulaire::Ajout;

/// Bornes d'un D29, que sa composition vérifie.
pub(super) const HAMEAUX_MAX: usize = 4;
pub(super) const MENTIONS_PAR_HAMEAU: usize = 2;
/// Angles proposés à une nouvelle branche : le premier assez loin des autres.
/// À -135°, un giratoire a son entrée : une croix seule y a une branche, au curseur.
const ANGLES_PROPOSES: [f64; 6] = [0.0, -90.0, 90.0, -45.0, 45.0, 135.0];

/// Nombre de parties ; `None` pour un panneau d'un seul tenant.
pub(super) fn nombre(saisie: &PanneauCompose) -> Option<usize> {
    match saisie {
        PanneauCompose::Agglomeration { .. } | PanneauCompose::LieuDit { .. } => None,
        PanneauCompose::Fleches { lames, .. } => Some(lames.len()),
        PanneauCompose::Hameaux { panneaux, .. } => Some(panneaux.len()),
        PanneauCompose::Carrefour { branches, .. } => Some(branches.len()),
        PanneauCompose::Presignalisation { registres, .. } => Some(registres.len()),
    }
}

/// L'ordre des onglets : les lames d'un D21 sont rangées par couleur, comme sur le dessin.
pub(super) fn ordre(saisie: &PanneauCompose) -> Vec<usize> {
    let mut rangs: Vec<usize> = (0..nombre(saisie).unwrap_or(0)).collect();
    if let PanneauCompose::Fleches { lames, .. } = saisie {
        rangs.sort_by_key(|&i| lames[i].fond as u8);
    }
    rangs
}

fn angle_du_sens(sens: Sens) -> f64 {
    match sens {
        Sens::Gauche => -90.0,
        Sens::Droite => 90.0,
    }
}

pub(super) fn angle_de_la_fleche(fleche: Fleche) -> f64 {
    match fleche {
        Fleche::Gauche => -90.0,
        Fleche::ObliqueGauche => -45.0,
        Fleche::ToutDroit => 0.0,
        Fleche::ObliqueDroite => 45.0,
        Fleche::Droite => 90.0,
    }
}

/// La flèche (degrés, 0 vers le haut) et le premier nom de la partie `rang`.
pub(super) fn onglet(saisie: &PanneauCompose, rang: usize) -> (f64, &str) {
    let (angle, nom) = match saisie {
        PanneauCompose::Fleches { sens, lames, .. } => (
            angle_du_sens(*sens),
            lames[rang].mentions.first().map(|m| &m.texte),
        ),
        PanneauCompose::Hameaux { panneaux, .. } => (
            angle_du_sens(panneaux[rang].sens),
            panneaux[rang].mentions.first().map(|m| &m.texte),
        ),
        PanneauCompose::Carrefour { branches, .. } => (
            branches[rang].angle,
            branches[rang]
                .blocs
                .first()
                .and_then(|b| b.mentions.first())
                .map(|m| &m.texte),
        ),
        PanneauCompose::Presignalisation { registres, .. } => (
            angle_de_la_fleche(registres[rang].fleche),
            registres[rang].mentions.first().map(|m| &m.texte),
        ),
        _ => (0.0, None),
    };
    let nom = nom.map(|n| n.trim()).filter(|n| !n.is_empty());
    (angle, nom.unwrap_or("(sans nom)"))
}

/// « Branche de gauche », « Lame 2 » : la partie en mots simples. `place` : son rang parmi les onglets.
pub(super) fn titre(saisie: &PanneauCompose, rang: usize, place: usize) -> String {
    let numero = place + 1;
    match saisie {
        PanneauCompose::Carrefour { branches, .. } => {
            let angle = branches[rang].angle;
            let cote = if angle < 0.0 { "gauche" } else { "droite" };
            match angle.abs() {
                a if a < 10.0 => "Branche tout droit".into(),
                a if a < 70.0 => format!("Branche oblique à {cote}"),
                _ => format!("Branche de {cote}"),
            }
        }
        PanneauCompose::Fleches { .. } => format!("Lame {numero}"),
        PanneauCompose::Hameaux { .. } => format!("Panneau {numero}"),
        PanneauCompose::Presignalisation { .. } => format!("Registre {numero}"),
        PanneauCompose::Agglomeration { .. } => "Agglomération".into(),
        PanneauCompose::LieuDit { .. } => "Lieu-dit".into(),
    }
}

/// L'infobulle de la corbeille de la carte.
pub(super) fn libelle_du_retrait(saisie: &PanneauCompose) -> &'static str {
    match saisie {
        PanneauCompose::Carrefour { .. } => "Ôter la branche",
        PanneauCompose::Fleches { .. } => "Ôter la lame",
        PanneauCompose::Hameaux { .. } => "Ôter le panneau",
        _ => "Ôter le registre",
    }
}

/// L'angle que prendrait une nouvelle branche.
fn angle_libre(branches: &[Branche]) -> Option<f64> {
    ANGLES_PROPOSES.into_iter().find(|angle| {
        branches
            .iter()
            .all(|b| (b.angle - angle).abs() >= ECART_DES_BRANCHES)
    })
}

/// Pourquoi on ne peut plus ajouter de partie.
pub(super) fn plein(saisie: &PanneauCompose) -> Option<&'static str> {
    match saisie {
        PanneauCompose::Carrefour { branches, .. } => {
            if branches.len() >= BRANCHES_MAX {
                Some("Cinq branches au plus")
            } else {
                angle_libre(branches)
                    .is_none()
                    .then_some("Plus de place pour une branche : écartez les autres")
            }
        }
        PanneauCompose::Fleches { lames, .. } => {
            (lames.len() >= LAMES_MAX).then_some("Six lames au plus")
        }
        PanneauCompose::Hameaux { panneaux, .. } => {
            (panneaux.len() >= HAMEAUX_MAX).then_some("Quatre panneaux au plus")
        }
        PanneauCompose::Presignalisation { registres, .. } => {
            (registres.len() >= REGISTRES_MAX).then_some("Quatre registres au plus")
        }
        _ => None,
    }
}

/// Pourquoi une couleur ou une partie ne prend plus de ville.
pub(super) fn villes_au_plus(saisie: &PanneauCompose, villes: usize) -> Option<&'static str> {
    let (max, raison) = match saisie {
        PanneauCompose::Fleches { .. } => (MENTIONS_MAX, "Quatre villes au plus par lame"),
        PanneauCompose::Hameaux { .. } => (MENTIONS_PAR_HAMEAU, "Deux villes au plus par panneau"),
        _ => (DESTINATIONS_MAX, "Quatre villes au plus par couleur"),
    };
    (villes >= max).then_some(raison)
}

pub(super) fn couleurs_au_plus(blocs: usize) -> Option<&'static str> {
    (blocs >= BLOCS_MAX).then_some("Trois couleurs au plus par branche")
}

/// Fait l'ajout demandé ; rend le rang de la partie à montrer quand c'en est une nouvelle.
pub(super) fn ajouter(saisie: &mut PanneauCompose, ajout: Ajout) -> Option<usize> {
    match ajout {
        Ajout::Partie => return ajouter_une_partie(saisie),
        Ajout::Destination { partie, bloc } => match saisie {
            PanneauCompose::Fleches { lames, .. } => {
                lames.get_mut(partie)?.mentions.push(Mention::default());
            }
            PanneauCompose::Hameaux {
                panneaux, hauteur, ..
            } => {
                let panneau = panneaux.get_mut(partie)?;
                panneau.mentions.push(MentionHameau::default());
                if panneau.mentions.len() >= 2 && *hauteur > 62.5 {
                    *hauteur = 62.5;
                }
            }
            PanneauCompose::Carrefour { branches, .. } => {
                let bloc = branches.get_mut(partie)?.blocs.get_mut(bloc)?;
                bloc.mentions.push(Destination::default());
            }
            PanneauCompose::Presignalisation { registres, .. } => {
                registres
                    .get_mut(partie)?
                    .mentions
                    .push(Destination::default());
            }
            _ => {}
        },
        Ajout::Couleur { partie } => {
            let PanneauCompose::Carrefour { branches, .. } = saisie else {
                return None;
            };
            let branche = branches.get_mut(partie)?;
            // Une couleur que la branche n'a pas encore
            let fond = [Fond::Jaune, Fond::Blanc, Fond::Vert, Fond::Bleu]
                .into_iter()
                .find(|&fond| branche.blocs.iter().all(|b| b.fond != fond))?;
            branche.blocs.push(Bloc {
                fond,
                mentions: vec![Destination::default()],
            });
        }
    }
    None
}

fn ajouter_une_partie(saisie: &mut PanneauCompose) -> Option<usize> {
    match saisie {
        PanneauCompose::Carrefour { branches, .. } => {
            let angle = angle_libre(branches)?;
            branches.push(Branche {
                angle,
                blocs: vec![Bloc {
                    fond: Fond::Blanc,
                    mentions: vec![Destination::default()],
                }],
            });
        }
        PanneauCompose::Fleches { lames, .. } => {
            let fond = lames.last().map_or_else(Fond::default, |l| l.fond);
            lames.push(Lame {
                fond,
                mentions: vec![Mention::default()],
            });
        }
        PanneauCompose::Hameaux { panneaux, .. } => {
            let sens = panneaux.last().map_or_else(Sens::default, |p| p.sens);
            panneaux.push(Hameau {
                sens,
                mentions: vec![MentionHameau::default()],
            });
        }
        PanneauCompose::Presignalisation { registres, .. } => {
            let fond = registres.last().map_or_else(Fond::default, |r| r.fond);
            registres.push(Registre {
                fond,
                fleche: Fleche::default(),
                mentions: vec![Destination::default()],
            });
        }
        _ => return None,
    }
    nombre(saisie).map(|n| n - 1)
}

/// Ôte la partie `rang`, s'il en reste une autre.
pub(super) fn oter(saisie: &mut PanneauCompose, rang: usize) {
    if nombre(saisie).is_none_or(|n| n < 2 || rang >= n) {
        return;
    }
    match saisie {
        PanneauCompose::Carrefour { branches, .. } => {
            branches.remove(rang);
        }
        PanneauCompose::Fleches { lames, .. } => {
            lames.remove(rang);
        }
        PanneauCompose::Hameaux { panneaux, .. } => {
            panneaux.remove(rang);
        }
        PanneauCompose::Presignalisation { registres, .. } => {
            registres.remove(rang);
        }
        _ => {}
    }
}
