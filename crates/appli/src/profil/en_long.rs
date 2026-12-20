// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Graphique du profil en long, sous celui du travers : terrain, pente ou pentes, bande des travers, fins de route et
//! carrefours.
//!
//! Porté de `web-measures` (`src/profil-long.js::drawLong`). Exagération verticale fixe (hauteurs ×2) : c'est la
//! hauteur du graphique qui s'adapte, jamais l'échelle.

use coeur::profil::{EnLong, Fond, GenreOuvrage, GenreRepere, Origine};
use interface::theme::nombre;

use super::preferences::Element;
use super::scene::{Align, Encre, Forme, Ligne, Mesure, Point, Police, Sujet, Texte, nom_du_cours};

/// Hauteurs ×2 par rapport aux distances (comprimée si la bande fixe est trop basse pour tout le relief).
const EXAGERATION: f64 = 2.0;
/// Hauteur du tracé, du minimum lisible au plafond.
const HAUTEUR_MIN: f32 = 24.0;
const HAUTEUR_MAX: f32 = 480.0;
/// Marges du graphique.
pub(super) const MARGE_GAUCHE: f32 = 52.0;
pub(super) const MARGE_DROITE: f32 = 26.0;
const MARGE_BAS: f32 = 38.0;
/// Titre au-dessus, puis rangs des noms de repères.
const HAUT_TITRE: f32 = 26.0;
const INTERLIGNE: f32 = 14.0;
/// Police du titre du profil en long.
const TITRE: Police = Police {
    taille: 16.0,
    grasse: true,
};
/// Marge de 25 % autour du relief, 2 m au moins : une route plate reste plate.
const MARGE_RELIEF: f64 = 1.25;
const RELIEF_MIN: f64 = 2.0;
/// Bande des travers du graphique du dessus, à défaut de travers dessiné.
const BANDE_DEFAUT: [f64; 5] = [-10.0, -5.0, 0.0, 5.0, 10.0];
/// Portée dessinée du graphique, de chaque côté de la photo (m) : la grille et tout ce qui s'y pose y sont coupés.
const PORTEE_DESSIN: f64 = 50.0;
/// Pas d'échantillonnage de la plateforme posée sur un tablier (m), pour suivre son inclinaison.
const PAS_PLATEFORME: f64 = 5.0;

/// Police des étiquettes de pente et des noms de repères.
const MOYENNE: Police = Police {
    taille: 13.0,
    grasse: false,
};

/// Graphique du profil en long, en points d'écran dans la bande qui lui est réservée.
#[derive(Clone, Debug, PartialEq)]
pub struct Graphique {
    pub formes: Vec<Forme>,
    pub textes: Vec<Texte>,
    /// Hauteur occupée, titre et légendes comprises.
    pub hauteur: f32,
}

struct Preparation<'a> {
    long: &'a EnLong,
    pw: f32,
    coupes: Vec<f64>,
    bande: f64,
    sol: Option<f64>,
    haut_camera: Option<f64>,
    plus_bas: f64,
    plus_haut: f64,
    noms: Vec<Nom>,
    haut: f32,
    pxm_ref: f64,
    relief_m: f64,
}

