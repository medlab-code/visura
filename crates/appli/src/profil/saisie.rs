// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Geste sur une poignée du profil, le même sur la carte et sur le graphique : glisser, molette, flèches du clavier.
//!
//! Chaque vue dit quelle poignée est sous le pointeur et où il est le long du travers ; le geste rend l'abscisse voulue.

use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui::{Context, CursorIcon, Event, Key, Ui, Vec2};

use super::recalage::{Curseur, Poignee};
use crate::mesures::dessin_hauteur::{DUREE_LOUPE_MOLETTE, crans_de_l_image};

/// Pas de la molette et des flèches (m), et avec Maj.
const PAS: f64 = 0.01;
const PAS_MAJ: f64 = 0.10;
/// Crans et appuis plus rapprochés que cela (s) : un seul geste d'annulation.
const MEME_GESTE: f64 = 0.8;

/// Position voulue d'une poignée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geste {
    pub poignee: Poignee,
    /// Abscisse sur le travers (m), avant les limites.
    pub abscisse: f64,
    /// Commun à tout un geste, qui s'annule d'un coup.
    pub numero: u64,
}

/// Numéro d'un nouveau geste.
pub fn nouveau_geste() -> u64 {
    static SUIVANT: AtomicU64 = AtomicU64::new(1);
    SUIVANT.fetch_add(1, Ordering::Relaxed)
}

/// Ce qu'une vue voit du travers pendant une image.
pub struct Vue<'a> {
    pub curseurs: &'a [Curseur],
    /// Poignée sous le pointeur, si la vue peut en commencer un réglage.
    pub dessous: Option<Poignee>,
    /// Abscisse du pointeur (m).
    pub pointeur: Option<f64>,
    /// +1 si la droite du profil est vers la droite de l'écran, −1 sinon.
    pub sens: f64,
}

impl Vue<'_> {
    fn abscisse(&self, poignee: Poignee) -> Option<f64> {
        let curseur = self.curseurs.iter().find(|c| c.poignee == poignee)?;
        Some(curseur.abscisse)
    }
}

/// Poignée tenue, et son écart au pointeur à la prise (m).
#[derive(Clone, Copy)]
struct Prise {
    poignee: Poignee,
    ecart: f64,
    numero: u64,
}

/// Dernier réglage à la molette ou au clavier.
#[derive(Clone, Copy)]
struct Cran {
    poignee: Poignee,
    instant: f64,
    numero: u64,
}

#[derive(Default)]
pub struct Saisie {
    prise: Option<Prise>,
    cran: Option<Cran>,
    active: Option<Poignee>,
    /// Appuis sur les flèches pas encore appliqués, positifs vers la droite de l'écran.
    fleches: f64,
}

impl Saisie {
    /// Poignée tenue, survolée ou réglée à l'instant : à mettre en évidence. Le pointeur lui appartient, rien d'autre dans la
    /// vue ne doit le lire.
    pub fn active(&self) -> Option<Poignee> {
        self.active
    }

    /// Prend les flèches ← et → quand une poignée est active, avant que la visionneuse n'en fasse tourner la photo.
    pub fn prendre_les_fleches(&mut self, contexte: &Context) {
        if self.active.is_none() || contexte.egui_wants_keyboard_input() {
            return;
        }
        let appuis = contexte.input_mut(|i| {
            let mut appuis = 0.0;
            i.events.retain(|evenement| {
                let Event::Key {
                    key: key @ (Key::ArrowLeft | Key::ArrowRight),
                    pressed: true,
                    modifiers,
                    ..
                } = evenement
                else {
                    return true;
                };
                if modifiers.command || modifiers.alt {
                    return true;
                }
                appuis += if *key == Key::ArrowRight { 1.0 } else { -1.0 };
                false
            });
            if !(i.modifiers.command || i.modifiers.alt) {
                i.keys_down.remove(&Key::ArrowLeft);
                i.keys_down.remove(&Key::ArrowRight);
            }
            appuis
        });
        self.fleches += appuis;
    }

    /// Une image du geste ; rend la position voulue si elle change.
    pub fn avancer(&mut self, ui: &Ui, vue: &Vue) -> Option<Geste> {
        let (appui, tenu, glisse, maj, immobile, maintenant) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.is_decidedly_dragging(),
                i.modifiers.shift,
                i.pointer.delta() == Vec2::ZERO,
                i.time,
            )
        });
        let fleches = std::mem::take(&mut self.fleches);
        if appui && let Some(poignee) = vue.dessous {
            self.prise = vue
                .abscisse(poignee)
                .zip(vue.pointeur)
                .map(|(abscisse, pointeur)| Prise {
                    poignee,
                    ecart: abscisse - pointeur,
                    numero: nouveau_geste(),
                });
        }
        if let Some(prise) = self.prise {
            // Au lâcher, la poignée reste active une image : ce n'est pas un clic sur la vue
            self.active = Some(prise.poignee);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if !tenu {
                self.prise = None;
                return None;
            }
            return vue.pointeur.filter(|_| glisse).map(|pointeur| Geste {
                poignee: prise.poignee,
                abscisse: pointeur + prise.ecart,
                numero: prise.numero,
            });
        }
        // Une poignée réglée à la molette s'éloigne du pointeur immobile : elle garde la main
        let engagee = self
            .cran
            .filter(|c| immobile && maintenant - c.instant < DUREE_LOUPE_MOLETTE)
            .map(|c| c.poignee);
        self.active = engagee
            .filter(|&poignee| vue.abscisse(poignee).is_some())
            .or(vue.dessous);
        let poignee = self.active?;
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
        let crans = crans_de_l_image(ui) + fleches;
        if crans == 0.0 {
            return None;
        }
        let numero = self
            .cran
            .filter(|c| c.poignee == poignee && maintenant - c.instant < MEME_GESTE)
            .map_or_else(nouveau_geste, |c| c.numero);
        self.cran = Some(Cran {
            poignee,
            instant: maintenant,
            numero,
        });
        // Pour rendre la main même si rien ne bouge plus
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(DUREE_LOUPE_MOLETTE));
        let pas = if maj { PAS_MAJ } else { PAS };
        Some(Geste {
            poignee,
            abscisse: vue.abscisse(poignee)? + crans * vue.sens * pas,
            numero,
        })
    }
}

