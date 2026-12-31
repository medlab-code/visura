// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Graphique du profil en long, sous celui du travers : terrain, pente ou pentes, bande des travers, fins de route et
//! carrefours.
//!
//! Porté de `web-measures` (`src/profil-long.js::drawLong`). Exagération verticale fixe (hauteurs ×2) : c'est la
//! hauteur du graphique qui s'adapte, jamais l'échelle.

use coeur::pont::noms::avec_de;
use coeur::profil::{EnLong, Fond, GenreOuvrage, GenreRepere, Origine, Ouvrage};
use interface::theme::nombre;

use super::preferences::Element;
use super::scene::{
    Align, Encre, Forme, Ligne, Mesure, Point, Police, Sujet, Texte, nom_de_la_voie, nom_du_cours,
    noms_des_voies,
};

/// Hauteurs ×2 par rapport aux distances (comprimée si la bande fixe est trop basse pour tout le relief).
const EXAGERATION: f64 = 2.0;
/// Hauteur du tracé, du minimum lisible au plafond.
const HAUTEUR_MIN: f32 = 24.0;
const HAUTEUR_MAX: f32 = 480.0;
/// Marges du graphique.
pub(super) const MARGE_GAUCHE: f32 = 52.0;
pub(super) const MARGE_DROITE: f32 = 26.0;
const MARGE_BAS: f32 = 48.0;
/// Titre au-dessus, puis rangs des noms de repères.
const HAUT_TITRE: f32 = 26.0;
const INTERLIGNE: f32 = 14.0;
/// Écart minimal entre deux graduations chiffrées en hauteur.
const ECART_GRADUATIONS: f32 = 12.0;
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
/// Rangées de noms au-dessus du graphique, au plus.
const RANGEES_MAX: usize = 8;
/// Le fond d'un pont est en eau jusqu'à cette hauteur au-dessus de son point le plus bas (m).
const NIVEAU_DE_L_EAU: f64 = 0.3;
/// Pas d'échantillonnage de la plateforme posée sur un tablier (m), pour suivre son inclinaison.
const PAS_PLATEFORME: f64 = 5.0;

/// Triangle d'un cours d'eau : hauteur, et écart entre sa pointe et la route ou l'eau.
const HAUTEUR_TRIANGLE: f32 = 10.0;
const ECART_TRIANGLE: f32 = 4.0;
/// Place entre une étiquette de pente et le trait vertical d'un repère.
const ECART_PENTE: f32 = 8.0;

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
    let x = |d: f64| abscisse(d, pw);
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
    // Le fond franchi sous les ponts tient dans le cadre, s'il est montré
    let fonds = long
        .ouvrages
        .iter()
        .filter(|_| sujet.montre(Element::Fond))
        .flat_map(Ouvrage::fond_franchi)
        .filter(|(d, _)| d.abs() <= PORTEE_DESSIN);
    let (plus_bas, plus_haut) = long
        .points
        .iter()
        .copied()
        .chain(fonds)
        .map(|(_, z)| z)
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

/// Hauteur sous laquelle le graphique ne se dessine pas.
pub(super) fn hauteur_minimale(sujet: &Sujet, largeur: f32, mesurer: Mesure<'_>) -> Option<f32> {
    Some(preparer(sujet, largeur, mesurer)?.haut + HAUTEUR_MIN + MARGE_BAS)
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
    // Hauteur fixe dans `place` : on garde l'exagération ×2 tant que le relief tient, sinon l'échelle se comprime.
    let ph = (place - p.haut - MARGE_BAS).min(HAUTEUR_MAX).round();
    if ph < HAUTEUR_MIN {
        return None;
    }
    let span = (f64::from(ph) / p.pxm_ref).max(p.relief_m);
    let mut trace = Trace {
        sujet,
        long: p.long,
        mesurer,
        ph,
        span,
        pxm: f64::from(ph) / span,
        milieu: (p.plus_bas + p.plus_haut) / 2.0,
        p,
        formes: Vec::new(),
        textes: Vec::new(),
    };
    // Du fond vers le dessus
    trace.bande_des_travers();
    trace.grille_des_distances();
    trace.grille_des_hauteurs();
    trace.graduations_des_travers();
    trace.terrain();
    trace.plateformes();
    trace.fonds_sous_les_tabliers();
    trace.ouvrages_sans_tablier();
    trace.pentes();
    trace.limite_de_cassure();
    trace.pointille_de_la_camera();
    trace.reperes();
    trace.titre();
    trace.legende();
    Some(Graphique {
        hauteur: trace.bas() + MARGE_BAS,
        formes: trace.formes,
        textes: trace.textes,
    })
}