fn preparer<'a>(sujet: &'a Sujet, largeur: f32, mesurer: Mesure<'_>) -> Option<Preparation<'a>> {
    let long = sujet.profil.en_long.as_ref()?;
    if long.points.is_empty() {
        return None;
    }
    let pw = largeur - MARGE_GAUCHE - MARGE_DROITE;
    if pw < 100.0 {
        return None;
    }
    let x = |d: f64| {
        MARGE_GAUCHE + ((d + PORTEE_DESSIN) / (2.0 * PORTEE_DESSIN) * f64::from(pw)) as f32
    };
    // Bande des travers : celles du graphique du dessus, à leur distance devant la photo
    let mut coupes: Vec<f64> = sujet.coupes.iter().map(|c| c.le_long).collect();
    coupes.sort_by(f64::total_cmp);
    coupes.dedup();
    if coupes.is_empty() {
        coupes = BANDE_DEFAUT.to_vec();
    }
    let bande = coupes.iter().fold(0.0_f64, |m, d| m.max(d.abs()));
    let sol = long
        .points
        .iter()
        .find(|&&(d, _)| d == 0.0)
        .map(|&(_, z)| z);
    // La caméra flotte à sa hauteur au-dessus du sol, dans le cadre aussi
    let haut_camera = sol.map(|sol| sol + sujet.hauteur_camera);
    let (plus_bas, plus_haut) = long
        .points
        .iter()
        .map(|&(_, z)| z)
        .chain(haut_camera)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), z| {
            (min.min(z), max.max(z))
        });
    // Repères nommés au-dessus du cadre : fins de route, carrefours et cours d'eau franchis, étagés sans chevauchement
    let noms = noms_des_reperes(long, sujet, &x, bande, pw, mesurer);
    let rangs = noms
        .iter()
        .map(|nom| nom.rangee + nom.lignes.len())
        .max()
        .unwrap_or(0);
    let haut = HAUT_TITRE + rangs as f32 * INTERLIGNE + 4.0;
    let pxm_ref = EXAGERATION * f64::from(pw) / 100.0;
    let relief_m = (plus_haut - plus_bas).max(RELIEF_MIN) * MARGE_RELIEF;
    Some(Preparation {
        long,
        pw,
        coupes,
        bande,
        sol,
        haut_camera,
        plus_bas,
        plus_haut,
        noms,
        haut,
        pxm_ref,
        relief_m,
    })
}

/// Hauteur souhaitée pour afficher le profil en long à l'exagération nominale `×2`.
pub(super) fn hauteur_souhaitee(sujet: &Sujet, largeur: f32, mesurer: Mesure<'_>) -> Option<f32> {
    let p = preparer(sujet, largeur, mesurer)?;
    let ph_ideal = (p.relief_m * p.pxm_ref)
        .clamp(f64::from(HAUTEUR_MIN), f64::from(HAUTEUR_MAX))
        .ceil() as f32;
    Some(p.haut + ph_ideal + MARGE_BAS)
}

