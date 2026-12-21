// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Capture de la photo affichée, en deux versions : « Image seule » (la photo, sans rien d'autre) et « Avec annotations »
//! (la vue sans les barres d'outils, la grille de commandes ni la barre de lecture). Le menu s'ouvre sous le bouton de
//! la barre du haut ; l'image est enregistrée en PNG dans le dossier Images de l'utilisateur (sous-dossier `Visura`) et
//! copiée dans le presse-papiers.
//!
//! Déroulement : le clic sur une entrée du menu met la demande en préparation ; à l'image suivante, la visionneuse
//! dessine la version voulue (voir `Capture::masque`) et on demande à egui une capture de la fenêtre ; elle arrive
//! quelques images plus tard, on la découpe au rectangle de la photo ; l'enregistrement du PNG et la copie dans le
//! presse-papiers (longs en 4K) se font dans un fil, pour ne pas bloquer l'affichage. La visionneuse garde la version
//! voulue jusqu'à l'arrivée de la capture.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{
    Align2, Area, Button, ColorImage, Context, Frame, Id, Order, Pos2, Rect, Sense, Ui, vec2,
};

use crate::barre_photo;

/// Durée d'affichage du message de confirmation (valeur de départ, à ajuster à l'essai).
const DUREE_MESSAGE: Duration = Duration::from_secs(3);
/// Délai au-delà duquel on renonce à attendre l'image capturée (valeur de départ, à ajuster à l'essai).
const DELAI_CAPTURE: Duration = Duration::from_secs(3);
/// Écart entre le bouton de la barre et le menu (valeur de départ, à ajuster à l'essai).
const ECART_MENU: f32 = 6.0;
/// Sous-dossier du dossier Images de l'utilisateur.
const SOUS_DOSSIER: &str = "Visura";

/// Ce que la capture montre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// La photo seule : ni barres, ni grille, ni encart du lieu, ni carte des dates, ni tracés, ni chevrons, ni loupe.
    ImageSeule,
    /// La vue sans les barres d'outils, la grille de commandes ni la barre de lecture.
    Annotee,
    /// Capture pour une fiche PDF d'objet SIG : photo et marques SIG/mesures sans barres, flèches ni dates.
    Fiche,
}

enum Etape {
    /// Demande faite : la visionneuse dessine la version voulue à l'image suivante, puis on demande la capture.
    Preparation,
    /// Capture demandée à egui, avec le rectangle de la photo à ce moment-là.
    Attente {
        depuis: Instant,
        zone: Rect,
        reception: Receiver<Arc<ColorImage>>,
    },
}

struct Demande {
    mode: Mode,
    /// Identifiant de la photo, pour le nom du fichier.
    id: String,
    etape: Etape,
}

/// Ce que le fil d'enregistrement renvoie : le résultat (nom du fichier, copie réussie ou non) et le presse-papiers.
type Fin = (Result<(String, bool), String>, Option<arboard::Clipboard>);

/// État des captures : menu, demande en cours, message de confirmation, presse-papiers.
#[derive(Default)]
pub struct Capture {
    pub menu_ouvert: bool,
    demande: Option<Demande>,
    message: Option<(String, Instant)>,
    /// Gardé en vie : sous X11, le contenu copié disparaît avec le presse-papiers qui l'a posé.
    /// Prêté au fil d'enregistrement pendant son travail, puis rendu.
    presse_papiers: Option<arboard::Clipboard>,
    /// Fil qui enregistre le PNG et copie l'image ; `None` s'il n'y en a pas en cours.
    travail: Option<Receiver<Fin>>,
}

impl Capture {
    /// Lance une capture de la photo `id` dans la version `mode`.
    /// Sans effet tant qu'un enregistrement précédent n'est pas fini (voir `occupee`).
    pub fn demander(&mut self, mode: Mode, id: &str) {
        if self.occupee() {
            return;
        }
        self.menu_ouvert = false;
        self.demande = Some(Demande {
            mode,
            id: id.to_owned(),
            etape: Etape::Preparation,
        });
    }