/// Abscisse à l'écran de la distance `d`, le tracé ayant `pw` points de large.
fn abscisse(d: f64, pw: f32) -> f32 {
    MARGE_GAUCHE + ((d + PORTEE_DESSIN) / (2.0 * PORTEE_DESSIN) * f64::from(pw)) as f32
}

/// Graphique en cours de dessin, avec son échelle.
struct Trace<'a> {
    sujet: &'a Sujet<'a>,
    long: &'a EnLong,
    mesurer: Mesure<'a>,
    p: Preparation<'a>,
    /// Hauteur du tracé (points d'écran), mètres qu'elle couvre et altitude de son milieu.
    ph: f32,
    span: f64,
    milieu: f64,
    /// Points d'écran par mètre de hauteur.
    pxm: f64,
    formes: Vec<Forme>,
    textes: Vec<Texte>,
}

impl<'a> Trace<'a> {
    fn x(&self, d: f64) -> f32 {
        abscisse(d, self.p.pw)
    }

    /// Ordonnée à l'écran de l'altitude `z`.
    fn ey(&self, z: f64) -> f32 {
        self.p.haut + ((self.milieu + self.span / 2.0 - z) * self.pxm) as f32
    }

    /// Ordonnée du bas du tracé.
    fn bas(&self) -> f32 {
        self.p.haut + self.ph
    }

    fn altitude_a(&self, d: f64) -> f64 {
        altitude_a(&self.long.points, d)
    }

    /// Distances du premier et du dernier point du terrain.
    fn bouts(&self) -> (f64, f64) {
        let distance = |point: Option<&(f64, f64)>| point.map_or(0.0, |&(d, _)| d);
        let points = &self.long.points;
        (distance(points.first()), distance(points.last()))
    }

    fn ligne(&self, points: &[(f64, f64)]) -> Vec<Point> {
        points
            .iter()
            .map(|&(d, z)| (self.x(d), self.ey(z)))
            .collect()
    }

    /// Ponts dont le fond franchi est connu.
    fn tabliers(&self) -> impl Iterator<Item = &'a Ouvrage> + use<'a> {
        let ouvrages = self.long.ouvrages.iter();
        ouvrages.filter(|o| o.genre == GenreOuvrage::Pont && !o.relief.is_empty())
    }

    /// Bande des travers, sous tout le reste.
    fn bande_des_travers(&mut self) {
        if self.p.bande > 0.0 {
            self.formes.push(Forme::Surface {
                ligne: vec![
                    (self.x(self.p.coupes[0]), self.p.haut),
                    (self.x(self.p.coupes[self.p.coupes.len() - 1]), self.p.haut),
                ],
                bas: self.bas(),
                encre: Encre::Bande,
            });
        }
    }

    /// Grille tous les 10 m en distance.
    fn grille_des_distances(&mut self) {
        for k in -5..=5 {
            let d = f64::from(k) * 10.0;
            let points = vec![(self.x(d), self.p.haut), (self.x(d), self.bas())];
            self.formes.push(trait_forme(
                points,
                1.0,
                if k == 0 {
                    Encre::Discret
                } else {
                    Encre::Grille
                },
                (k == 0).then_some((4.0, 3.0)),
            ));
            self.textes.push(Texte {
                ligne: legere(format!("{}{} m", signe(d), nombre(d.abs(), 0))),
                place: (self.x(d), self.bas() + 14.0),
                align: Align::Milieu,
                sur_fond: false,
            });
        }
    }