/// Compose le graphique dans la largeur donnée, sur au plus `place` points de haut ; `None` s'il n'y a pas la place
/// ou sans profil en long. Les points ont pour origine le coin haut gauche du graphique.
pub fn composer(sujet: &Sujet, largeur: f32, place: f32, mesurer: Mesure<'_>) -> Option<Graphique> {
    let p = preparer(sujet, largeur, mesurer)?;
    let (
        long,
        pw,
        coupes,
        bande,
        sol,
        haut_camera,
        plus_bas,
        plus_haut,
        noms,
        haut,
        pxm_ref,
        relief_m,
    ) = (
        p.long,
        p.pw,
        p.coupes,
        p.bande,
        p.sol,
        p.haut_camera,
        p.plus_bas,
        p.plus_haut,
        p.noms,
        p.haut,
        p.pxm_ref,
        p.relief_m,
    );
    let x = |d: f64| {
        MARGE_GAUCHE + ((d + PORTEE_DESSIN) / (2.0 * PORTEE_DESSIN) * f64::from(pw)) as f32
    };
    // Hauteur fixe dans `place` : on garde l'exagération ×2 tant que le relief tient, sinon l'échelle se comprime.
    let ph = (place - haut - MARGE_BAS).min(HAUTEUR_MAX).round();
    if ph < HAUTEUR_MIN {
        return None;
    }
    let span = (f64::from(ph) / pxm_ref).max(relief_m);
    let pxm = f64::from(ph) / span;
    let exag = pxm * 100.0 / f64::from(pw);
    let milieu = (plus_bas + plus_haut) / 2.0;
    let ey = |z: f64| haut + ((milieu + span / 2.0 - z) * pxm) as f32;
    let altitude_a = |d: f64| altitude_a(&long.points, d);

    let mut formes: Vec<Forme> = Vec::new();
    let mut textes: Vec<Texte> = Vec::new();
    // Bande des travers, sous tout le reste
    if bande > 0.0 {
        formes.push(Forme::Surface {
            ligne: vec![(x(coupes[0]), haut), (x(coupes[coupes.len() - 1]), haut)],
            bas: haut + ph,
            encre: Encre::Bande,
        });
    }
    // Grille : tous les 10 m en distance, et en hauteur autour du sol au droit de la photo
    for k in -5..=5 {
        let d = f64::from(k) * 10.0;
        let points = vec![(x(d), haut), (x(d), haut + ph)];
        formes.push(trait_forme(
            points,
            1.0,
            if k == 0 {
                Encre::Discret
            } else {
                Encre::Grille
            },
            (k == 0).then_some((4.0, 3.0)),
        ));
        let signe = if d > 0.0 {
            "+"
        } else if d < 0.0 {
            "−"
        } else {
            ""
        };
        textes.push(Texte {
            ligne: legere(format!("{signe}{} m", nombre(d.abs(), 0))),
            place: (x(d), haut + ph + 10.0),
            align: Align::Milieu,
            sur_fond: false,
        });
    }
    let pas = [0.25, 0.5, 1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|&pas| span / pas <= 5.0)
        .unwrap_or(20.0);
    let base = sol.unwrap_or(milieu);
    let k_min = ((milieu - span / 2.0 - base) / pas).ceil() as i32;
    let k_max = ((milieu + span / 2.0 - base) / pas).floor() as i32;
    for k in k_min..=k_max {
        let r = f64::from(k) * pas;
        let y = ey(base + r);
        let points = vec![(MARGE_GAUCHE, y), (MARGE_GAUCHE + pw, y)];
        formes.push(trait_forme(
            points,
            1.0,
            if k == 0 {
                Encre::Discret
            } else {
                Encre::Grille
            },
            (k == 0).then_some((4.0, 3.0)),
        ));
        let signe = if k > 0 {
            "+"
        } else if k < 0 {
            "−"
        } else {
            ""
        };
        textes.push(Texte {
            ligne: legere(format!(
                "{signe}{}",
                nombre(r.abs(), u32::from(pas < 1.0) as usize)
            )),
            place: (MARGE_GAUCHE - 6.0, y - 2.0),
            align: Align::Fin,
            sur_fond: false,
        });
    }
    // Les travers du graphique du dessus : graduations sur l'axe (la photo plus marquée), mot dessous
    for &d in &coupes {
        formes.push(trait_forme(
            vec![
                (x(d), haut + ph),
                (x(d), haut + ph + if d == 0.0 { 8.0 } else { 5.0 }),
            ],
            if d == 0.0 { 2.2 } else { 1.2 },
            if d == 0.0 {
                Encre::Texte
            } else {
                Encre::Discret
            },
            None,
        ));
    }
    formes.push(trait_forme(
        vec![
            (x(coupes[0]), haut + ph),
            (x(coupes[coupes.len() - 1]), haut + ph),
        ],
        2.0,
        Encre::Discret,
        None,
    ));
    textes.push(Texte {
        ligne: legere("travers"),
        place: (x(0.0), haut + ph + 21.0),
        align: Align::Milieu,
        sur_fond: false,
    });
    // Terrain : terre remplie, puis trait du sol. Sous le tablier d'un pont dont le fond est affiché, pas de terre
    // (de l'air entre le tablier et le fond brut), comme le site
    let tabliers: Vec<&coeur::profil::Ouvrage> = long
        .ouvrages
        .iter()
        .filter(|o| o.genre == GenreOuvrage::Pont && !o.relief.is_empty())
        .collect();
    let premier = long.points.first().map_or(0.0, |&(d, _)| d);
    let dernier = long.points.last().map_or(0.0, |&(d, _)| d);
    let mut trous: Vec<(f64, f64)> = if sujet.montre(Element::Fond) {
        tabliers
            .iter()
            .map(|o| (o.de.max(premier), o.a.min(dernier)))
            .filter(|&(de, a)| a > de)
            .collect()
    } else {
        Vec::new()
    };
    trous.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut de = premier;
    for &(a_trou, b_trou) in trous.iter().chain(std::iter::once(&(dernier, dernier))) {
        let part: Vec<Point> = long
            .points
            .iter()
            .filter(|&&(d, _)| d >= de && d <= a_trou)
            .map(|&(d, z)| (x(d), ey(z)))
            .collect();
        if part.len() > 1 {
            formes.push(Forme::Surface {
                ligne: part,
                bas: haut + ph,
                encre: Encre::Terre,
            });
        }
        de = de.max(b_trou);
    }
    let ligne: Vec<Point> = long.points.iter().map(|&(d, z)| (x(d), ey(z))).collect();
    formes.push(trait_forme(ligne, 2.5, Encre::Sol, None));
    // Plateforme posée sur le tablier, au-dessus du fond franchi : échantillonnée pour suivre son inclinaison,
    // coupée aux bords du graphique (le tablier d'un grand pont dépasse la grille).
    for o in &tabliers {
        let Some(t) = &o.tablier else {
            continue;
        };
        let (de, a) = (t.de.max(-PORTEE_DESSIN), t.a.min(PORTEE_DESSIN));
        if a <= de {
            continue;
        }
        let n = ((a - de) / PAS_PLATEFORME).ceil().max(1.0) as usize;
        let points: Vec<Point> = (0..=n)
            .map(|k| {
                let d = de + (a - de) * k as f64 / n as f64;
                (x(d), ey(t.niveau(d)) - 3.0)
            })
            .collect();
        formes.push(trait_forme(points, 6.0, Encre::Plateforme, None));
    }
    // Fond brut sous un tablier, en remplissage plus clair (bleu si une eau passe dessous), nommé au milieu
    if sujet.montre(Element::Fond) {
        for o in &tabliers {
            let rel: Vec<Point> = o.relief.iter().map(|&(d, z)| (x(d), ey(z))).collect();
            if rel.len() < 2 {
                continue;
            }
            let encre = if o.fond == Some(Fond::Eau) {
                Encre::FondPontEau
            } else {
                Encre::FondPont
            };
            formes.push(Forme::Surface {
                ligne: rel.clone(),
                bas: haut + ph,
                encre,
            });
            formes.push(trait_forme(rel, 1.0, Encre::Discret, None));
            let mot = match o.fond {
                Some(Fond::Eau) => "surface de l'eau (LiDAR)",
                _ => "terrain naturel (LiDAR)",
            };
            let ligne_mot = Ligne {
                texte: mot.to_owned(),
                police: Police::LEGERE,
                encre: Encre::Discret,
            };
            let (a_vue, b_vue) = (x(o.de.max(premier)), x(o.a.min(dernier)));
            if b_vue - a_vue > mesurer(mot, Police::LEGERE) + 12.0 {
                let (bas_d, bas_z) = o
                    .relief
                    .iter()
                    .copied()
                    .reduce(|p, q| if q.1 < p.1 { q } else { p })
                    .unwrap();
                let demi_larg = mesurer(mot, Police::LEGERE) / 2.0 + 2.0;
                let px = x(bas_d).clamp(MARGE_GAUCHE + demi_larg, MARGE_GAUCHE + pw - demi_larg);
                let py = (ey(bas_z) + 14.0).clamp(haut + 9.0, haut + ph - 9.0);
                textes.push(Texte {
                    ligne: ligne_mot,
                    place: (px, py),
                    align: Align::Milieu,
                    sur_fond: true,
                });
            }
        }
    }
    // Creux comblés, tunnels et ponts sans tablier : la droite posée, en tirets au-dessus du profil
    if sujet.montre(Element::Ouvrages) {
        for o in &long.ouvrages {
            if o.genre == GenreOuvrage::Pont && !o.relief.is_empty() {
                continue;
            }
            let (a_vue, b_vue) = (o.de.max(premier), o.a.min(dernier));
            if b_vue <= a_vue {
                continue;
            }
            formes.push(trait_forme(
                vec![
                    (x(a_vue), ey(altitude_a(a_vue)) - 4.0),
                    (x(b_vue), ey(altitude_a(b_vue)) - 4.0),
                ],
                2.0,
                Encre::Texte,
                Some((6.0, 3.0)),
            ));
        }
    }
    // Pentes : une étiquette violette par partie, au-dessus d'elle ; rien sans cassure sous 0,5 %
    let cassure = long.cassure.as_ref();
    if sujet.montre(Element::Pentes) {
        for partie in cassure.iter().flat_map(|c| &c.parties) {
            let (de, a) = (partie.de.max(-50.0), partie.a.min(50.0));
            if a <= de || (!cassure.is_some_and(|c| c.nette) && partie.pente.abs() < 0.5) {
                continue;
            }
            let milieu_d = (de + a) / 2.0;
            let signe = if partie.pente < 0.0 { "−" } else { "" };
            let texte_pente = format!("{signe}{} %", nombre(partie.pente.abs(), 1));
            let demi_larg = mesurer(&texte_pente, MOYENNE) / 2.0 + 2.0;
            let px = x(milieu_d).clamp(MARGE_GAUCHE + demi_larg, MARGE_GAUCHE + pw - demi_larg);
            let py = (ey(altitude_a(milieu_d)) - 14.0).clamp(haut + 9.0, haut + ph - 9.0);
            textes.push(Texte {
                ligne: Ligne {
                    texte: texte_pente,
                    police: MOYENNE,
                    encre: Encre::Pente,
                },
                place: (px, py),
                align: Align::Milieu,
                sur_fond: false,
            });
        }
    }
    // Petit trait à la limite des deux parties
    if sujet.montre(Element::Cassure)
        && let Some(premiere) = cassure.filter(|c| c.nette).and_then(|c| c.parties.first())
    {
        let y = ey(altitude_a(premiere.a));
        formes.push(trait_forme(
            vec![(x(premiere.a), y - 9.0), (x(premiere.a), y + 9.0)],
            2.0,
            Encre::Pente,
            Some((3.0, 2.0)),
        ));
    }
    // Pointillé du point 0, du sol jusqu'à la hauteur de la caméra
    if sujet.montre(Element::Camera)
        && let (Some(sol), Some(haut_cam)) = (sol, haut_camera)
    {
        formes.push(trait_forme(
            vec![(x(0.0), ey(sol)), (x(0.0), ey(haut_cam))],
            1.2,
            Encre::Discret,
            Some((2.0, 3.0)),
        ));
    }
    // Repères : pointillé du nom au terrain, puis point sur le sol ; les noms, par-dessus.
    // Un cours d'eau franchi : triangle bleu au terrain, pointillé et nom en bleu.
    for nom in &noms {
        let y_terrain = ey(altitude_a(nom.d));
        let haut_nom = HAUT_TITRE + nom.rangee as f32 * INTERLIGNE + 4.0;
        formes.push(trait_forme(
            vec![
                (
                    x(nom.d),
                    haut_nom + 9.0 + (nom.lignes.len() - 1) as f32 * INTERLIGNE,
                ),
                (x(nom.d), y_terrain),
            ],
            1.0,
            if nom.eau { Encre::Eau } else { Encre::Discret },
            Some((2.0, 3.0)),
        ));
        if nom.eau {
            formes.push(Forme::Triangle(
                [
                    (x(nom.d) - 6.0, y_terrain - 14.0),
                    (x(nom.d) + 6.0, y_terrain - 14.0),
                    (x(nom.d), y_terrain - 4.0),
                ],
                Encre::Eau,
            ));
        } else {
            formes.push(Forme::Disque {
                centre: (x(nom.d), y_terrain),
                rayon: 2.5,
                encre: Encre::Texte,
            });
        }
        for (rang, texte) in nom.lignes.iter().enumerate() {
            textes.push(Texte {
                ligne: Ligne {
                    texte: texte.clone(),
                    police: if nom.eau || rang > 0 {
                        Police::LEGERE
                    } else {
                        Police::FORTE
                    },
                    encre: if nom.eau {
                        Encre::EauTexte
                    } else if rang == 0 {
                        Encre::Texte
                    } else {
                        Encre::Discret
                    },
                },
                place: (nom.x_texte, haut_nom + rang as f32 * INTERLIGNE),
                align: if nom.a_droite {
                    Align::Debut
                } else {
                    Align::Fin
                },
                sur_fond: true,
            });
        }
    }
    // Titre : la pente moyenne, ou les deux pentes et la limite si une cassure nette se dessine
    let texte_titre = titre(long, sujet);
    let mut police_titre = TITRE;
    while police_titre.taille > 11.0 && mesurer(&texte_titre, police_titre) > pw {
        police_titre.taille -= 1.0;
    }
    textes.push(Texte {
        ligne: Ligne {
            texte: texte_titre,
            police: police_titre,
            encre: Encre::Texte,
        },
        place: (MARGE_GAUCHE, 12.0),
        align: Align::Debut,
        sur_fond: false,
    });
    let hauteur = haut + ph + MARGE_BAS;
    let origine = match sujet.origine {
        Origine::Camera => "le sol sous la caméra",
        Origine::Axe => "le sol au droit de la photo",
    };
    let texte_exag = if (exag - EXAGERATION).abs() < 0.05 {
        format!("{EXAGERATION}")
    } else {
        nombre(exag, 1)
    };
    let texte_gauche = format!(
        "hauteurs ×{texte_exag}, 0 = {origine} · le long de {}",
        long.suivi.texte()
    );
    let texte_droite = "sens de la photo →";
    textes.push(Texte {
        ligne: legere(texte_gauche.clone()),
        place: (MARGE_GAUCHE, hauteur - 6.0),
        align: Align::Debut,
        sur_fond: false,
    });
    if mesurer(&texte_gauche, Police::LEGERE) + mesurer(texte_droite, Police::LEGERE) + 12.0 <= pw {
        textes.push(Texte {
            ligne: legere(texte_droite),
            place: (MARGE_GAUCHE + pw, hauteur - 6.0),
            align: Align::Fin,
            sur_fond: false,
        });
    }
    Some(Graphique {
        formes,
        textes,
        hauteur,
    })
}