    /// Vrai tant qu'un enregistrement précédent est en cours dans son fil.
    pub fn occupee(&self) -> bool {
        self.travail.is_some()
    }

    /// Version que la visionneuse doit dessiner tant qu'une capture est en cours.
    pub fn masque(&self) -> Option<Mode> {
        self.demande.as_ref().map(|demande| demande.mode)
    }

    /// Message de confirmation ou d'erreur, pendant quelques secondes.
    pub fn message(&self) -> Option<&str> {
        self.message
            .as_ref()
            .filter(|(_, instant)| instant.elapsed() < DUREE_MESSAGE)
            .map(|(texte, _)| texte.as_str())
    }

    /// À appeler à la fin de chaque image de la visionneuse : fait avancer la demande ; `zone` est le rectangle de la
    /// photo à l'écran.
    pub fn avancer(&mut self, ctx: &Context, zone: Rect) {
        if let Some((_, instant)) = &self.message {
            ctx.request_repaint_after(DUREE_MESSAGE.saturating_sub(instant.elapsed()));
        }
        self.recevoir_fin_du_travail();
        let Some(demande) = &mut self.demande else {
            return;
        };
        match &demande.etape {
            Etape::Preparation => {
                let (envoi, reception) = channel();
                let contexte = ctx.clone();
                ctx.request_screenshot(move |image| {
                    // Le récepteur n'existe plus si la demande a été abandonnée : rien à faire.
                    let _ = envoi.send(image);
                    contexte.request_repaint();
                });
                ctx.request_repaint_after(DELAI_CAPTURE);
                demande.etape = Etape::Attente {
                    depuis: Instant::now(),
                    zone,
                    reception,
                };
            }
            Etape::Attente {
                depuis,
                zone,
                reception,
            } => match reception.try_recv() {
                Err(TryRecvError::Empty) if depuis.elapsed() < DELAI_CAPTURE => {}
                recu => {
                    let zone = *zone;
                    let Some(demande) = self.demande.take() else {
                        return;
                    };
                    let lancement = match recu {
                        Ok(image) => {
                            self.enregistrer(ctx, &image, zone, ctx.pixels_per_point(), &demande)
                        }
                        Err(_) => Err("Capture impossible : aucune image reçue".to_owned()),
                    };
                    if let Err(erreur) = lancement {
                        self.annoncer(Err(erreur));
                    }
                }
            },
        }
    }

    fn annoncer(&mut self, resultat: Result<(String, bool), String>) {
        let texte = match resultat {
            Ok((nom, true)) => format!("Capture enregistrée : {nom}"),
            Ok((nom, false)) => {
                format!("Capture enregistrée : {nom} (copie dans le presse-papiers impossible)")
            }
            Err(erreur) => erreur,
        };
        self.message = Some((texte, Instant::now()));
    }

    /// Si le fil d'enregistrement a fini, reprend son presse-papiers et annonce le résultat.
    fn recevoir_fin_du_travail(&mut self) {
        let Some(travail) = &self.travail else {
            return;
        };
        match travail.try_recv() {
            Ok((resultat, presse_papiers)) => {
                self.presse_papiers = presse_papiers;
                self.travail = None;
                self.annoncer(resultat);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.travail = None;
                self.annoncer(Err(
                    "Capture impossible : enregistrement interrompu".to_owned()
                ));
            }
        }
    }