#[cfg(test)]
mod tests {
    use coeur::profil::Cote;
    use eframe::egui::{
        Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, TouchPhase, pos2,
    };

    use super::*;

    const BORD: Poignee = Poignee::Bord(Cote::Droit);

    /// Curseur à 3 m, 10 points par mètre ; le pointeur le touche à 1 m près.
    struct Essai {
        contexte: Context,
        saisie: Saisie,
        curseurs: Vec<Curseur>,
        temps: f64,
    }

    impl Essai {
        fn new() -> Self {
            Self {
                contexte: Context::default(),
                saisie: Saisie::default(),
                curseurs: vec![Curseur {
                    poignee: BORD,
                    abscisse: 3.0,
                    texte: String::new(),
                }],
                temps: 0.0,
            }
        }

        fn image(&mut self, evenements: Vec<Event>) -> Option<Geste> {
            self.temps += 0.1;
            let entree = RawInput {
                time: Some(self.temps),
                events: evenements,
                ..RawInput::default()
            };
            let mut geste = None;
            let (saisie, curseurs) = (&mut self.saisie, &self.curseurs);
            let mut sortie = self.contexte.run_ui(entree, |ui| {
                saisie.prendre_les_fleches(ui.ctx());
                let pointeur = ui
                    .input(|i| i.pointer.latest_pos())
                    .map(|p| f64::from(p.x) / 10.0);
                geste = saisie.avancer(
                    ui,
                    &Vue {
                        curseurs,
                        dessous: pointeur
                            .filter(|x| (x - curseurs[0].abscisse).abs() < 1.0)
                            .map(|_| BORD),
                        pointeur,
                        sens: 1.0,
                    },
                );
            });
            sortie.textures_delta.clear();
            if let Some(geste) = geste {
                self.curseurs[0].abscisse = geste.abscisse;
            }
            geste
        }
    }

    fn bouton(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn touche(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn glisser_garde_l_ecart_de_la_prise_et_un_seul_numero() {
        let mut essai = Essai::new();
        essai.image(vec![Event::PointerMoved(pos2(33.0, 5.0))]);
        assert_eq!(essai.saisie.active(), Some(BORD));
        assert_eq!(essai.image(vec![bouton(pos2(33.0, 5.0), true)]), None);
        let premier = essai
            .image(vec![Event::PointerMoved(pos2(53.0, 5.0))])
            .expect("geste");
        assert!((premier.abscisse - 5.0).abs() < 1e-5);
        let second = essai
            .image(vec![Event::PointerMoved(pos2(63.0, 5.0))])
            .expect("geste");
        assert!((second.abscisse - 6.0).abs() < 1e-5);
        assert_eq!(premier.numero, second.numero);
        // Au lâcher, le pointeur n'est pas encore rendu à la vue
        assert_eq!(essai.image(vec![bouton(pos2(63.0, 5.0), false)]), None);
        assert_eq!(essai.saisie.active(), Some(BORD));
        essai.image(vec![Event::PointerMoved(pos2(200.0, 5.0))]);
        assert_eq!(essai.saisie.active(), None);
    }

    #[test]
    fn la_molette_et_les_fleches_reglent_au_centimetre() {
        let mut essai = Essai::new();
        essai.image(vec![Event::PointerMoved(pos2(30.0, 5.0))]);
        let molette = |cran: f32| Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, cran),
            phase: TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: eframe::egui::MouseWheelSource::Unknown,
        };
        let cran = essai.image(vec![molette(1.0)]).expect("cran");
        assert!((cran.abscisse - 3.01).abs() < 1e-9);
        let fleche = essai.image(vec![touche(Key::ArrowLeft)]).expect("flèche");
        assert!((fleche.abscisse - 3.0).abs() < 1e-9);
        assert_eq!(cran.numero, fleche.numero, "un seul geste");
        essai.temps += 2.0;
        let plus_tard = essai.image(vec![molette(1.0)]).expect("cran");
        assert_ne!(plus_tard.numero, cran.numero);
    }

    #[test]
    fn loin_des_poignees_les_fleches_restent_a_la_visionneuse() {
        let mut essai = Essai::new();
        essai.image(vec![Event::PointerMoved(pos2(200.0, 5.0))]);
        assert_eq!(essai.image(vec![touche(Key::ArrowRight)]), None);
        assert!(essai.contexte.input(|i| i.key_down(Key::ArrowRight)));
    }
}
