// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La peinture d'une ancienne ligne dans la bande qui la couvre : les pixels plus clairs que l'enrobé de ses flancs au
//! même endroit. Reboucher eux seuls garde le grain de la route et va plus vite que toute la bande.

use crate::simulation::retirer::dilater;
use crate::simulation::trous::remplir_le_polygone;

/// Écart de luminance (0 à 255) au-dessus de l'enrobé qui fait la peinture : choix de Visura, au-dessus du grain
/// d'un enrobé grossier.
const SEUIL: f64 = 22.0;
/// Stations prises de part et d'autre pour l'enrobé d'une station : choix de Visura, environ 1 m.
const VOISINES: usize = 4;
/// Relevés par flanc et par station : choix de Visura.
const RELEVES: u32 = 6;
/// Écart de saturation au-delà duquel le flanc le plus gris est seul cru (l'autre est de l'herbe) : choix de Visura.
const ECART_DE_SATURATION: f64 = 10.0;
/// Ce dont la bande est élargie de chaque côté pour y chercher la peinture, en part de sa largeur : choix de Visura.
const MARGE_DE_BANDE: f64 = 0.2;
/// Rang (part des pixels clairs de la ligne) de la clarté tenue pour celle de sa peinture : choix de Visura.
const QUANTILE_DE_LA_PEINTURE: f64 = 0.8;
/// Où tombe le seuil entre l'enrobé (0) et la peinture de la ligne (1) : choix de Visura.
const PART_DU_SEUIL: f64 = 0.5;
/// Écart par canal à la peinture d'au-dessus admis sous le véhicule : choix de Visura.
const ECART_DE_LA_PEINTURE: f64 = 45.0;
/// Écart par canal admis pour le bord flou d'un trait, sous le véhicule : choix de Visura.
const ECART_DU_BORD: f64 = 20.0;
/// Profondeur (lignes de pixels) sous le contour où le véhicule est sûrement là, et élargissement de la bande pour en
/// lire la couleur : choix de Visura.
const PROFONDEUR: usize = 24;
const MARGE_DU_VEHICULE_VU: f64 = 1.5;
/// Autour de la peinture prolongée, distance (en halos) où l'enrobé est reconnu : choix de Visura.
const RACCORD: usize = 4;
/// Ce qui fait reconnaître l'enrobé : chaleur (rouge moins bleu) et clarté autour des siennes, les reprises rougeâtres
/// comprises : choix de Visura.
const CHALEUR_EN_MOINS: f64 = 20.0;
const CHALEUR_EN_PLUS: f64 = 60.0;
const CLARTE_DE_LA_ROUTE: f64 = 60.0;
/// Excès de bleu sur le rouge au-delà duquel un pixel clair sous le contour est pris pour du véhicule : choix de Visura.
const FROID: f64 = 15.0;
/// Pixels au moins d'une tache de peinture : choix de Visura, le reste est du grain.
const TACHE_MIN: usize = 10;
/// Écart d'éclairement, d'une station à ses voisines, qui trahit le bord d'une ombre, et part de l'enrobé au soleil à
/// partir de laquelle un pixel clair y est pris pour lui : choix de Visura.
const ECART_D_OMBRE: f64 = 1.3;
const PART_DU_SOLEIL: f64 = 0.85;
/// Distance, en largeurs de bande, où chercher le bord d'une ombre : choix de Visura, celle des relevés des flancs.
const PORTEE_DE_L_OMBRE: f64 = 1.5;
/// Longueur d'un trait en stations (3 m), et sa hauteur (pixels) sous laquelle il est trop petit pour que le grain
/// soit filtré : choix de Visura.
const STATIONS_D_UN_TRAIT: usize = 12;
const TRAIT_MINUSCULE: f64 = 5.0;
/// Largeur (pixels) de la bande sous laquelle elle est prise entière, la peinture n'y étant plus trouvée : choix de
/// Visura.
const LARGEUR_ETROITE: f64 = 10.0;
/// Ce dont une bande étroite est élargie (pixels) : choix de Visura.
const ELARGISSEMENT_ETROIT: usize = 2;