    /// Découpe la photo dans l'image de la fenêtre, puis lance dans un fil l'enregistrement en PNG et la copie ; le
    /// résultat arrive plus tard (voir `recevoir_fin_du_travail`).
    fn enregistrer(
        &mut self,
        ctx: &Context,
        image: &ColorImage,
        zone: Rect,
        pixels_par_point: f32,
        demande: &Demande,
    ) -> Result<(), String> {
        let rectangle =
            rectangle_en_pixels(zone, pixels_par_point, [image.width(), image.height()])
                .ok_or("Capture impossible : la photo n'est pas dans l'image reçue")?;
        let (largeur, hauteur, octets) = decouper(image, rectangle);
        let dossier = dossier_des_captures()
            .ok_or("Capture impossible : dossier Images de l'utilisateur introuvable")?;
        std::fs::create_dir_all(&dossier)
            .map_err(|e| format!("Capture impossible : dossier {} : {e}", dossier.display()))?;
        let nom = nom_de_fichier(maintenant_utc(), &demande.id, demande.mode);
        let mut presse_papiers = self.presse_papiers.take();
        let (envoi, reception) = channel();
        let contexte = ctx.clone();
        thread::spawn(move || {
            let resultat = enregistrer_et_copier(
                &dossier.join(&nom),
                nom,
                largeur,
                hauteur,
                octets,
                &mut presse_papiers,
            );
            // Le récepteur n'existe plus si l'application s'est fermée : rien à faire.
            let _ = envoi.send((resultat, presse_papiers));
            contexte.request_repaint();
        });
        self.travail = Some(reception);
        Ok(())
    }
}

/// Enregistre le PNG puis, s'il a réussi, copie l'image dans le presse-papiers (créé au besoin) ; rend le nom du
/// fichier et si la copie a réussi.
fn enregistrer_et_copier(
    chemin: &Path,
    nom: String,
    largeur: u32,
    hauteur: u32,
    octets: Vec<u8>,
    presse_papiers: &mut Option<arboard::Clipboard>,
) -> Result<(String, bool), String> {
    enregistrer_png(chemin, largeur, hauteur, &octets)?;
    let copiee = copier(presse_papiers, largeur, hauteur, octets).is_ok();
    Ok((nom, copiee))
}

fn copier(
    presse_papiers: &mut Option<arboard::Clipboard>,
    largeur: u32,
    hauteur: u32,
    octets: Vec<u8>,
) -> Result<(), arboard::Error> {
    if presse_papiers.is_none() {
        *presse_papiers = Some(arboard::Clipboard::new()?);
    }
    let presse_papiers = presse_papiers.as_mut().expect("créé ci-dessus");
    presse_papiers.set_image(arboard::ImageData {
        width: largeur as usize,
        height: hauteur as usize,
        bytes: octets.into(),
    })
}

/// Menu des captures sous le bouton `bouton` s'il est ouvert ; rend l'entrée choisie.
pub fn afficher_menu(ui: &Ui, bouton: Rect, ancre: Pos2, capture: &mut Capture) -> Option<Mode> {
    if !capture.menu_ouvert {
        return None;
    }
    let contexte = ui.ctx();
    let mut choix = None;
    let reponse = Area::new(Id::unique("menu_capture"))
        .order(Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(ancre + vec2(0.0, ECART_MENU))
        .sense(Sense::click_and_drag())
        .show(contexte, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                for (mode, nom) in [
                    (Mode::ImageSeule, "Image seule"),
                    (Mode::Annotee, "Avec annotations"),
                ] {
                    let libre = !capture.occupee();
                    if ui
                        .add_enabled(libre, Button::new(nom).frame(false))
                        .clicked()
                    {
                        choix = Some(mode);
                    }
                }
            });
        })
        .response;
    if barre_photo::doit_se_fermer(contexte, reponse.rect, bouton) {
        capture.menu_ouvert = false;
    }
    choix
}

/// Date et heure civiles (UTC) : année, mois, jour, heure, minute, seconde.
type DateHeure = [u32; 6];

/// Instant présent en UTC : l'heure locale demanderait une dépendance de plus.
fn maintenant_utc() -> DateHeure {
    let secondes = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |durée| durée.as_secs());
    date_heure_utc(secondes)
}

