// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profils de campagne : hauteur, roulis et tangage propres à un véhicule et à une période de prise de vue.
//!
//! Les profils sont ceux du site `web-measures` : copie de `donnees/profils-campagnes.json` du 18/12/2026 (dernière
//! modification du fichier d'origine : commit `c892865`), lue à la compilation. Toute mise à jour se fait en recopiant
//! le fichier.
//!
//! Convention du roulis : le fichier compte le roulis positif quand le véhicule penche à droite ; le cœur compte la
//! composante `droite` de la verticale vraie (voir [`crate::inclinaison`]), qui penche alors à gauche. La conversion
//! (signe opposé) se fait une seule fois, ici, à la lecture : [`Profil::roulis_droite`].

use std::sync::OnceLock;

use serde_json::Value;

const FICHIER: &str = include_str!("../../donnees/profils-campagnes.json");

/// Profil de campagne (champs utiles à la vue du dessus).
#[derive(Clone, Debug, PartialEq)]
pub struct Profil {
    pub id: String,
    pub libelle: String,
    /// Identifiant (UUID) du compte producteur.
    pub producteur: String,
    /// Séquences (UUID entiers) auxquelles le profil s'applique ; vide : il s'applique par période.
    pub sequences: Vec<String>,
    /// Premier jour de la période (`AAAA-MM-JJ`).
    pub premier_jour: String,
    /// Jour de fin de la période, exclu.
    pub fin: String,
    /// Hauteur de la caméra au-dessus du sol (m) et son incertitude.
    pub hauteur: f64,
    pub hauteur_sigma: f64,
    /// Roulis par défaut (degrés), composante `droite` de la verticale vraie : opposé du roulis du fichier.
    pub roulis_droite: f64,
    pub roulis_sigma: f64,
    /// Tangage par défaut (degrés, positif : caméra relevée vers l'avant) et son incertitude ; 0 et 0 si le profil n'en
    /// donne pas.
    pub tangage: f64,
    pub tangage_sigma: f64,
    /// Contour du véhicule dans le panorama (nom, pour le lot D3).
    pub contour: String,
}

/// Les profils de la copie du site, lus une seule fois.
pub fn profils() -> &'static [Profil] {
    static PROFILS: OnceLock<Vec<Profil>> = OnceLock::new();
    PROFILS.get_or_init(|| lire(FICHIER).expect("profils-campagnes.json invalide"))
}

fn texte(profil: &Value, champ: &str) -> Result<String, String> {
    profil
        .get(champ)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("champ « {champ} » absent ou pas un texte"))
}

fn nombre(profil: &Value, champ: &str) -> Result<f64, String> {
    profil
        .get(champ)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("champ « {champ} » absent ou pas un nombre"))
}

/// Nombre facultatif : 0 s'il est absent ou nul.
fn nombre_ou_zero(profil: &Value, champ: &str) -> f64 {
    profil.get(champ).and_then(Value::as_f64).unwrap_or(0.0)
}

fn lire_profil(profil: &Value) -> Result<Profil, String> {
    let sequences = profil
        .get("sequences")
        .and_then(Value::as_array)
        .map(|liste| {
            liste
                .iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Ok(Profil {
        id: texte(profil, "id")?,
        libelle: texte(profil, "label")?,
        producteur: texte(profil, "producer")?,
        sequences,
        premier_jour: texte(profil, "first")?,
        fin: texte(profil, "end")?,
        hauteur: nombre(profil, "height")?,
        hauteur_sigma: nombre(profil, "height_sigma")?,
        roulis_droite: -nombre(profil, "roll")?,
        roulis_sigma: nombre(profil, "roll_sigma")?,
        tangage: nombre_ou_zero(profil, "pitch"),
        tangage_sigma: nombre_ou_zero(profil, "pitch_sigma"),
        contour: texte(profil, "outline").unwrap_or_default(),
    })
}

fn lire(json: &str) -> Result<Vec<Profil>, String> {
    let racine: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    racine
        .get("profiles")
        .and_then(Value::as_array)
        .ok_or("liste « profiles » absente")?
        .iter()
        .map(lire_profil)
        .collect()
}

/// Profil de la photo parmi `profils` : d'abord un profil qui liste sa séquence et dont le producteur est un
/// fournisseur de la photo ; sinon le premier profil sans liste de séquences, au bon producteur, dont la période
/// `[premier jour, fin[` contient la date de prise de vue (ses 10 premiers caractères). `profile_of` du site
/// (`py/web_profils.py`).
pub fn choisir_profil<'a>(
    profils: &'a [Profil],
    fournisseurs: &[String],
    sequence: Option<&str>,
    date: Option<&str>,
) -> Option<&'a Profil> {
    let du_fournisseur = |p: &&Profil| fournisseurs.contains(&p.producteur);
    let par_sequence = sequence.and_then(|s| {
        profils
            .iter()
            .filter(du_fournisseur)
            .find(|p| p.sequences.iter().any(|q| q == s))
    });
    par_sequence.or_else(|| {
        let jour: String = date.unwrap_or_default().chars().take(10).collect();
        profils.iter().filter(du_fournisseur).find(|p| {
            p.sequences.is_empty()
                && p.premier_jour.as_str() <= jour.as_str()
                && jour.as_str() < p.fin.as_str()
        })
    })
}