/// Une fenêtre de pixels RVB et ce qui ne s'y lit pas.
pub struct Vue<'a> {
    pub largeur: usize,
    pub rvb: &'a [u8],
    /// Pixels sous le contour du véhicule : rien n'y est lu pour l'enrobé, et la peinture n'y est que prolongée.
    pub interdit: &'a [bool],
}

impl Vue<'_> {
    fn hauteur(&self) -> usize {
        self.interdit.len() / self.largeur
    }

    /// Indice du pixel sous le point, s'il est dans la fenêtre.
    fn indice(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let (x, y) = (x.floor(), y.floor());
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.largeur && (y as usize) < self.hauteur())
            .then(|| y as usize * self.largeur + x as usize)
    }

    fn pixel(&self, i: usize) -> [f64; 3] {
        std::array::from_fn(|k| f64::from(self.rvb[3 * i + k]))
    }
}

fn luminance([r, v, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * v + 0.0722 * b
}

fn mediane(valeurs: &mut [f64]) -> Option<f64> {
    valeurs.sort_by(f64::total_cmp);
    valeurs.get(valeurs.len() / 2).copied()
}

fn plus(a: [f64; 2], b: [f64; 2], part: f64) -> [f64; 2] {
    [a[0] + b[0] * part, a[1] + b[1] * part]
}

/// (luminance, saturation) des pixels d'un flanc d'une station : au-delà du bord `bord`, à l'opposé de `autre`.
fn flanc<'a>(
    vue: &'a Vue<'a>,
    bord: [f64; 2],
    autre: [f64; 2],
) -> impl Iterator<Item = (f64, f64)> + 'a {
    let travers = [bord[0] - autre[0], bord[1] - autre[1]];
    let largeur = travers[0].hypot(travers[1]).max(1e-6);
    let unite = travers.map(|v| v / largeur);
    let (depart, pas) = ((0.35 * largeur).max(4.0), (0.2 * largeur).max(2.0));
    (0..RELEVES)
        .filter_map(move |k| vue.indice(plus(bord, unite, depart + f64::from(k) * pas)))
        .filter(|&i| !vue.interdit[i])
        .map(|i| {
            let p = vue.pixel(i);
            let saturation = p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]);
            (luminance(p), saturation)
        })
}

/// Luminance de l'enrobé à chaque station, lue sur les deux flancs.
fn fonds(vue: &Vue<'_>, bords: &[Vec<[f64; 2]>; 2]) -> Vec<Option<f64>> {
    let [gauche, droite] = bords;
    let releves: Vec<[Vec<(f64, f64)>; 2]> = gauche
        .iter()
        .zip(droite)
        .map(|(&g, &d)| [flanc(vue, g, d).collect(), flanc(vue, d, g).collect()])
        .collect();
    (0..releves.len())
        .map(|k| {
            let voisines =
                &releves[k.saturating_sub(VOISINES)..(k + VOISINES + 1).min(releves.len())];
            let cotes = [0, 1].map(|cote| {
                let tous = voisines.iter().flat_map(|v| v[cote].iter());
                let mut luminances: Vec<f64> = tous.clone().map(|r| r.0).collect();
                let mut saturations: Vec<f64> = tous.map(|r| r.1).collect();
                mediane(&mut luminances).zip(mediane(&mut saturations))
            });
            match cotes {
                [Some(a), Some(b)] if (a.1 - b.1).abs() > ECART_DE_SATURATION => {
                    Some(if a.1 < b.1 { a.0 } else { b.0 })
                }
                [Some(a), Some(b)] => Some((a.0 + b.0) / 2.0),
                [a, b] => a.or(b).map(|c| c.0),
            }
        })
        .collect()
}

/// Luminance d'un pixel, sa médiane avec ses huit voisins : un grain isolé ne passe pas pour de la peinture.
fn luminance_lissee(vue: &Vue<'_>, i: usize) -> f64 {
    let (x, y) = (i % vue.largeur, i / vue.largeur);
    let mut autour = [0.0; 9];
    for (k, valeur) in autour.iter_mut().enumerate() {
        let vx = (x + k % 3).saturating_sub(1).min(vue.largeur - 1);
        let vy = (y + k / 3).saturating_sub(1).min(vue.hauteur() - 1);
        *valeur = luminance(vue.pixel(vy * vue.largeur + vx));
    }
    mediane(&mut autour).unwrap_or(0.0)
}

