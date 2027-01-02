// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Capture de la photo affichée, en deux versions : « Image seule » (la photo, sans rien d'autre) et « Avec annotations »
//! (la vue sans les barres d'outils, la colonne de commandes ni la barre de lecture). Le menu s'ouvre sous le bouton de
//! la barre du haut ; l'image est enregistrée en PNG dans le dossier Images de l'utilisateur (sous-dossier `Visura`),
//! nommée d'après le lieu (voir `fichier_image`), et copiée dans le presse-papiers.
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
use std::time::{Duration, Instant};

use eframe::egui::{
    Align2, Area, Button, ColorImage, Context, Frame, Id, Order, Pos2, Rect, Sense, Ui, vec2,
};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use services::fichier::ecrire_atomique;

use crate::horloge::{self, DateHeure};
use crate::photo::{barre_photo, fichier_image};

/// Durée d'affichage du message de confirmation (valeur de départ, à ajuster à l'essai).
const DUREE_MESSAGE: Duration = Duration::from_secs(6);
/// Délai au-delà duquel on renonce à attendre l'image capturée (valeur de départ, à ajuster à l'essai).
const DELAI_CAPTURE: Duration = Duration::from_secs(3);
/// Écart entre le bouton de la barre et le menu (valeur de départ, à ajuster à l'essai).
const ECART_MENU: f32 = 6.0;
const LARGEUR_MENU: f32 = 170.0;
/// Ce que la capture montre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// La photo seule : ni barres, ni grille, ni encart du lieu, ni carte des dates, ni tracés, ni loupe.
    ImageSeule,
    /// La vue sans les barres d'outils, la colonne de commandes ni la barre de lecture.
    Annotee,
    /// Capture pour une fiche PDF d'objet SIG : photo et marques SIG/mesures sans barres ni dates.
    Fiche,
}

enum Etape {
    /// Demande faite dans la frame courante : on attend l'image suivante pour que la visionneuse dessine d'abord la
    /// version masquée.
    Demandee,
    /// Image masquée dessinée : prête à demander la capture à egui dès que les calculs sont finis.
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
    /// Identifiant de la photo, pour le nom du fichier si le lieu est inconnu.
    id: String,
    /// Nom de fichier tiré du lieu de la photo, s'il est connu.
    nom_du_lieu: Option<String>,
    /// Le véhicule est masqué : une partie du sol vient des photos voisines.
    vehicule_masque: bool,
    etape: Etape,
}

/// Ce que le fil d'enregistrement renvoie : le résultat (nom du fichier, dossier, copie réussie ou non) et le presse-papiers.
type Fin = (
    Result<(String, PathBuf, bool), String>,
    Option<arboard::Clipboard>,
);

struct MessageCapture {
    texte: String,
    dossier: Option<PathBuf>,
    depuis: Instant,
}

/// État des captures : menu, demande en cours, message de confirmation, presse-papiers.
#[derive(Default)]
pub struct Capture {
    pub menu_ouvert: bool,
    demande: Option<Demande>,
    message: Option<MessageCapture>,
    /// Gardé en vie : sous X11, le contenu copié disparaît avec le presse-papiers qui l'a posé.
    /// Prêté au fil d'enregistrement pendant son travail, puis rendu.
    presse_papiers: Option<arboard::Clipboard>,
    /// Fil qui enregistre le PNG et copie l'image ; `None` s'il n'y en a pas en cours.
    travail: Option<Receiver<Fin>>,
}