/// Trait, plein ou tiretés.
fn trait_forme(
    points: Vec<Point>,
    epaisseur: f32,
    encre: Encre,
    tirets: Option<(f32, f32)>,
) -> Forme {
    Forme::Trait {
        points,
        epaisseur,
        encre,
        tirets,
        resultat: None,
    }
}

/// Ligne de légende.
fn legere(texte: impl Into<String>) -> Ligne {
    Ligne {
        texte: texte.into(),
        police: Police::LEGERE,
        encre: Encre::Discret,
    }
}

/// Nom étagé d'un repère : ses lignes de texte, son côté et sa rangée.
struct Nom {
    d: f64,
    lignes: Vec<String>,
    a_droite: bool,
    /// Cours d'eau : triangle bleu au terrain et nom en bleu, au lieu du point gris du repère.
    eau: bool,
    /// Abscisse du point d'ancrage du texte, bornée dans le cadre du graphique.
    x_texte: f32,
    /// Extrémités du nom en points d'écran, pour éviter les chevauchements.
    de: f32,
    a: f32,
    rangee: usize,
}

impl Nom {
    fn police(&self, rang: usize) -> Police {
        if self.eau || rang > 0 {
            Police::LEGERE
        } else {
            Police::FORTE
        }
    }

    fn largeur(&self, mesurer: Mesure<'_>) -> f32 {
        self.lignes
            .iter()
            .enumerate()
            .map(|(rang, ligne)| mesurer(ligne, self.police(rang)))
            .fold(0.0, f32::max)
            + 4.0
    }
}