/// Le quadrilatère entre les stations `k` et `k + 1`, élargi de `marge` largeurs de chaque côté.
fn quadrilatere(bords: &[Vec<[f64; 2]>; 2], k: usize, marge: f64) -> [[f64; 2]; 4] {
    let ecarte = |k: usize| {
        let (g, d) = (bords[0][k], bords[1][k]);
        let travers = [g[0] - d[0], g[1] - d[1]];
        [plus(g, travers, marge), plus(d, travers, -marge)]
    };
    let ([a, b], [c, d]) = (ecarte(k), ecarte(k + 1));
    [a, b, d, c]
}

/// La bande fait-elle moins de [`LARGEUR_ETROITE`] entre les stations `k` et `k + 1` ?
fn etroite(bords: &[Vec<[f64; 2]>; 2], k: usize) -> bool {
    let largeur = |k: usize| {
        let (g, d) = (bords[0][k], bords[1][k]);
        (g[0] - d[0]).hypot(g[1] - d[1])
    };
    (largeur(k) + largeur(k + 1)) / 2.0 < LARGEUR_ETROITE
}

/// Ôte les taches de moins de [`TACHE_MIN`] pixels (huit voisins).
fn oter_les_petites_taches(masque: &mut [bool], largeur: usize) {
    let hauteur = masque.len() / largeur;
    let mut a_voir = masque.to_vec();
    let mut tache = Vec::new();
    for depart in 0..masque.len() {
        if !a_voir[depart] {
            continue;
        }
        a_voir[depart] = false;
        tache.clear();
        tache.push(depart);
        let mut rang = 0;
        while rang < tache.len() {
            let (x, y) = (tache[rang] % largeur, tache[rang] / largeur);
            for vy in y.saturating_sub(1)..(y + 2).min(hauteur) {
                for vx in x.saturating_sub(1)..(x + 2).min(largeur) {
                    let v = vy * largeur + vx;
                    if a_voir[v] {
                        a_voir[v] = false;
                        tache.push(v);
                    }
                }
            }
            rang += 1;
        }
        if tache.len() < TACHE_MIN {
            tache.iter().for_each(|&i| masque[i] = false);
        }
    }
}

/// Les pixels de la fenêtre dont le centre est dans le quadrilatère.
fn pixels_du_quadrilatere(vue: &Vue<'_>, quad: &mut [bool], coins: [[f64; 2]; 4]) -> Vec<usize> {
    remplir_le_polygone(quad, vue.largeur, &coins);
    let borne = |k: usize, n: usize| {
        let valeurs = coins.map(|c| c[k]);
        let bas = valeurs
            .into_iter()
            .fold(f64::MAX, f64::min)
            .floor()
            .max(0.0);
        let haut = valeurs.into_iter().fold(f64::MIN, f64::max).ceil().max(0.0);
        (bas as usize).min(n)..(haut as usize).min(n)
    };
    let mut pixels = Vec::new();
    for y in borne(1, vue.hauteur()) {
        for x in borne(0, vue.largeur) {
            let i = y * vue.largeur + x;
            if std::mem::take(&mut quad[i]) {
                pixels.push(i);
            }
        }
    }
    pixels
}

fn milieu(bords: &[Vec<[f64; 2]>; 2], k: usize) -> [f64; 2] {
    let (g, d) = (bords[0][k], bords[1][k]);
    [f64::midpoint(g[0], d[0]), f64::midpoint(g[1], d[1])]
}

fn distance([a, b]: [f64; 2], [c, d]: [f64; 2]) -> f64 {
    (a - c).hypot(b - d)
}

/// L'enrobé le plus clair autour de la station `k`, à [`PORTEE_DE_L_OMBRE`] largeurs de bande dans l'image.
fn enrobe_au_soleil(bords: &[Vec<[f64; 2]>; 2], fonds: &[Option<f64>], k: usize) -> f64 {
    let ici = milieu(bords, k);
    let portee = PORTEE_DE_L_OMBRE * distance(bords[0][k], bords[1][k]);
    let proche = |i: &usize| distance(milieu(bords, *i), ici) <= portee;
    let avant = (0..=k).rev().take_while(proche);
    let apres = (k..fonds.len()).take_while(proche);
    avant
        .chain(apres)
        .filter_map(|i| fonds[i])
        .fold(0.0, f64::max)
}