/// Date civile (calendrier grégorien) de `secondes` depuis le 1er janvier 1970 UTC.
fn date_heure_utc(secondes: u64) -> DateHeure {
    let jours = (secondes / 86_400) as i64;
    let dans_le_jour = (secondes % 86_400) as u32;
    // Jours depuis le 1er mars 0000, par cycles de 400 ans (146 097 jours).
    let z = jours + 719_468;
    let cycle = z.div_euclid(146_097);
    let jour_du_cycle = z.rem_euclid(146_097);
    let annee_du_cycle = (jour_du_cycle - jour_du_cycle / 1_460 + jour_du_cycle / 36_524
        - jour_du_cycle / 146_096)
        / 365;
    let jour_de_l_annee =
        jour_du_cycle - (365 * annee_du_cycle + annee_du_cycle / 4 - annee_du_cycle / 100);
    let mois_decale = (5 * jour_de_l_annee + 2) / 153;
    let jour = (jour_de_l_annee - (153 * mois_decale + 2) / 5 + 1) as u32;
    let mois = if mois_decale < 10 {
        mois_decale + 3
    } else {
        mois_decale - 9
    } as u32;
    let annee = (annee_du_cycle + cycle * 400 + i64::from(mois <= 2)) as u32;
    [
        annee,
        mois,
        jour,
        dans_le_jour / 3_600,
        dans_le_jour % 3_600 / 60,
        dans_le_jour % 60,
    ]
}

/// `visura-AAAA-MM-JJ-HHMMSS-<identifiant entier de la photo>[-annotee].png` (date et heure UTC).
fn nom_de_fichier(date: DateHeure, id: &str, mode: Mode) -> String {
    let [an, mois, jour, heure, minute, seconde] = date;
    let suffixe = match mode {
        Mode::ImageSeule | Mode::Fiche => "",
        Mode::Annotee => "-annotee",
    };
    format!(
        "visura-{an:04}-{mois:02}-{jour:02}-{heure:02}{minute:02}{seconde:02}-{id}{suffixe}.png"
    )
}