/// Noms des fins de route, carrefours et cours d'eau que la route franchit, à droite s'ils y tiennent, sinon à
/// gauche, étagés sans chevauchement et bornés au cadre du graphique.
fn noms_des_reperes(
    long: &EnLong,
    sujet: &Sujet,
    x: &impl Fn(f64) -> f32,
    bande: f64,
    pw: f32,
    mesurer: Mesure<'_>,
) -> Vec<Nom> {
    let mut noms: Vec<Nom> = Vec::new();
    if sujet.montre(Element::Carrefours) {
        for repere in &long.reperes {
            if !(-PORTEE_DESSIN..=PORTEE_DESSIN).contains(&repere.distance) {
                continue;
            }
            // « fin de la D16 » (la route s'arrête : le profil aussi), puis « carrefour avec … »
            let mut lignes: Vec<String> = Vec::new();
            if repere.genre == GenreRepere::Fin {
                let route = repere.voie.as_deref().map_or_else(
                    || "la route".to_owned(),
                    |voie| {
                        if voie.len() > 1
                            && voie.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                            && voie.chars().skip(1).any(|c| c.is_ascii_digit())
                        {
                            format!("la {voie}")
                        } else {
                            voie.to_owned()
                        }
                    },
                );
                lignes.push(format!("fin de {route}"));
            }
            if !repere.voies.is_empty() {
                lignes.push(format!("carrefour avec {}", repere.voies.join(", ")));
            }
            if lignes.is_empty() {
                continue;
            }
            noms.push(Nom {
                d: repere.distance,
                lignes,
                a_droite: true,
                eau: false,
                x_texte: x(repere.distance),
                de: x(repere.distance),
                a: x(repere.distance),
                rangee: 0,
            });
        }
    }
    if sujet.montre(Element::Eau) {
        for franchi in &sujet.profil.eau.franchissements {
            if !(-PORTEE_DESSIN..=PORTEE_DESSIN).contains(&franchi.le_long) {
                continue;
            }
            noms.push(Nom {
                d: franchi.le_long,
                lignes: vec![nom_du_cours(franchi.nom.as_deref(), &franchi.nature)],
                a_droite: true,
                eau: true,
                x_texte: x(franchi.le_long),
                de: x(franchi.le_long),
                a: x(franchi.le_long),
                rangee: 0,
            });
        }
    }
    // Ouvrages : « pont », « creux comblé » ou « tunnel » au milieu de chacun, étagé comme les autres noms
    if sujet.montre(Element::Ouvrages) {
        for o in &long.ouvrages {
            let (a_vue, b_vue) = (o.de.max(-PORTEE_DESSIN), o.a.min(PORTEE_DESSIN));
            if b_vue <= a_vue {
                continue;
            }
            let mot = match o.genre {
                GenreOuvrage::Pont => "pont",
                GenreOuvrage::Creux => "creux comblé",
                GenreOuvrage::Tunnel => "tunnel",
            };
            noms.push(Nom {
                d: (a_vue + b_vue) / 2.0,
                lignes: vec![o.nom.clone().unwrap_or_else(|| mot.to_owned())],
                a_droite: true,
                eau: false,
                x_texte: 0.0,
                de: 0.0,
                a: 0.0,
                rangee: 0,
            });
        }
    }
    let (bord_gauche, bord_droite) = (MARGE_GAUCHE, MARGE_GAUCHE + pw);
    for nom in &mut noms {
        let xd = x(nom.d);
        let room_droite = ((if nom.d < -bande {
            x(-bande) - 2.0
        } else {
            bord_droite
        }) - xd
            - 4.0)
            .max(0.0);
        let room_gauche =
            (xd - (if nom.d > bande {
                x(bande) + 2.0
            } else {
                bord_gauche
            }) - 4.0)
                .max(0.0);
        let larg = nom.largeur(mesurer);
        nom.a_droite = if larg <= room_droite {
            true
        } else if larg <= room_gauche {
            false
        } else {
            room_droite >= room_gauche
        };
        let place_max = if nom.a_droite {
            room_droite
        } else {
            room_gauche
        };
        if larg > place_max && place_max > 20.0 {
            let mut coupees = Vec::new();
            for (rang, ligne) in nom.lignes.iter().enumerate() {
                coupees.extend(couper(ligne, place_max - 4.0, nom.police(rang), mesurer));
            }
            nom.lignes = coupees;
        }
        let largeur_texte = nom.largeur(mesurer) - 4.0;
        if nom.a_droite {
            let x_max = (bord_droite - largeur_texte).max(bord_gauche);
            nom.x_texte = (xd + 4.0).min(x_max);
            nom.de = nom.x_texte;
            nom.a = (nom.x_texte + largeur_texte).min(bord_droite);
        } else {
            let x_min = (bord_gauche + largeur_texte).min(bord_droite);
            nom.x_texte = (xd - 4.0).max(x_min);
            nom.a = nom.x_texte;
            nom.de = (nom.x_texte - largeur_texte).max(bord_gauche);
        }
    }
    for i in 0..noms.len() {
        while noms[i].rangee < 8
            && noms
                .iter()
                .enumerate()
                .any(|(j, autre)| j != i && se_couvrent(&noms[i], autre, x))
        {
            noms[i].rangee += 1;
        }
    }
    noms
}