/// Un trait de 3 m commençant à la station `k` n'a-t-il que quelques pixels de long ?
fn minuscule(bords: &[Vec<[f64; 2]>; 2], stations: usize, k: usize) -> bool {
    let bout = (k + STATIONS_D_UN_TRAIT).min(stations - 1);
    let longueur = distance(milieu(bords, k), milieu(bords, bout));
    longueur * STATIONS_D_UN_TRAIT as f64 / ((bout - k) as f64) < TRAIT_MINUSCULE
}

/// La peinture au-dessus du véhicule, station par station. Le seuil suit la peinture de la ligne : à mi-chemin, en
/// clarté rapportée à l'enrobé, entre lui et les clairs de la ligne. Une reprise d'enrobé plus claire reste en
/// dessous ; une ombre, qui divise tout, ne change rien, et l'enrobé au soleil à son bord n'est pas de la peinture.
/// Au loin, où un trait n'a que quelques pixels, tout pixel plus clair que l'enrobé en est : c'est le second masque.
fn peinture_vue(vue: &Vue<'_>, bords: &[Vec<[f64; 2]>; 2], stations: usize) -> [Vec<bool>; 2] {
    let fonds = fonds(vue, bords);
    let mut quad = vec![false; vue.interdit.len()];
    let mut clairs: Vec<(usize, f64, f64)> = Vec::new();
    let mut rapports: Vec<f64> = Vec::new();
    let mut au_loin = vec![false; vue.interdit.len()];
    // Les stations étroites sont prises entières : elles ne comptent pas pour la clarté de la peinture
    for k in (0..stations - 1).filter(|&k| !etroite(bords, k)) {
        let (Some(a), Some(b)) = (fonds[k].or(fonds[k + 1]), fonds[k + 1].or(fonds[k])) else {
            continue;
        };
        let fond = f64::midpoint(a, b);
        let soleil = enrobe_au_soleil(bords, &fonds, k);
        let bord_d_ombre = soleil > ECART_D_OMBRE * fond;
        let au_soleil = PART_DU_SOLEIL * soleil..=soleil + SEUIL;
        let minuscule = minuscule(bords, stations, k);
        let coins = quadrilatere(bords, k, MARGE_DE_BANDE);
        for i in pixels_du_quadrilatere(vue, &mut quad, coins) {
            if vue.interdit[i] {
                continue;
            }
            let clarte = if minuscule {
                luminance(vue.pixel(i))
            } else {
                luminance_lissee(vue, i)
            };
            if clarte <= fond + SEUIL || (bord_d_ombre && au_soleil.contains(&clarte)) {
                continue;
            }
            if minuscule {
                au_loin[i] = true;
                continue;
            }
            clairs.push((i, clarte, fond));
            if !bord_d_ombre {
                rapports.push(clarte / fond.max(1.0));
            }
        }
    }
    if rapports.is_empty() {
        rapports.extend(clairs.iter().map(|&(_, c, f)| c / f.max(1.0)));
    }
    rapports.sort_by(f64::total_cmp);
    let rang = (rapports.len() as f64 * QUANTILE_DE_LA_PEINTURE) as usize;
    let rapport = rapports.get(rang).copied().unwrap_or(1.0);
    let mut peinture = vec![false; vue.interdit.len()];
    for (i, clarte, fond) in clairs {
        peinture[i] = clarte > (fond * (1.0 + PART_DU_SEUIL * (rapport - 1.0))).max(fond + SEUIL);
    }
    oter_les_petites_taches(&mut peinture, vue.largeur);
    [peinture, au_loin]
}

/// Médiane canal par canal des pixels.
fn couleur_mediane(vue: &Vue<'_>, pixels: impl Iterator<Item = usize>) -> Option<[f64; 3]> {
    let mut canaux: [Vec<f64>; 3] = Default::default();
    for i in pixels {
        let p = vue.pixel(i);
        canaux.iter_mut().zip(p).for_each(|(c, v)| c.push(v));
    }
    let [r, v, b] = canaux.map(|mut c| mediane(&mut c));
    Some([r?, v?, b?])
}