impl Capture {
    /// Lance une capture de la photo `id` dans la version `mode`. Le fichier prend le nom `nom_du_lieu` ; s'il est inconnu,
    /// il dira `id` et si l'image est recomposée (`vehicule_masque`).
    /// Sans effet tant qu'un enregistrement précédent n'est pas fini (voir `occupee`).
    pub fn demander(
        &mut self,
        mode: Mode,
        id: &str,
        nom_du_lieu: Option<&str>,
        vehicule_masque: bool,
    ) {
        if self.occupee() {
            return;
        }
        self.menu_ouvert = false;
        self.demande = Some(Demande {
            mode,
            id: id.to_owned(),
            nom_du_lieu: nom_du_lieu.map(str::to_owned),
            vehicule_masque,
            etape: Etape::Demandee,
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
            .filter(|m| m.depuis.elapsed() < DUREE_MESSAGE)
            .map(|m| m.texte.as_str())
    }

    /// Dossier de la capture réussie tant que le message est affiché.
    pub fn dossier_du_message(&self) -> Option<&Path> {
        self.message
            .as_ref()
            .filter(|m| m.depuis.elapsed() < DUREE_MESSAGE)
            .and_then(|m| m.dossier.as_deref())
    }

    /// Affiche une erreur dans le bandeau (par exemple si l'ouverture du dossier a échoué).
    pub fn signaler_erreur(&mut self, erreur: String) {
        self.message = Some(MessageCapture {
            texte: erreur,
            dossier: None,
            depuis: Instant::now(),
        });
    }

    /// Prolonge la durée du message tant que l'utilisateur survole la pilule pour cliquer dessus.
    pub fn maintenir_message(&mut self) {
        if let Some(message) = &mut self.message {
            message.depuis = Instant::now();
        }
    }

    /// À appeler à la fin de chaque image de la visionneuse : fait avancer la demande ; `zone` est le rectangle de la
    /// photo à l'écran, `photo_id` son identifiant (annule la demande si l'utilisateur change de photo).
    /// `attendre` : ce que la photo doit montrer se calcule encore.
    pub fn avancer(&mut self, ctx: &Context, zone: Rect, photo_id: &str, attendre: bool) {
        if self.message().is_none() {
            // Un message périmé redemanderait un dessin à chaque image.
            self.message = None;
        }
        if let Some(message) = &self.message {
            ctx.request_repaint_after(DUREE_MESSAGE.saturating_sub(message.depuis.elapsed()));
        }
        self.recevoir_fin_du_travail();
        let Some(demande) = &mut self.demande else {
            return;
        };
        if demande.id != photo_id {
            self.demande = None;
            return;
        }
        match &demande.etape {
            Etape::Demandee => {
                demande.etape = Etape::Preparation;
                ctx.request_repaint();
            }
            // Le calcul redessine quand il a fini
            Etape::Preparation if attendre => {}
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

    fn annoncer(&mut self, resultat: Result<(String, PathBuf, bool), String>) {
        let (texte, dossier) = match resultat {
            Ok((nom, dossier, true)) => (
                format!("Capture enregistrée : {nom} · Ouvrir le dossier"),
                Some(dossier),
            ),
            Ok((nom, dossier, false)) => (
                format!(
                    "Capture enregistrée : {nom} (copie dans le presse-papiers impossible) · Ouvrir le dossier"
                ),
                Some(dossier),
            ),
            Err(erreur) => (erreur, None),
        };
        self.message = Some(MessageCapture {
            texte,
            dossier,
            depuis: Instant::now(),
        });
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
        let dossier = fichier_image::dossier().map_err(|e| format!("Capture impossible : {e}"))?;
        let nom = nom_de_la_capture(demande, horloge::maintenant());
        let nom = fichier_image::nom_libre(&dossier, &nom, "png");
        let mut presse_papiers = self.presse_papiers.take();
        let (envoi, reception) = channel();
        let contexte = ctx.clone();
        thread::spawn(move || {
            let resultat =
                enregistrer_et_copier(dossier, nom, largeur, hauteur, octets, &mut presse_papiers);
            // Le récepteur n'existe plus si l'application s'est fermée : rien à faire.
            let _ = envoi.send((resultat, presse_papiers));
            contexte.request_repaint();
        });
        self.travail = Some(reception);
        Ok(())
    }
}

/// Enregistre le PNG puis, s'il a réussi, copie l'image dans le presse-papiers (créé au besoin) ; rend le nom du
/// fichier, son dossier et si la copie a réussi.
fn enregistrer_et_copier(
    dossier: PathBuf,
    nom: String,
    largeur: u32,
    hauteur: u32,
    octets: Vec<u8>,
    presse_papiers: &mut Option<arboard::Clipboard>,
) -> Result<(String, PathBuf, bool), String> {
    enregistrer_png(&dossier.join(&nom), largeur, hauteur, &octets)?;
    let copiee = copier(presse_papiers, largeur, hauteur, octets).is_ok();
    Ok((nom, dossier, copiee))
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
                ui.set_width(LARGEUR_MENU);
                for (mode, nom) in [
                    (Mode::ImageSeule, "Image seule"),
                    (Mode::Annotee, "Avec annotations"),
                ] {
                    let libre = !capture.occupee();
                    if ui
                        .add_enabled(
                            libre,
                            Button::selectable(false, nom).min_size(vec2(LARGEUR_MENU, 0.0)),
                        )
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

/// Nom d'une capture sans son extension : celui du lieu ou, s'il est inconnu, la date et la photo, suivies de
/// `[-annotee][-vehicule-masque]`.
fn nom_de_la_capture(demande: &Demande, date: DateHeure) -> String {
    if let Some(nom) = &demande.nom_du_lieu {
        return nom.clone();
    }
    let suffixe = match demande.mode {
        Mode::ImageSeule | Mode::Fiche => "",
        Mode::Annotee => "-annotee",
    };
    let recomposee = if demande.vehicule_masque {
        "-vehicule-masque"
    } else {
        ""
    };
    let debut = fichier_image::nom_sans_lieu(date, &demande.id);
    format!("{debut}{suffixe}{recomposee}")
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

/// Écrit le PNG d'un seul coup : une capture interrompue ne laisse pas d'image tronquée.
fn enregistrer_png(chemin: &Path, largeur: u32, hauteur: u32, octets: &[u8]) -> Result<(), String> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(octets, largeur, hauteur, ExtendedColorType::Rgba8)
        .map_err(|e| format!("Capture impossible : {} : {e}", chemin.display()))?;
    ecrire_atomique(chemin, &png).map_err(|e| format!("Capture impossible : {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, pos2};

    #[test]
    fn le_nom_est_celui_du_lieu_ou_a_defaut_la_date_et_l_identifiant_entier() {
        let id = "0a1b2c3d-1111-2222-3333-444455556666";
        let nom = |mode, lieu: Option<&str>, vehicule_masque| {
            let demande = Demande {
                mode,
                id: id.to_owned(),
                nom_du_lieu: lieu.map(str::to_owned),
                vehicule_masque,
                etape: Etape::Preparation,
            };
            nom_de_la_capture(&demande, [2026, 12, 18, 13, 5, 9])
        };
        let lieu = "D114D_PR_0_0241_Commarin";
        assert_eq!(nom(Mode::ImageSeule, Some(lieu), false), lieu);
        assert_eq!(nom(Mode::Annotee, Some(lieu), true), lieu);
        let sans_lieu = format!("visura-2026-12-18-130509-{id}");
        assert_eq!(nom(Mode::ImageSeule, None, false), sans_lieu);
        assert_eq!(
            nom(Mode::Annotee, None, true),
            format!("{sans_lieu}-annotee-vehicule-masque")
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
        capture.demander(Mode::ImageSeule, "id", None, false);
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
        capture.demander(Mode::Annotee, "id", None, false);
        assert_eq!(capture.masque(), None);
        assert!(capture.menu_ouvert);
    }

    #[test]
    fn une_capture_reussie_expose_son_dossier_pas_une_erreur() {
        let mut capture = Capture::default();
        let dossier = PathBuf::from("/tmp/visura-captures");
        capture.annoncer(Ok(("vue.png".to_owned(), dossier.clone(), true)));
        assert_eq!(capture.dossier_du_message(), Some(dossier.as_path()));
        assert!(
            capture
                .message()
                .is_some_and(|m| m.contains("Ouvrir le dossier"))
        );
        capture.annoncer(Err("Erreur".to_owned()));
        assert_eq!(capture.dossier_du_message(), None);
        assert_eq!(capture.message(), Some("Erreur"));
    }

    #[test]
    fn maintenir_message_prolonge_son_affichage() {
        let mut capture = Capture::default();
        capture.annoncer(Ok(("vue.png".to_owned(), PathBuf::from("/tmp"), true)));
        if let Some(m) = &mut capture.message {
            m.depuis = Instant::now() - DUREE_MESSAGE;
        }
        assert!(capture.message().is_none());
        capture.maintenir_message();
        assert!(capture.message().is_some());
    }

    #[test]
    fn la_capture_se_relit_et_ne_laisse_pas_de_fichier_temporaire() {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-capture-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let chemin = dossier.join("vue.png");
        let octets = [10, 20, 30, 255, 40, 50, 60, 255];
        enregistrer_png(&chemin, 2, 1, &octets).unwrap();
        let relue = image::open(&chemin).unwrap().to_rgba8();
        let fichiers = std::fs::read_dir(&dossier).unwrap().count();
        std::fs::remove_dir_all(&dossier).unwrap();
        assert_eq!(
            (relue.dimensions(), relue.into_raw()),
            ((2, 1), octets.to_vec())
        );
        assert_eq!(fichiers, 1);
    }

    #[test]
    fn avancer_attend_une_image_avant_de_capturer_et_annule_sur_changement_de_photo() {
        let mut capture = Capture::default();
        let ctx = Context::default();
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 50.0));
        capture.demander(Mode::ImageSeule, "photo-a", None, false);
        assert!(matches!(
            capture.demande.as_ref().map(|d| &d.etape),
            Some(Etape::Demandee)
        ));

        // Première image : passe seulement en préparation (la photo n'était pas encore dessinée sans barres).
        capture.avancer(&ctx, zone, "photo-a", false);
        assert!(matches!(
            capture.demande.as_ref().map(|d| &d.etape),
            Some(Etape::Preparation)
        ));

        // Changement de photo avant la capture : annule la demande.
        capture.avancer(&ctx, zone, "photo-b", false);
        assert_eq!(capture.masque(), None);
    }
}