/// Deux noms se gênent : textes superposés, ou pointillé d'un repère traversant le nom de l'autre.
fn se_couvrent(nom: &Nom, autre: &Nom, x: &impl Fn(f64) -> f32) -> bool {
    let (xd, xautre) = (x(nom.d), x(autre.d));
    (nom.de < autre.a
        && autre.de < nom.a
        && nom.rangee < autre.rangee + autre.lignes.len()
        && autre.rangee < nom.rangee + nom.lignes.len())
        || (autre.rangee < nom.rangee && xautre > nom.de - 1.0 && xautre < nom.a + 1.0)
        || (nom.rangee < autre.rangee && xd > autre.de - 1.0 && xd < autre.a + 1.0)
}

/// Coupe un texte en lignes d'au plus `max` points (mot à mot, un mot trop long reste entier).
fn couper(texte: &str, max: f32, police: Police, mesurer: Mesure<'_>) -> Vec<String> {
    let mut lignes: Vec<String> = Vec::new();
    for mot in texte.split(' ') {
        match lignes.last_mut() {
            Some(derniere) if mesurer(&format!("{derniere} {mot}"), police) <= max => {
                derniere.push(' ');
                derniere.push_str(mot);
            }
            _ => lignes.push(mot.to_owned()),
        }
    }
    lignes
}