/// Rectangle de la photo dans l'image de la fenêtre : `[x, y, largeur, hauteur]` en pixels, arrondi vers l'extérieur
/// et borné à l'image ; `None` s'il n'en reste rien.
pub(crate) fn rectangle_en_pixels(
    zone: Rect,
    pixels_par_point: f32,
    image: [usize; 2],
) -> Option<[usize; 4]> {
    let borne = |valeur: f32, maximum: usize| (valeur.max(0.0) as usize).min(maximum);
    let x0 = borne((zone.left() * pixels_par_point).floor(), image[0]);
    let y0 = borne((zone.top() * pixels_par_point).floor(), image[1]);
    let x1 = borne((zone.right() * pixels_par_point).ceil(), image[0]);
    let y1 = borne((zone.bottom() * pixels_par_point).ceil(), image[1]);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// Pixels RGBA du rectangle `[x, y, largeur, hauteur]` de `image` (qui doit le contenir) : largeur, hauteur, octets.
pub(crate) fn decouper(
    image: &ColorImage,
    [x, y, largeur, hauteur]: [usize; 4],
) -> (u32, u32, Vec<u8>) {
    let ligne = image.width() * 4;
    let brut = image.as_raw();
    let mut octets = Vec::with_capacity(largeur * hauteur * 4);
    for rang in y..y + hauteur {
        let debut = rang * ligne + x * 4;
        octets.extend_from_slice(&brut[debut..debut + largeur * 4]);
    }
    (largeur as u32, hauteur as u32, octets)
}

/// Dossier `Visura` du dossier Images de l'utilisateur, à défaut de son dossier personnel.
fn dossier_des_captures() -> Option<PathBuf> {
    dirs::picture_dir()
        .or_else(dirs::home_dir)
        .map(|dossier| dossier.join(SOUS_DOSSIER))
}

fn enregistrer_png(chemin: &Path, largeur: u32, hauteur: u32, octets: &[u8]) -> Result<(), String> {
    image::save_buffer(chemin, octets, largeur, hauteur, image::ColorType::Rgba8)
        .map_err(|e| format!("Capture impossible : {} : {e}", chemin.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, pos2};

    #[test]
    fn la_date_civile_est_celle_du_calendrier_gregorien() {
        assert_eq!(date_heure_utc(0), [1970, 1, 1, 0, 0, 0]);
        // 29 février 2024, 23 h 59 min 59 s (année bissextile).
        assert_eq!(date_heure_utc(1_709_251_199), [2024, 2, 29, 23, 59, 59]);
        // 18 décembre 2026, 13 h 05 min 09 s.
        assert_eq!(date_heure_utc(1_797_599_109), [2026, 12, 18, 13, 5, 9]);
        // 1er mars 2100 : 2100 n'est pas bissextile.
        assert_eq!(date_heure_utc(4_107_542_400), [2100, 3, 1, 0, 0, 0]);
    }

    #[test]
    fn le_nom_de_fichier_porte_la_date_et_l_identifiant_entier() {
        let date = [2026, 12, 18, 13, 5, 9];
        let id = "0a1b2c3d-1111-2222-3333-444455556666";
        assert_eq!(
            nom_de_fichier(date, id, Mode::ImageSeule),
            "visura-2026-12-18-130509-0a1b2c3d-1111-2222-3333-444455556666.png"
        );
        assert_eq!(
            nom_de_fichier(date, id, Mode::Annotee),
            "visura-2026-12-18-130509-0a1b2c3d-1111-2222-3333-444455556666-annotee.png"
        );
        assert_eq!(
            nom_de_fichier(date, "abc", Mode::ImageSeule),
            "visura-2026-12-18-130509-abc.png"
        );
    }

    #[test]
    fn le_rectangle_suit_l_echelle_de_l_ecran() {
        let zone = Rect::from_min_max(pos2(10.0, 20.0), pos2(110.0, 70.0));
        assert_eq!(
            rectangle_en_pixels(zone, 1.0, [400, 300]),
            Some([10, 20, 100, 50])
        );
        assert_eq!(
            rectangle_en_pixels(zone, 2.0, [400, 300]),
            Some([20, 40, 200, 100])
        );
    }

    #[test]
    fn le_rectangle_est_arrondi_vers_l_exterieur_et_borne_a_l_image() {
        let zone = Rect::from_min_max(pos2(10.3, 20.6), pos2(110.2, 70.1));
        assert_eq!(
            rectangle_en_pixels(zone, 1.0, [400, 300]),
            Some([10, 20, 101, 51])
        );
        let debordante = Rect::from_min_max(pos2(-5.0, -5.0), pos2(500.0, 500.0));
        assert_eq!(
            rectangle_en_pixels(debordante, 1.0, [400, 300]),
            Some([0, 0, 400, 300])
        );
    }

    #[test]
    fn un_rectangle_hors_de_l_image_ne_laisse_rien() {
        let loin = Rect::from_min_max(pos2(500.0, 20.0), pos2(600.0, 70.0));
        assert_eq!(rectangle_en_pixels(loin, 1.0, [400, 300]), None);
    }

    #[test]
    fn la_decoupe_garde_les_pixels_du_rectangle() {
        let mut pixels = vec![Color32::BLACK; 4 * 3];
        pixels[5] = Color32::from_rgb(10, 20, 30); // colonne 1, ligne 1
        pixels[6] = Color32::from_rgb(40, 50, 60); // colonne 2, ligne 1
        let image = ColorImage::new([4, 3], pixels);
        let (largeur, hauteur, octets) = decouper(&image, [1, 1, 2, 1]);
        assert_eq!((largeur, hauteur), (2, 1));
        assert_eq!(octets, [10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn la_capture_demandee_masque_la_vue_jusqu_a_son_arrivee() {
        let mut capture = Capture::default();
        assert_eq!(capture.masque(), None);
        capture.menu_ouvert = true;
        capture.demander(Mode::ImageSeule, "id");
        assert_eq!(capture.masque(), Some(Mode::ImageSeule));
        assert!(!capture.menu_ouvert);
    }

    #[test]
    fn une_demande_pendant_un_enregistrement_est_ignoree() {
        let mut capture = Capture {
            travail: Some(channel().1),
            ..Capture::default()
        };
        assert!(capture.occupee());
        capture.menu_ouvert = true;
        capture.demander(Mode::Annotee, "id");
        assert_eq!(capture.masque(), None);
        assert!(capture.menu_ouvert);
    }
}