/// [`choisir_profil`] sur les profils de la copie du site.
pub fn profil_de(
    fournisseurs: &[String],
    sequence: Option<&str>,
    date: Option<&str>,
) -> Option<&'static Profil> {
    choisir_profil(profils(), fournisseurs, sequence, date)
}

/// Hauteur de la caméra au-dessus du sol (m) : celle du profil de campagne en priorité, sinon `mesuree` (écart RTK − sol
/// de la séquence) ; `None` s'il faut la supposer.
pub fn hauteur_camera(
    fournisseurs: &[String],
    sequence: Option<&str>,
    date: Option<&str>,
    mesuree: Option<f64>,
) -> Option<f64> {
    profil_de(fournisseurs, sequence, date)
        .map(|profil| profil.hauteur)
        .or(mesuree)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profil(id: &str, producteur: &str, sequences: &[&str], premier: &str, fin: &str) -> Profil {
        Profil {
            id: id.to_owned(),
            libelle: id.to_owned(),
            producteur: producteur.to_owned(),
            sequences: sequences.iter().map(|s| (*s).to_owned()).collect(),
            premier_jour: premier.to_owned(),
            fin: fin.to_owned(),
            hauteur: 1.9,
            hauteur_sigma: 0.04,
            roulis_droite: 0.0,
            roulis_sigma: 1.0,
            tangage: 0.0,
            tangage_sigma: 0.0,
            contour: String::new(),
        }
    }

    fn fournisseurs(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn la_copie_du_site_se_lit_et_inverse_le_roulis() {
        let tous = profils();
        assert_eq!(tous.len(), 44);
        let clio = &tous[0];
        assert_eq!(clio.id, "cd21-2025-renault-clio5-blanche");
        // Le fichier donne +1,0° (véhicule penché à droite) : −1,0° en composante « droite » du cœur.
        assert_eq!(clio.roulis_droite, -1.0);
        assert_eq!(clio.hauteur, 1.9);
        assert_eq!(clio.tangage, 0.7);
    }

    #[test]
    fn un_profil_a_roulis_positif_donne_une_verticale_penchee_a_gauche() {
        use crate::inclinaison::{composantes, verticale_depuis_composantes};
        let verticale = verticale_depuis_composantes(0.0, profils()[0].roulis_droite, 90.0);
        let (_, droite) = composantes(verticale, 90.0);
        assert!((droite + 1.0).abs() < 1e-9);
    }

    #[test]
    fn la_sequence_listee_passe_avant_la_periode() {
        let tous = [
            profil("periode", "p", &[], "2025-01-01", "2026-01-01"),
            profil("sequence", "p", &["s1"], "2025-01-01", "2026-01-01"),
        ];
        let choisi = choisir_profil(&tous, &fournisseurs(&["p"]), Some("s1"), Some("2025-05-05"));
        assert_eq!(choisi.map(|p| p.id.as_str()), Some("sequence"));
        // Une autre séquence retombe sur la période.
        let choisi = choisir_profil(&tous, &fournisseurs(&["p"]), Some("s2"), Some("2025-05-05"));
        assert_eq!(choisi.map(|p| p.id.as_str()), Some("periode"));
    }

    #[test]
    fn la_periode_est_ouverte_a_gauche_et_fermee_a_droite() {
        let tous = [profil("a", "p", &[], "2025-01-01", "2025-06-24")];
        let f = fournisseurs(&["p"]);
        let jour = |d| choisir_profil(&tous, &f, None, Some(d)).is_some();
        assert!(jour("2025-01-01T08:00:00+01:00"));
        assert!(jour("2025-06-23"));
        assert!(!jour("2025-06-24T00:00:00+02:00"));
        assert!(!jour("2024-12-31"));
        assert!(choisir_profil(&tous, &f, None, None).is_none());
    }

    #[test]
    fn un_producteur_inconnu_n_a_pas_de_profil() {
        let tous = [profil("a", "p", &["s1"], "2025-01-01", "2026-01-01")];
        assert!(choisir_profil(&tous, &fournisseurs(&["autre"]), Some("s1"), None).is_none());
        assert!(choisir_profil(&tous, &[], Some("s1"), None).is_none());
    }

    #[test]
    fn le_profil_de_la_copie_est_trouve_par_le_producteur_et_la_date() {
        let producteur = profils()[0].producteur.clone();
        let trouve = profil_de(&[producteur], None, Some("2025-03-10T10:00:00+01:00"));
        assert_eq!(
            trouve.map(|p| p.id.as_str()),
            Some("cd21-2025-renault-clio5-blanche")
        );
    }
}