/// Altitude interpolée à la distance `d` ; en dehors des points, celle du bout le plus proche.
fn altitude_a(points: &[(f64, f64)], d: f64) -> f64 {
    match points.binary_search_by(|p| p.0.total_cmp(&d)) {
        Ok(k) => points[k].1,
        Err(0) => points.first().map_or(0.0, |p| p.1),
        Err(k) if k >= points.len() => points.last().map_or(0.0, |p| p.1),
        Err(k) => {
            let (d0, z0) = points[k - 1];
            let (d1, z1) = points[k];
            z0 + (z1 - z0) * (d - d0) / (d1 - d0)
        }
    }
}

/// Titre du graphique : la pente moyenne, ou les deux pentes et la limite si une cassure nette se dessine.
fn titre(long: &EnLong, sujet: &Sujet) -> String {
    let pente = |v: f64| format!("{}{} %", if v < 0.0 { "−" } else { "" }, nombre(v.abs(), 1));
    let sens = |v: f64| if v >= 0.0 { "montée" } else { "descente" };
    if !sujet.montre(Element::Pentes) {
        return "Profil en long".to_owned();
    }
    let moyenne = format!(
        "Profil en long : {} de {}",
        sens(long.pente),
        pente(long.pente)
    );
    let Some(cassure) = long
        .cassure
        .as_ref()
        .filter(|c| c.nette && c.parties.len() == 2)
    else {
        return moyenne;
    };
    let [premiere, seconde] = cassure.parties[..] else {
        return moyenne;
    };
    let pentes = if (premiere.pente >= 0.0) == (seconde.pente >= 0.0) {
        format!(
            "{} de {} puis {}",
            sens(premiere.pente),
            pente(premiere.pente),
            pente(seconde.pente)
        )
    } else {
        format!(
            "{} de {} puis {} de {}",
            sens(premiere.pente),
            pente(premiere.pente),
            sens(seconde.pente),
            pente(seconde.pente)
        )
    };
    if sujet.montre(Element::Cassure) {
        let limite = premiere.a.round();
        let signe = if limite > 0.0 {
            "+"
        } else if limite < 0.0 {
            "−"
        } else {
            ""
        };
        format!(
            "Profil en long : {pentes} (cassure à {signe}{} m)",
            limite.abs()
        )
    } else {
        format!("Profil en long : {pentes}")
    }
}
