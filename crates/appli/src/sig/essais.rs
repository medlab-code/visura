// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::sig::ObjetSig;

use super::*;

/// Session dont la couche a un point par position, nommé « objet 0 », « objet 1 »…
pub fn session(positions: &[(f64, f64)]) -> SessionSig {
    let objets = positions
        .iter()
        .enumerate()
        .map(|(id, &(lon, lat))| ObjetSig {
            id,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo { lon, lat, z: None }),
            attributs: BTreeMap::from([("nom".to_owned(), Valeur::Texte(format!("objet {id}")))]),
            recalages: BTreeMap::new(),
        })
        .collect();
    let couche = CoucheSig {
        objets,
        colonnes: vec!["nom".to_owned()],
        crs_origine: Crs::Wgs84,
        entites_gardees: Vec::new(),
        nb_ignores: 0,
    };
    SessionSig {
        couche: Some(CoucheChargee::nouvelle(couche, "essai".to_owned(), None)),
        ..Default::default()
    }
}

/// Commence le recalage de l'objet 0 dans `photo`, le sol étant lu ou non.
pub fn recaler_le_premier(session: &mut SessionSig, photo: &Photo, sol_lu: bool) {
    let c = session.couche.as_mut().expect("couche");
    if sol_lu {
        let Geometrie::Point(p) = c.couche.objets[0].geometrie else {
            panic!("un point est attendu");
        };
        for position in [photo.position, p.lon_lat()] {
            c.altitudes_sol
                .insert(cle_sol(position.lon, position.lat), Some(200.0));
        }
    }
    session.recalage_photo = Some(RecalageEnCours {
        index_objet: 0,
        id_photo: photo.id.clone(),
        decalage_initial: None,
        geste: None,
        sol_lu,
    });
}

/// Abandonne la sélection de recalage : l'objet 0 attend un clic sur sa pastille.
pub fn quitter_le_recalage(session: &mut SessionSig) {
    session.recalage_photo = None;
}

/// Décalage de l'objet 0 dans la photo d'identifiant `id`.
pub fn decalage(session: &SessionSig, id: &str) -> Option<[f64; 2]> {
    let objet = &session.couche.as_ref()?.couche.objets[0];
    objet.recalages.get(id).map(|r| r.decalage)
}