/// Plus grand écart entre les canaux de deux couleurs.
fn ecart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max)
}

/// Les couleurs de la peinture et de l'enrobé près du véhicule, quand la peinture s'y prolonge dessous.
struct SousLeVehicule {
    peinture: [f64; 3],
    enrobe: [f64; 3],
}

impl SousLeVehicule {
    /// De la teinte de l'enrobé d'au-dessus (un capot ou un pare-brise n'en sont pas), ni noir ni éclatant.
    fn est_de_la_route(&self, couleur: [f64; 3]) -> bool {
        let chaleur = |c: [f64; 3]| c[0] - c[2];
        let ecart = chaleur(couleur) - chaleur(self.enrobe);
        (-CHALEUR_EN_MOINS..=CHALEUR_EN_PLUS).contains(&ecart)
            && (luminance(couleur) - luminance(self.enrobe)).abs() <= CLARTE_DE_LA_ROUTE
    }

    /// Ce que le halo prend sous le véhicule : le bord flou d'un trait, et les éclats de peinture plus clairs que
    /// l'enrobé et d'une teinte qui n'est pas froide.
    fn est_un_reste(&self, couleur: [f64; 3]) -> bool {
        let claire = luminance(couleur) > luminance(self.enrobe) + SEUIL;
        let chaude = couleur[0] - couleur[2] >= -FROID;
        self.est_un_bord(couleur) || (claire && chaude)
    }

    /// Un bord flou de peinture : entre l'enrobé et elle, pas d'une autre teinte (un capot).
    fn est_un_bord(&self, couleur: [f64; 3]) -> bool {
        let travers: [f64; 3] = std::array::from_fn(|k| self.peinture[k] - self.enrobe[k]);
        let longueur: f64 = travers.iter().map(|t| t * t).sum();
        let part: f64 = (0..3)
            .map(|k| (couleur[k] - self.enrobe[k]) * travers[k])
            .sum::<f64>()
            / longueur.max(1.0);
        let part = part.clamp(0.0, 1.0);
        let proche = std::array::from_fn(|k| self.enrobe[k] + part * travers[k]);
        ecart(couleur, proche) <= ECART_DU_BORD
    }
}

/// Prolonge la `peinture` sous le contour du véhicule, qui est plus large que lui : de proche en proche, les pixels de
/// la bande de la couleur de la peinture d'au-dessus. Rien si le véhicule est lui-même de cette couleur.
fn prolonger(
    vue: &Vue<'_>,
    bords: &[Vec<[f64; 2]>; 2],
    stations: usize,
    bande: &[bool],
    peinture: &mut [bool],
) -> Option<SousLeVehicule> {
    let mut quad = vec![false; vue.interdit.len()];
    let coins = |k: usize, marge: f64| quadrilatere(bords, k, marge);
    // Les stations dont la bande passe sous le contour
    let dessous: Vec<usize> = (0..stations - 1)
        .filter(|&k| {
            pixels_du_quadrilatere(vue, &mut quad, coins(k, MARGE_DE_BANDE))
                .iter()
                .any(|&i| vue.interdit[i])
        })
        .collect();
    let (premiere, derniere) = (*dessous.first()?, *dessous.last()?);
    let proches = premiere.saturating_sub(2 * VOISINES)..(derniere + 2 * VOISINES + 1);
    let mut autour = Vec::new();
    for k in proches.start..proches.end.min(stations - 1) {
        autour.extend(pixels_du_quadrilatere(
            vue,
            &mut quad,
            coins(k, MARGE_DE_BANDE),
        ));
    }
    let libres = autour.iter().copied().filter(|&i| !vue.interdit[i]);
    let teinte = couleur_mediane(vue, libres.clone().filter(|&i| peinture[i]))?;
    let enrobe = couleur_mediane(vue, libres.filter(|&i| !peinture[i]))?;
    // Le véhicule bien à l'intérieur de son contour, sur la bande élargie
    let creux = PROFONDEUR * vue.largeur;
    let mut dedans = Vec::new();
    for &k in &dessous {
        let pixels = pixels_du_quadrilatere(vue, &mut quad, coins(k, MARGE_DU_VEHICULE_VU));
        dedans.extend(
            pixels
                .into_iter()
                .filter(|&i| i >= creux && vue.interdit[i] && vue.interdit[i - creux]),
        );
    }
    if couleur_mediane(vue, dedans.into_iter())
        .is_some_and(|c| ecart(c, teinte) <= ECART_DE_LA_PEINTURE)
    {
        return None;
    }
    let (largeur, hauteur) = (vue.largeur, vue.hauteur());
    let mut a_voir: Vec<usize> = (0..peinture.len()).filter(|&i| peinture[i]).collect();
    while let Some(i) = a_voir.pop() {
        let (x, y) = (i % largeur, i / largeur);
        for vy in y.saturating_sub(1)..(y + 2).min(hauteur) {
            for vx in x.saturating_sub(1)..(x + 2).min(largeur) {
                let v = vy * largeur + vx;
                if vue.interdit[v]
                    && bande[v]
                    && !peinture[v]
                    && ecart(vue.pixel(v), teinte) <= ECART_DE_LA_PEINTURE
                {
                    peinture[v] = true;
                    a_voir.push(v);
                }
            }
        }
    }
    Some(SousLeVehicule {
        peinture: teinte,
        enrobe,
    })
}