    /// Grille en hauteur, autour du sol au droit de la photo.
    fn grille_des_hauteurs(&mut self) {
        let pas = [0.25, 0.5, 1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .find(|&pas| self.span / pas <= 5.0)
            .unwrap_or(20.0);
        let base = self.p.sol.unwrap_or(self.milieu);
        let k_min = ((self.milieu - self.span / 2.0 - base) / pas).ceil() as i32;
        let k_max = ((self.milieu + self.span / 2.0 - base) / pas).floor() as i32;
        // Bande basse : une graduation sur deux ou plus est chiffrée, toujours à partir de 0.
        let ecart = (pas * self.pxm) as f32;
        let une_sur = (ECART_GRADUATIONS / ecart).ceil().max(1.0) as i32;
        for k in k_min..=k_max {
            let r = f64::from(k) * pas;
            let y = self.ey(base + r);
            let points = vec![(MARGE_GAUCHE, y), (MARGE_GAUCHE + self.p.pw, y)];
            self.formes.push(trait_forme(
                points,
                1.0,
                if k == 0 {
                    Encre::Discret
                } else {
                    Encre::Grille
                },
                (k == 0).then_some((4.0, 3.0)),
            ));
            if k % une_sur != 0 {
                continue;
            }
            self.textes.push(Texte {
                ligne: legere(format!(
                    "{}{}",
                    signe(r),
                    nombre(r.abs(), u32::from(pas < 1.0) as usize)
                )),
                place: (MARGE_GAUCHE - 6.0, y - 2.0),
                align: Align::Fin,
                sur_fond: false,
            });
        }
    }

    /// Travers du graphique du dessus : graduations sur l'axe (la photo plus marquée), mot dessous.
    fn graduations_des_travers(&mut self) {
        for d in self.p.coupes.clone() {
            self.formes.push(trait_forme(
                vec![
                    (self.x(d), self.bas()),
                    (self.x(d), self.bas() + if d == 0.0 { 8.0 } else { 5.0 }),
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
        self.formes.push(trait_forme(
            vec![
                (self.x(self.p.coupes[0]), self.bas()),
                (self.x(self.p.coupes[self.p.coupes.len() - 1]), self.bas()),
            ],
            2.0,
            Encre::Discret,
            None,
        ));
        self.textes.push(Texte {
            ligne: legere("travers"),
            place: (self.x(0.0), self.bas() + 28.0),
            align: Align::Milieu,
            sur_fond: false,
        });
    }

    /// Terre remplie, puis trait du sol. Sous le tablier d'un pont dont le fond est affiché, pas de terre (de l'air entre
    /// le tablier et le fond brut), comme le site.
    fn terrain(&mut self) {
        let (premier, dernier) = self.bouts();
        let mut trous: Vec<(f64, f64)> = if self.sujet.montre(Element::Fond) {
            // Là où le fond est dessiné, exactement : ils ne se recouvrent pas
            self.tabliers()
                .filter_map(|o| {
                    let fond = o.fond_franchi();
                    let (de, a) = (fond.first()?.0, fond.last()?.0);
                    Some((de.max(premier), a.min(dernier)))
                })
                .filter(|&(de, a)| a > de)
                .collect()
        } else {
            Vec::new()
        };
        trous.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut de = premier;
        for &(a_trou, b_trou) in trous.iter().chain(std::iter::once(&(dernier, dernier))) {
            let part: Vec<Point> = self
                .long
                .points
                .iter()
                .filter(|&&(d, _)| d >= de && d <= a_trou)
                .map(|&(d, z)| (self.x(d), self.ey(z)))
                .collect();
            if part.len() > 1 {
                self.formes.push(Forme::Surface {
                    ligne: part,
                    bas: self.bas(),
                    encre: Encre::Terre,
                });
            }
            de = de.max(b_trou);
        }
        let ligne: Vec<Point> = self
            .long
            .points
            .iter()
            .map(|&(d, z)| (self.x(d), self.ey(z)))
            .collect();
        self.formes.push(trait_forme(ligne, 2.5, Encre::Sol, None));
    }

    /// Plateforme posée sur le tablier, au-dessus du fond franchi : échantillonnée pour suivre son inclinaison, coupée aux
    /// bords du graphique (le tablier d'un grand pont dépasse la grille).
    fn plateformes(&mut self) {
        for o in self.tabliers() {
            let Some(t) = &o.tablier else {
                continue;
            };
            let (de, a) = o.portee();
            let (de, a) = (de.max(-PORTEE_DESSIN), a.min(PORTEE_DESSIN));
            if a <= de {
                continue;
            }
            let n = ((a - de) / PAS_PLATEFORME).ceil().max(1.0) as usize;
            let points: Vec<Point> = (0..=n)
                .map(|k| {
                    let d = de + (a - de) * k as f64 / n as f64;
                    (self.x(d), self.ey(t.niveau(d)) - 3.0)
                })
                .collect();
            self.formes
                .push(trait_forme(points, 6.0, Encre::Plateforme, None));
        }
    }

    /// Fond brut sous un tablier, en remplissage plus clair ; bleu au creux du fond si une eau passe dessous.
    fn fonds_sous_les_tabliers(&mut self) {
        if !self.sujet.montre(Element::Fond) {
            return;
        }
        for o in self.tabliers() {
            let mut fond = o.fond_franchi();
            fond.retain(|(d, _)| d.abs() <= PORTEE_DESSIN);
            if fond.len() < 2 {
                continue;
            }
            let eau = if o.fond == Some(Fond::Eau) {
                creux_en_eau(&fond)
            } else {
                0..0
            };
            // Berge, eau, berge : chaque morceau va jusqu'au premier point du suivant
            let morceaux = [
                (&fond[..(eau.start + 1).min(fond.len())], Encre::FondPont),
                (&fond[eau.clone()], Encre::FondPontEau),
                (&fond[eau.end.saturating_sub(1)..], Encre::FondPont),
            ];
            for (morceau, encre) in morceaux {
                if morceau.len() > 1 {
                    self.formes.push(Forme::Surface {
                        ligne: self.ligne(morceau),
                        bas: self.bas(),
                        encre,
                    });
                }
            }
            let rel = self.ligne(&fond);
            self.formes
                .push(trait_forme(rel, 1.0, Encre::Discret, None));
            self.nommer_le_fond(o);
        }
    }

    /// Nomme le fond franchi par `o` en son milieu, si le nom y tient.
    fn nommer_le_fond(&mut self, o: &Ouvrage) {
        let (premier, dernier) = self.bouts();
        let mot = match o.fond {
            Some(Fond::Eau) => "surface de l'eau (LiDAR)",
            _ => "terrain naturel (LiDAR)",
        };
        let ligne_mot = Ligne {
            texte: mot.to_owned(),
            police: Police::LEGERE,
            encre: Encre::Discret,
        };
        let (a_vue, b_vue) = (self.x(o.de.max(premier)), self.x(o.a.min(dernier)));
        if b_vue - a_vue > (self.mesurer)(mot, Police::LEGERE) + 12.0 {
            let Some(&(bas_d, bas_z)) = o.relief.iter().min_by(|p, q| p.1.total_cmp(&q.1)) else {
                return;
            };
            let demi_larg = (self.mesurer)(mot, Police::LEGERE) / 2.0 + 2.0;
            let px = self.x(bas_d).clamp(
                MARGE_GAUCHE + demi_larg,
                MARGE_GAUCHE + self.p.pw - demi_larg,
            );
            let py = (self.ey(bas_z) + 14.0).clamp(self.p.haut + 9.0, self.bas() - 9.0);
            self.textes.push(Texte {
                ligne: ligne_mot,
                place: (px, py),
                align: Align::Milieu,
                sur_fond: true,
            });
        }
    }

    /// Creux comblés, tunnels et ponts sans tablier : la droite posée, en tirets au-dessus du profil.
    fn ouvrages_sans_tablier(&mut self) {
        if !self.sujet.montre(Element::Ouvrages) {
            return;
        }
        let (premier, dernier) = self.bouts();
        for o in &self.long.ouvrages {
            if o.genre == GenreOuvrage::Pont && !o.relief.is_empty() {
                continue;
            }
            let (a_vue, b_vue) = (o.de.max(premier), o.a.min(dernier));
            if b_vue <= a_vue {
                continue;
            }
            self.formes.push(trait_forme(
                vec![
                    (self.x(a_vue), self.ey(self.altitude_a(a_vue)) - 4.0),
                    (self.x(b_vue), self.ey(self.altitude_a(b_vue)) - 4.0),
                ],
                2.0,
                Encre::Texte,
                Some((6.0, 3.0)),
            ));
        }
    }

    /// Une étiquette violette par partie, au-dessus d'elle ; rien sans cassure sous 0,5 %.
    fn pentes(&mut self) {
        if !self.sujet.montre(Element::Pentes) {
            return;
        }
        let cassure = self.long.cassure.as_ref();
        for partie in cassure.iter().flat_map(|c| &c.parties) {
            let (de, a) = (partie.de.max(-50.0), partie.a.min(50.0));
            if a <= de || (!cassure.is_some_and(|c| c.nette) && partie.pente.abs() < 0.5) {
                continue;
            }
            let milieu_d = (de + a) / 2.0;
            let signe = if partie.pente < 0.0 { "−" } else { "" };
            let texte_pente = format!("{signe}{} %", nombre(partie.pente.abs(), 1));
            let demi_larg = (self.mesurer)(&texte_pente, MOYENNE) / 2.0 + 2.0;
            let (bord_gauche, bord_droite) = (
                self.x(de).max(MARGE_GAUCHE) + demi_larg,
                self.x(a).min(MARGE_GAUCHE + self.p.pw) - demi_larg,
            );
            let milieu = self.x(milieu_d).clamp(
                MARGE_GAUCHE + demi_larg,
                MARGE_GAUCHE + self.p.pw - demi_larg,
            );
            let px = self.place_libre(milieu, demi_larg, (bord_gauche, bord_droite));
            let d =
                f64::from((px - MARGE_GAUCHE) / self.p.pw) * 2.0 * PORTEE_DESSIN - PORTEE_DESSIN;
            let py =
                (self.ey(self.altitude_a(d)) - 14.0).clamp(self.p.haut + 9.0, self.bas() - 9.0);
            self.textes.push(Texte {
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

    /// Abscisse la plus proche de `milieu`, entre les deux `bords`, où une étiquette de demi-largeur `demi` évite les traits
    /// verticaux des repères et de la caméra ; `milieu` s'il n'y en a pas.
    fn place_libre(&self, milieu: f32, demi: f32, bords: (f32, f32)) -> f32 {
        let ecart = demi + ECART_PENTE;
        let camera = self.sujet.montre(Element::Camera).then(|| self.x(0.0));
        let traits: Vec<f32> = (self.p.noms.iter().map(|nom| self.x(nom.d)))
            .chain(camera)
            .collect();
        let libre = |x: &f32| traits.iter().all(|t| (t - x).abs() >= ecart - 0.01);
        let cotes = traits.iter().flat_map(|t| [t - ecart, t + ecart]);
        std::iter::once(milieu)
            .chain(cotes.filter(|x| (bords.0..=bords.1).contains(x)))
            .filter(libre)
            .min_by(|a, b| (a - milieu).abs().total_cmp(&(b - milieu).abs()))
            .unwrap_or(milieu)
    }

    /// Petit trait à la limite des deux parties.
    fn limite_de_cassure(&mut self) {
        let cassure = self.long.cassure.as_ref();
        if self.sujet.montre(Element::Cassure)
            && let Some(premiere) = cassure.filter(|c| c.nette).and_then(|c| c.parties.first())
        {
            let y = self.ey(self.altitude_a(premiere.a));
            self.formes.push(trait_forme(
                vec![(self.x(premiere.a), y - 9.0), (self.x(premiere.a), y + 9.0)],
                2.0,
                Encre::Pente,
                Some((3.0, 2.0)),
            ));
        }
    }

    /// Pointillé du point 0, du sol jusqu'à la hauteur de la caméra.
    fn pointille_de_la_camera(&mut self) {
        if self.sujet.montre(Element::Camera)
            && let (Some(sol), Some(haut_cam)) = (self.p.sol, self.p.haut_camera)
        {
            self.formes.push(trait_forme(
                vec![
                    (self.x(0.0), self.ey(sol)),
                    (self.x(0.0), self.ey(haut_cam)),
                ],
                1.2,
                Encre::Discret,
                Some((2.0, 3.0)),
            ));
        }
    }

    /// Ordonnée du fond franchi sous le tablier à la distance `d`, s'il est dessiné et laisse la place d'un triangle.
    fn fond_sous_le_tablier(&self, d: f64) -> Option<f32> {
        if !self.sujet.montre(Element::Fond) {
            return None;
        }
        let pont = self.tabliers().find(|o| {
            let (de, a) = o.portee();
            (de..=a).contains(&d)
        })?;
        let y = self.ey(altitude_a(&pont.fond_franchi(), d));
        let route = self.ey(self.altitude_a(d));
        (y - route >= HAUTEUR_TRIANGLE + ECART_TRIANGLE).then_some(y)
    }

    /// Pointillé du nom au terrain, puis point sur le sol ; les noms, par-dessus. Un cours d'eau franchi : triangle bleu au
    /// terrain, ou sur l'eau quand un tablier passe au-dessus, pointillé et nom en bleu.
    fn reperes(&mut self) {
        let noms = std::mem::take(&mut self.p.noms);
        for nom in &noms {
            let route = self.ey(self.altitude_a(nom.d));
            let y_terrain = (nom.eau.then(|| self.fond_sous_le_tablier(nom.d)))
                .flatten()
                .unwrap_or(route);
            let pointe = y_terrain - ECART_TRIANGLE;
            let bout = if nom.eau {
                pointe - HAUTEUR_TRIANGLE
            } else {
                y_terrain
            };
            let haut_nom = HAUT_TITRE + nom.rangee as f32 * INTERLIGNE + 4.0;
            self.formes.push(trait_forme(
                vec![
                    (
                        self.x(nom.d),
                        haut_nom + 9.0 + (nom.lignes.len() - 1) as f32 * INTERLIGNE,
                    ),
                    (self.x(nom.d), bout),
                ],
                1.0,
                if nom.eau { Encre::Eau } else { Encre::Discret },
                Some((2.0, 3.0)),
            ));
            if nom.eau {
                self.formes.push(Forme::Triangle(
                    [
                        (self.x(nom.d) - 6.0, bout),
                        (self.x(nom.d) + 6.0, bout),
                        (self.x(nom.d), pointe),
                    ],
                    Encre::Eau,
                ));
            } else {
                self.formes.push(Forme::Disque {
                    centre: (self.x(nom.d), y_terrain),
                    rayon: 2.5,
                    encre: Encre::Texte,
                });
            }
            self.ecrire_le_nom(nom, haut_nom);
        }
    }

    /// Lignes du nom d'un repère, la première à l'ordonnée `haut_nom`.
    fn ecrire_le_nom(&mut self, nom: &Nom, haut_nom: f32) {
        for (rang, texte) in nom.lignes.iter().enumerate() {
            self.textes.push(Texte {
                ligne: Ligne {
                    texte: texte.clone(),
                    police: nom.police(rang),
                    encre: if nom.eau {
                        Encre::EauTexte
                    } else if nom.en_tete(rang) {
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

    /// La pente moyenne, ou les deux pentes et la limite si une cassure nette se dessine.
    fn titre(&mut self) {
        let texte_titre = titre(self.long, self.sujet);
        let mut police_titre = TITRE;
        while police_titre.taille > 11.0 && (self.mesurer)(&texte_titre, police_titre) > self.p.pw {
            police_titre.taille -= 1.0;
        }
        self.textes.push(Texte {
            ligne: Ligne {
                texte: texte_titre,
                police: police_titre,
                encre: Encre::Texte,
            },
            place: (MARGE_GAUCHE, 12.0),
            align: Align::Debut,
            sur_fond: false,
        });
    }

    /// Sous le graphique : exagération, origine des hauteurs et sens de la photo.
    fn legende(&mut self) {
        let hauteur = self.bas() + MARGE_BAS;
        let exag = self.pxm * 100.0 / f64::from(self.p.pw);
        let origine = match self.sujet.origine {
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
            self.long.suivi.texte()
        );
        let texte_droite = "sens de la photo →";
        self.textes.push(Texte {
            ligne: legere(texte_gauche.clone()),
            place: (MARGE_GAUCHE, hauteur - 6.0),
            align: Align::Debut,
            sur_fond: false,
        });
        if (self.mesurer)(&texte_gauche, Police::LEGERE)
            + (self.mesurer)(texte_droite, Police::LEGERE)
            + 12.0
            <= self.p.pw
        {
            self.textes.push(Texte {
                ligne: legere(texte_droite),
                place: (MARGE_GAUCHE + self.p.pw, hauteur - 6.0),
                align: Align::Fin,
                sur_fond: false,
            });
        }
    }
}

/// Signe devant un nombre affiché sans le sien.
fn signe(v: f64) -> &'static str {
    if v > 0.0 {
        "+"
    } else if v < 0.0 {
        "−"
    } else {
        ""
    }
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
    /// Lignes occupées par le premier texte.
    lignes_de_tete: usize,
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
    /// Cette ligne est-elle du premier texte, en gras, même coupé en plusieurs lignes ?
    fn en_tete(&self, rang: usize) -> bool {
        rang < self.lignes_de_tete
    }

    fn police(&self, rang: usize) -> Police {
        if self.eau || !self.en_tete(rang) {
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
                let route = repere
                    .voie
                    .as_deref()
                    .map_or_else(|| "la route".to_owned(), nom_de_la_voie);
                lignes.push(format!("fin {}", avec_de(&route)));
            }
            if !repere.voies.is_empty() {
                lignes.push(format!("carrefour avec {}", noms_des_voies(&repere.voies)));
            }
            if lignes.is_empty() {
                continue;
            }
            noms.push(Nom {
                d: repere.distance,
                lignes,
                lignes_de_tete: 1,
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
                lignes_de_tete: 1,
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
                lignes_de_tete: 1,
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
            let (mut coupees, mut tete) = (Vec::new(), 0);
            for (rang, ligne) in nom.lignes.iter().enumerate() {
                coupees.extend(couper(ligne, place_max - 4.0, nom.police(rang), mesurer));
                if rang == 0 {
                    tete = coupees.len();
                }
            }
            nom.lignes = coupees;
            nom.lignes_de_tete = tete;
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
    etager(noms, x)
}

/// Étage les noms sans chevauchement de texte ni croisement avec un pointillé : les noms écrits à droite sont traités
/// par `d` croissant (et ceux à gauche par `d` décroissant), chaque nom montant d'une rangée tant qu'il en gêne un déjà posé.
fn etager(mut noms: Vec<Nom>, x: &impl Fn(f64) -> f32) -> Vec<Nom> {
    noms.sort_by(|a, b| {
        let vers_le_texte = if a.a_droite {
            a.d.total_cmp(&b.d)
        } else {
            b.d.total_cmp(&a.d)
        };
        b.a_droite.cmp(&a.a_droite).then(vers_le_texte)
    });
    for i in 0..noms.len() {
        let (poses, reste) = noms.split_at_mut(i);
        let nom = &mut reste[0];
        while nom.rangee < RANGEES_MAX && poses.iter().any(|autre| se_couvrent(nom, autre, x)) {
            nom.rangee += 1;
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

/// Rangs des points où le LiDAR voit l'eau : ceux qui se suivent autour du plus bas du fond, à peu près à son niveau.
pub(super) fn creux_en_eau(fond: &[(f64, f64)]) -> std::ops::Range<usize> {
    let Some(bas) = (0..fond.len()).min_by(|&i, &j| fond[i].1.total_cmp(&fond[j].1)) else {
        return 0..0;
    };
    let en_eau = |i: &usize| fond[*i].1 <= fond[bas].1 + NIVEAU_DE_L_EAU;
    let avant = (0..bas).rev().take_while(en_eau).count();
    let apres = (bas..fond.len()).take_while(en_eau).count();
    bas - avant..bas + apres
}

/// Titre du graphique : la pente moyenne, ou les deux pentes et la limite si une cassure nette se dessine.
pub(super) fn titre(long: &EnLong, sujet: &Sujet) -> String {
    // « Montée » ou « descente » dit déjà le signe
    let pente = |v: f64| format!("{} %", nombre(v.abs(), 1));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Mesure déterministe : 8 points par caractère, indépendante de la police.
    fn mesure_fixe(texte: &str, _police: Police) -> f32 {
        texte.chars().count() as f32 * 8.0
    }

    fn nom_test(d: f64, de: f32, a: f32, a_droite: bool, rangee: usize) -> Nom {
        Nom {
            d,
            lignes: vec!["repère".to_owned()],
            lignes_de_tete: 1,
            a_droite,
            eau: false,
            x_texte: if a_droite { de } else { a },
            de,
            a,
            rangee,
        }
    }

    #[test]
    fn abscisse_respecte_les_bornes_et_le_milieu() {
        let pw = 400.0;
        assert_eq!(abscisse(-PORTEE_DESSIN, pw), MARGE_GAUCHE);
        assert_eq!(abscisse(0.0, pw), MARGE_GAUCHE + pw / 2.0);
        assert_eq!(abscisse(PORTEE_DESSIN, pw), MARGE_GAUCHE + pw);
    }

    #[test]
    fn signe_affiche_plus_moins_typographique_ou_vide() {
        assert_eq!(signe(2.5), "+");
        assert_eq!(signe(-2.5), "−");
        assert_eq!(signe(0.0), "");
        assert_eq!(signe(-0.0), "");
    }

    #[test]
    fn altitude_a_interpole_et_borne_aux_extremites() {
        assert_eq!(altitude_a(&[], 10.0), 0.0);

        let points = [(-10.0, 200.0), (0.0, 210.0), (20.0, 220.0)];
        assert_eq!(altitude_a(&points, -50.0), 200.0);
        assert_eq!(altitude_a(&points, 50.0), 220.0);
        assert_eq!(altitude_a(&points, 0.0), 210.0);
        assert!((altitude_a(&points, -5.0) - 205.0).abs() < 1e-9);
        assert!((altitude_a(&points, 5.0) - 212.5).abs() < 1e-9);
    }

    #[test]
    fn couper_decoupe_mot_a_mot_sans_casser_un_mot_trop_long() {
        assert_eq!(couper("un deux", 80.0, MOYENNE, &mesure_fixe), ["un deux"]);
        assert_eq!(
            couper("un deux trois", 60.0, MOYENNE, &mesure_fixe),
            ["un deux", "trois"]
        );
        assert_eq!(
            couper(
                "anticonstitutionnellement suite",
                60.0,
                MOYENNE,
                &mesure_fixe
            ),
            ["anticonstitutionnellement", "suite"]
        );
    }

    #[test]
    fn etager_laisse_au_sol_les_noms_eloignes() {
        let x = |d: f64| abscisse(d, 400.0);
        let noms = vec![
            nom_test(-30.0, x(-30.0) + 4.0, x(-30.0) + 40.0, true, 0),
            nom_test(10.0, x(10.0) + 4.0, x(10.0) + 40.0, true, 0),
        ];
        let etages = etager(noms, &x);
        assert!(etages.iter().all(|n| n.rangee == 0));
    }

    #[test]
    fn etager_separe_les_noms_qui_se_recouvrent() {
        let x = |d: f64| abscisse(d, 400.0);
        let noms = vec![
            nom_test(0.0, x(0.0) + 4.0, x(0.0) + 60.0, true, 0),
            nom_test(2.0, x(2.0) + 4.0, x(2.0) + 60.0, true, 0),
        ];
        let etages = etager(noms, &x);
        assert_eq!(etages[0].rangee, 0);
        assert_eq!(etages[1].rangee, 1);
    }

    #[test]
    fn se_couvrent_detecte_le_pointille_traversant_un_nom() {
        let x = |d: f64| abscisse(d, 400.0);
        // Rangées distinctes : seul le pointillé de `bas` traversant `haut` provoque le conflit.
        let bas = nom_test(10.0, x(10.0) + 4.0, x(10.0) + 40.0, true, 0);
        let haut = nom_test(0.0, x(0.0) + 4.0, x(10.0) + 20.0, true, 1);
        assert!(se_couvrent(&haut, &bas, &x));
        assert!(se_couvrent(&bas, &haut, &x));

        let etages = etager(
            vec![
                nom_test(0.0, x(0.0) + 4.0, x(10.0) + 20.0, true, 0),
                nom_test(10.0, x(10.0) + 4.0, x(10.0) + 40.0, true, 0),
            ],
            &x,
        );
        let rangee_0 = etages
            .iter()
            .find(|n| n.d == 0.0)
            .expect("repère à 0")
            .rangee;
        let rangee_10 = etages
            .iter()
            .find(|n| n.d == 10.0)
            .expect("repère à 10")
            .rangee;
        assert_eq!((rangee_0, rangee_10), (0, 1));
    }

    #[test]
    fn etager_plafonne_les_rangees_au_maximum() {
        let x = |d: f64| abscisse(d, 400.0);
        let noms = (0..RANGEES_MAX + 5)
            .map(|_| nom_test(0.0, x(0.0) + 4.0, x(0.0) + 60.0, true, 0))
            .collect();
        let etages = etager(noms, &x);
        assert!(etages.iter().all(|n| n.rangee <= RANGEES_MAX));
        assert_eq!(etages.last().expect("au moins un nom").rangee, RANGEES_MAX);
    }

    #[test]
    fn creux_en_eau_couvre_la_cuvette_principale_seulement() {
        assert_eq!(creux_en_eau(&[]), 0..0);
        assert_eq!(creux_en_eau(&[(0.0, 100.0)]), 0..1);

        let fond = [
            (-6.0, 99.0),
            (-4.0, 97.3),
            (-2.0, 97.1),
            (0.0, 97.0),
            (2.0, 97.2),
            (4.0, 98.0),
            (6.0, 97.05),
        ];
        assert_eq!(creux_en_eau(&fond), 1..5);
    }
}