/// Ajoute à `trou` la peinture trouvée entre les deux `bords` (en pixels, mêmes stations), élargie de `halo` pixels ;
/// `toute_la_bande` : la bande entière. Sous le véhicule, seule la peinture qui s'y prolonge est prise ; `route` reçoit
/// alors l'enrobé reconnu autour d'elle, où le remplissage peut se raccorder malgré la marge du véhicule. `loin` reçoit la
/// partie du trou où un trait n'a que quelques pixels.
pub fn trou_de_la_ligne(
    trou: &mut [bool],
    route: &mut [bool],
    loin: &mut [bool],
    vue: &Vue<'_>,
    bords: &[Vec<[f64; 2]>; 2],
    halo: usize,
    toute_la_bande: bool,
) {
    let stations = bords[0].len().min(bords[1].len());
    if stations < 2 {
        return;
    }
    let (largeur, hauteur) = (vue.largeur, vue.hauteur());
    let mut bande = vec![false; trou.len()];
    let marge = if toute_la_bande { 0.0 } else { MARGE_DE_BANDE };
    for k in 0..stations - 1 {
        remplir_le_polygone(&mut bande, largeur, &quadrilatere(bords, k, marge));
    }
    if toute_la_bande {
        let bande = dilater(largeur, hauteur, &bande, 1);
        for ((t, b), cache) in trou.iter_mut().zip(bande).zip(vue.interdit) {
            *t |= b && !cache;
        }
        return;
    }
    let [mut peinture, mut fines] = peinture_vue(vue, bords, stations);
    let sous = prolonger(vue, bords, stations, &bande, &mut peinture);
    if let Some(sous) = &sous {
        let autour = dilater(largeur, hauteur, &peinture, RACCORD * halo);
        for (i, r) in route.iter_mut().enumerate() {
            *r |= autour[i] && sous.est_de_la_route(vue.pixel(i));
        }
    }
    let peinture = dilater(largeur, hauteur, &peinture, halo);
    let bande = dilater(largeur, hauteur, &bande, halo);
    for k in (0..stations - 1).filter(|&k| etroite(bords, k)) {
        remplir_le_polygone(&mut fines, largeur, &quadrilatere(bords, k, 0.0));
    }
    let fines = dilater(largeur, hauteur, &fines, ELARGISSEMENT_ETROIT);
    for (i, t) in trou.iter_mut().enumerate() {
        *t |= peinture[i]
            && bande[i]
            && (!vue.interdit[i] || sous.as_ref().is_some_and(|s| s.est_un_reste(vue.pixel(i))));
        let fine = fines[i] && !vue.interdit[i];
        *t |= fine;
        loin[i] |= fine;
    }
}

#[cfg(test)]
mod tests;
